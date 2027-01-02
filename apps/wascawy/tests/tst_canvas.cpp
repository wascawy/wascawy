// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Tests of the canvas (input → editor commands, opening, thumbnails, the
// colour picker) and of the GPU renderer's caching. The canvas tests drive
// a real window with synthetic mouse and key events.
//
//   ctest --test-dir target/wascawy-build --output-on-failure

#include <QFile>
#include <QJSEngine>
#include <QOffscreenSurface>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickWindow>
#include <QFileOpenEvent>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QThread>
#include <QtTest>
#include <QVariantAnimation>
#include <rhi/qrhi.h>

#include <cmath>
#include <functional>
#include <memory>

#include "doccanvas.h"
#include "exportimage.h"
#include "fileopener.h"
#include "penpad.h"
#include "pressurecurve.h"
#include "scenerenderer.h"
#include "thumbnails.h"
#include "viewglide.h"

namespace {

wy::Xf toXf(const Affine2 &a)
{
    return {a.a, a.b, a.c, a.d, a.tx, a.ty};
}

bool near(const Affine2 &x, const Affine2 &y, double tol = 1e-3)
{
    return std::abs(x.a - y.a) < tol && std::abs(x.b - y.b) < tol && std::abs(x.c - y.c) < tol
           && std::abs(x.d - y.d) < tol && std::abs(x.tx - y.tx) < tol * 100 && std::abs(x.ty - y.ty) < tol * 100;
}

QString describe(const Affine2 &m)
{
    return QStringLiteral("[%1 %2 %3 %4 | %5 %6]").arg(m.a).arg(m.b).arg(m.c).arg(m.d).arg(m.tx).arg(m.ty);
}

// Largest difference between two editors' stroke geometry (∞ if their
// layouts differ).
double geometryDiff(const wy::Editor &x, const wy::Editor &y)
{
    double worst = 0;
    auto cmp = [&](rust::Slice<const float> a, rust::Slice<const float> b) {
        if (a.size() != b.size()) {
            worst = INFINITY;
            return;
        }
        for (size_t i = 0; i < a.size(); ++i)
            worst = std::max(worst, double(std::abs(a[i] - b[i])));
    };
    cmp(x.scene_marker(), y.scene_marker());
    cmp(x.scene_chisel(), y.scene_chisel());
    cmp(x.scene_pencil(), y.scene_pencil());
    cmp(x.scene_fill(), y.scene_fill());
    if (x.snapshot()->ops().size() != y.snapshot()->ops().size())
        worst = INFINITY;
    return worst;
}

// An offscreen GPU target for the renderer tests.
struct Offscreen
{
    std::unique_ptr<QOffscreenSurface> surface;
    std::unique_ptr<QRhi> rhi;
    std::unique_ptr<QRhiTexture> tex;
    std::unique_ptr<QRhiRenderBuffer> ds;
    std::unique_ptr<QRhiTextureRenderTarget> rt;
    std::unique_ptr<QRhiRenderPassDescriptor> rp;
    QSize size;

    bool create(QSize s)
    {
        size = s;
        rhi = createOffscreenRhi(&surface);
        if (!rhi)
            return false;
        tex.reset(rhi->newTexture(QRhiTexture::RGBA8, s, 1, QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
        tex->create();
        ds.reset(rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, s));
        ds->create();
        QRhiTextureRenderTargetDescription desc{QRhiColorAttachment(tex.get())};
        desc.setDepthStencilBuffer(ds.get());
        rt.reset(rhi->newTextureRenderTarget(desc));
        rp.reset(rt->newCompatibleRenderPassDescriptor());
        rt->setRenderPassDescriptor(rp.get());
        rt->create();
        return true;
    }

    QByteArray frame(SceneRenderer &r, const Affine2 &view, bool read = true)
    {
        QRhiReadbackResult rb;
        QRhiCommandBuffer *cb = nullptr;
        rhi->beginOffscreenFrame(&cb);
        r.render(rhi.get(), cb, rt.get(), view, read ? &rb : nullptr, read ? tex.get() : nullptr);
        rhi->endOffscreenFrame();
        return rb.data;
    }

    // What drawing everything from scratch gives.
    QByteArray fresh(wy::Editor &editor, const Affine2 &view)
    {
        SceneRenderer check;
        check.setCulling(false);
        check.attach(rhi.get());
        check.syncEditor(editor, true);
        QByteArray img = frame(check, view);
        check.releaseResources();
        return img;
    }

    static int maxDiff(const QByteArray &a, const QByteArray &b)
    {
        if (a.size() != b.size() || a.isEmpty())
            return 256;
        int worst = 0;
        for (qsizetype i = 0; i < a.size(); ++i)
            worst = std::max(worst, std::abs(int(uchar(a[i])) - int(uchar(b[i]))));
        return worst;
    }

    static int inkPixels(const QByteArray &img)
    {
        int n = 0;
        for (qsizetype i = 0; i + 3 < img.size(); i += 4)
            n += uchar(img[i]) < 128 || uchar(img[i + 1]) < 128 || uchar(img[i + 2]) < 128;
        return n;
    }
};

void stroke(wy::Editor &e, const Affine2 &view, QPointF from, QPointF to, int n = 60, float pressure = 0.8f)
{
    const wy::Xf xf = toXf(view);
    e.begin_stroke(xf, float(from.x()), float(from.y()), pressure);
    for (int i = 1; i <= n; ++i) {
        const double t = double(i) / n;
        const QPointF p = from + (to - from) * t + QPointF(0, 25 * std::sin(t * 6));
        e.add_sample(float(p.x()), float(p.y()), pressure * float(0.5 + 0.5 * t));
    }
    e.end_stroke();
}

wy::ToolSettings pen(uint32_t kind, uint8_t r, uint8_t g, uint8_t b, float size, bool eraser = false)
{
    return {kind, r, g, b, size, 0.5f, 0.9f, 0.3f, kind == 1 ? 0.5f : 0.0f, eraser};
}

} // namespace

class TestCanvas : public QObject
{
    Q_OBJECT

    QQuickWindow *m_win = nullptr;
    DocCanvas *m_canvas = nullptr;
    QTemporaryDir m_dir;

    wy::Editor &ed() { return *m_canvas->m_editor; }
    Affine2 view() const { return m_canvas->view(); }
    QPointF out(QPoint p) const { return m_canvas->toOutput(QPointF(p)); }
    qreal dpr() const { return m_win->effectiveDevicePixelRatio(); }
    Affine2 layerMatrix(uint32_t layer) { return Affine2::from(ed().scene_layers()[layer].matrix); }

    void press(QPoint p, Qt::KeyboardModifiers m = {}) { QTest::mousePress(m_win, Qt::LeftButton, m, p); }
    void move(QPoint p, Qt::KeyboardModifiers m = {}) { QTest::mouseEvent(QTest::MouseMove, m_win, Qt::NoButton, m, p); }
    void release(QPoint p, Qt::KeyboardModifiers m = {}) { QTest::mouseRelease(m_win, Qt::LeftButton, m, p); }
    void drag(QPoint a, QPoint b, Qt::KeyboardModifiers m = {})
    {
        press(a, m);
        for (int i = 1; i <= 4; ++i)
            move(a + (b - a) * i / 4, m);
        release(b, m);
    }
    static QPointingDevice *touchDevice()
    {
        static QPointingDevice *d = QTest::createTouchDevice();
        return d;
    }
    void click(QPoint p)
    {
        press(p);
        release(p);
    }
    // A view that isn't the identity, so mapping mistakes show.
    void tiltView()
    {
        m_canvas->zoomAt(QPointF(150, 100), 1.7);
        const QPointF c = m_canvas->outputCentre();
        m_canvas->m_user = Affine2::translate(c.x(), c.y()) * Affine2::rotate(0.3) * Affine2::translate(-c.x(), -c.y())
                           * m_canvas->m_user;
    }
    // A reference editor given `kind` and `values` (output pixels) directly.
    rust::Box<wy::Editor> reference(uint8_t kind, std::vector<float> values)
    {
        auto r = wy::new_editor();
        r->set_tool(ed().tool());
        r->add_shape(toXf(view()), kind, rust::Slice<const float>(values.data(), values.size()));
        return r;
    }

private slots:
    void initTestCase()
    {
        QVERIFY(m_dir.isValid());
        m_win = new QQuickWindow;
        m_win->resize(400, 300);
        m_canvas = new DocCanvas;
        m_canvas->setParentItem(m_win->contentItem());
        m_canvas->setSize(QSizeF(400, 300));
        m_win->show();
        m_win->requestActivate();
        QVERIFY(QTest::qWaitForWindowExposed(m_win));
    }

    void cleanupTestCase() { delete m_win; }

    void init()
    {
        // Each test starts with the same pen and preferences (a pen left
        // wide by one test reached into another's empty selection).
        m_canvas->setTool({{QStringLiteral("kind"), 0},
                           {QStringLiteral("color"), QColor(Qt::black)},
                           {QStringLiteral("size"), 20.0},
                           {QStringLiteral("sizeMin"), 1.0},
                           {QStringLiteral("opacity"), 1.0},
                           {QStringLiteral("opacityMin"), 0.0},
                           {QStringLiteral("noise"), 0.0},
                           {QStringLiteral("eraser"), false}});
        m_canvas->setCursorStyle(3);
        m_canvas->setSmoothing(0);
        m_canvas->setScaleBrushWithZoom(false);
        m_canvas->setPressureCurve({});
        m_canvas->setMode(0);
        m_canvas->newDocument();
        m_canvas->setShapeKind(1);
        QVERIFY(!m_canvas->canUndo());
    }

    // ---- Drawing and shapes ----------------------------------------------

    void strokeLandsUnderThePointer()
    {
        tiltView();
        drag(QPoint(100, 100), QPoint(250, 160));
        QVERIFY(m_canvas->canUndo());
        QVERIFY(m_canvas->modified());
        // The same samples, in output pixels, given to the editor directly.
        const QPoint a(100, 100), b(250, 160);
        auto ref = wy::new_editor();
        ref->set_tool(ed().tool());
        ref->begin_stroke(toXf(view()), float(out(a).x()), float(out(a).y()), 1);
        for (int i = 1; i <= 4; ++i)
            ref->add_sample(float(out(a + (b - a) * i / 4).x()), float(out(a + (b - a) * i / 4).y()), 1);
        ref->add_sample(float(out(b).x()), float(out(b).y()), 1); // the release
        ref->end_stroke();
        QCOMPARE(geometryDiff(ed(), *ref), 0.0);
        m_canvas->undo();
        QVERIFY(!m_canvas->canUndo());
    }

    // Finder's open requests wait until the window is ready (the latest
    // one wins), then arrive as they come.
    void fileOpenEventsWaitUntilReady()
    {
        FileOpener opener;
        qApp->installEventFilter(&opener);
        QSignalSpy spy(&opener, &FileOpener::requested);
        const QUrl a = QUrl::fromLocalFile(QStringLiteral("/tmp/a.art"));
        const QUrl b = QUrl::fromLocalFile(QStringLiteral("/tmp/b.art"));
        QFileOpenEvent ea(a), eb(b);
        QCoreApplication::sendEvent(qApp, &ea);
        QCoreApplication::sendEvent(qApp, &eb);
        QCOMPARE(spy.count(), 0);
        opener.setReady();
        QCOMPARE(spy.count(), 1);
        QCOMPARE(spy.at(0).at(0).toUrl(), b);
        QCoreApplication::sendEvent(qApp, &ea);
        QCOMPARE(spy.count(), 2);
        QCOMPARE(spy.at(1).at(0).toUrl(), a);
        opener.setReady();
        QCOMPARE(spy.count(), 2);
        qApp->removeEventFilter(&opener);
    }

    // A pen tap draws, except while a popup (the menu) is open: then it's
    // the popup's, and a tap outside it only closes it.
    void penTapsGoToAnOpenPopup()
    {
        QPointingDevice pen(QStringLiteral("test pen"), 1, QInputDevice::DeviceType::Stylus, QPointingDevice::PointerType::Pen,
                            QInputDevice::Capability::Position | QInputDevice::Capability::Pressure, 1, 3);
        auto tap = [&](QPointF p) {
            const QPointF g = m_win->mapToGlobal(p);
            QTabletEvent down(QEvent::TabletPress, &pen, p, g, 0.8, 0, 0, 0, 0, 0, {}, Qt::LeftButton, Qt::LeftButton);
            QCoreApplication::sendEvent(m_win, &down);
            QTabletEvent up(QEvent::TabletRelease, &pen, p, g, 0, 0, 0, 0, 0, 0, {}, Qt::LeftButton, Qt::NoButton);
            QCoreApplication::sendEvent(m_win, &up);
        };
        tap(QPointF(100, 100));
        QVERIFY(m_canvas->canUndo());
        m_canvas->undo();

        QQmlEngine engine;
        QQmlComponent component(&engine);
        component.setData("import QtQuick\nimport QtQuick.Controls.Basic\nPopup { x: 50; y: 50; width: 100; height: 100 }",
                          QUrl());
        std::unique_ptr<QObject> popup(component.create());
        QVERIFY2(popup, qPrintable(component.errorString()));
        popup->setProperty("parent", QVariant::fromValue(m_win->contentItem()));
        QMetaObject::invokeMethod(popup.get(), "open");
        QTRY_VERIFY(popup->property("opened").toBool());
        tap(QPointF(100, 100)); // on the popup
        tap(QPointF(300, 250)); // outside it
        QVERIFY(!m_canvas->canUndo());
    }

    // The pressure curve's test pad, in a modal popup like Preferences,
    // takes pen strokes as tablet events with their pressure (the canvas
    // leaves them to the popup), so no mouse events are made from them.
    void penPadTakesTabletEventsInAPopup()
    {
        qmlRegisterType<PenPad>("WascawyTest", 1, 0, "PenPad");
        QPointingDevice pen(QStringLiteral("test pen"), 1, QInputDevice::DeviceType::Stylus, QPointingDevice::PointerType::Pen,
                            QInputDevice::Capability::Position | QInputDevice::Capability::Pressure, 1, 3);
        QQmlEngine engine;
        QQmlComponent component(&engine);
        component.setData("import QtQuick\nimport QtQuick.Controls.Basic\nimport WascawyTest\n"
                          "Popup { x: 50; y: 50; width: 200; height: 150; modal: true\n"
                          "    property alias pad: pad\n"
                          "    Column { Rectangle { width: 150; height: 100\n"
                          "        Canvas { anchors.fill: parent }\n"
                          "        PenPad { id: pad; anchors.fill: parent } } } }",
                          QUrl());
        std::unique_ptr<QObject> popup(component.create());
        QVERIFY2(popup, qPrintable(component.errorString()));
        popup->setProperty("parent", QVariant::fromValue(m_win->contentItem()));
        QMetaObject::invokeMethod(popup.get(), "open");
        QTRY_VERIFY(popup->property("opened").toBool());
        auto *pad = popup->property("pad").value<PenPad *>();
        QVERIFY(pad);

        const QPointF at = pad->mapToScene(QPointF(40, 30));
        auto send = [&](QEvent::Type type, QPointF p, qreal pressure) {
            const Qt::MouseButtons held = type == QEvent::TabletRelease ? Qt::NoButton : Qt::LeftButton;
            QTabletEvent e(type, &pen, p, m_win->mapToGlobal(p), pressure, 0, 0, 0, 0, 0, {}, Qt::LeftButton, held);
            QCoreApplication::sendEvent(m_win, &e);
            return e.isAccepted();
        };
        QVERIFY(send(QEvent::TabletPress, at, 0.3));
        QCOMPARE(pad->source(), 1);
        QVERIFY(pad->down());
        QVERIFY(send(QEvent::TabletMove, at + QPointF(10, 5), 0.7));
        QCOMPARE(pad->pressure(), 0.7);
        QVERIFY(send(QEvent::TabletRelease, at + QPointF(10, 5), 0));
        QCOMPARE(pad->peak(), 0.7);
        QCOMPARE(pad->samples(), 2);
        QVERIFY(!pad->down());
        QCOMPARE(pad->source(), 1);
        QVERIFY(!m_canvas->canUndo()); // the canvas didn't draw
    }

    // A tooltip isn't a popup the pen should go to: on touch screens a
    // button's tooltip can stay up after a tap, and the next stroke went
    // to it (and on as a mouse stroke, without pressure).
    void penDrawsPastATooltip()
    {
        QPointingDevice pen(QStringLiteral("test pen"), 1, QInputDevice::DeviceType::Stylus, QPointingDevice::PointerType::Pen,
                            QInputDevice::Capability::Position | QInputDevice::Capability::Pressure, 1, 3);
        QQmlEngine engine;
        QQmlComponent component(&engine);
        component.setData("import QtQuick\nimport QtQuick.Controls.Basic\nToolTip { x: 250; y: 200; text: \"Tip\"; delay: 0 }",
                          QUrl());
        std::unique_ptr<QObject> tip(component.create());
        QVERIFY2(tip, qPrintable(component.errorString()));
        tip->setProperty("parent", QVariant::fromValue(m_win->contentItem()));
        QMetaObject::invokeMethod(tip.get(), "open");
        QTRY_VERIFY(tip->property("opened").toBool());
        const QPointF p(100, 100), g = m_win->mapToGlobal(p);
        QTabletEvent down(QEvent::TabletPress, &pen, p, g, 0.8, 0, 0, 0, 0, 0, {}, Qt::LeftButton, Qt::LeftButton);
        QCoreApplication::sendEvent(m_win, &down);
        QVERIFY(down.isAccepted());
        QTabletEvent up(QEvent::TabletRelease, &pen, p, g, 0, 0, 0, 0, 0, 0, {}, Qt::LeftButton, Qt::NoButton);
        QCoreApplication::sendEvent(m_win, &up);
        QVERIFY(m_canvas->canUndo());
    }

    void dragShapes_data()
    {
        QTest::addColumn<int>("kind");
        QTest::addColumn<bool>("shift");
        QTest::newRow("line") << 0 << false;
        QTest::newRow("rectangle") << 1 << false;
        QTest::newRow("square") << 1 << true;
        QTest::newRow("ellipse") << 2 << false;
        QTest::newRow("circle") << 2 << true;
    }

    // Rectangles go corner to corner, ellipses out from the centre, Shift
    // makes both square (Mischief's rules); each is one undo step.
    // Rectangles and ellipses stay editable until Return.
    void dragShapes()
    {
        QFETCH(int, kind);
        QFETCH(bool, shift);
        tiltView();
        m_canvas->setMode(8);
        m_canvas->setShapeKind(kind);
        const QPoint a(120, 90), b(260, 140);
        const Qt::KeyboardModifiers mods = shift ? Qt::ShiftModifier : Qt::NoModifier;
        drag(a, b, mods);
        QCOMPARE(m_canvas->movingSelection(), kind != 0);
        if (kind != 0) {
            QVERIFY(!ed().can_undo()); // not in the document yet
            QCOMPARE(ed().live_snapshot()->ops().size(), size_t(1));
            QTest::keyClick(m_win, Qt::Key_Return);
            QVERIFY(!m_canvas->movingSelection());
        }

        const QPointF oa = out(a), ob = out(b);
        double w = ob.x() - oa.x(), h = ob.y() - oa.y(); // signed
        if (shift) {
            const double m = std::max(std::abs(w), std::abs(h));
            w = std::copysign(m, w);
            h = std::copysign(m, h);
        }
        rust::Box<wy::Editor> ref = [&] {
            switch (kind) {
            case 0:
                return reference(0, {float(oa.x()), float(oa.y()), 1, float(ob.x()), float(ob.y()), 1});
            case 1: // the corner opposite the press is where the pointer went
                return reference(3, {float(oa.x() + w / 2), float(oa.y() + h / 2), float(std::abs(w)), float(std::abs(h))});
            default: // centred on the press
                return reference(4, {float(oa.x()), float(oa.y()), float(2 * std::abs(w)), float(2 * std::abs(h))});
            }
        }();
        const double diff = geometryDiff(ed(), *ref);
        QVERIFY2(diff < 1e-3, qPrintable(QStringLiteral("geometry differs by %1").arg(diff)));
        QVERIFY(m_canvas->canUndo());
        m_canvas->undo();
        QVERIFY(!m_canvas->canUndo());
    }

    void editShape_data()
    {
        QTest::addColumn<int>("kind");
        QTest::addColumn<int>("handle"); // 0 move, 1 scale, 2 rotate
        for (int kind : {1, 2}) {
            const char *name = kind == 1 ? "rectangle" : "ellipse";
            QTest::newRow(qPrintable(QStringLiteral("%1 move").arg(name))) << kind << 0;
            QTest::newRow(qPrintable(QStringLiteral("%1 scale").arg(name))) << kind << 1;
            QTest::newRow(qPrintable(QStringLiteral("%1 rotate").arg(name))) << kind << 2;
        }
    }

    // A rectangle or ellipse just drawn takes the selection's handles, as
    // in Mischief: inside moves it, a corner scales it about its centre,
    // just outside a corner turns it (the angle is stored, in degrees).
    void editShape()
    {
        QFETCH(int, kind);
        QFETCH(int, handle);
        tiltView();
        m_canvas->setMode(8);
        m_canvas->setShapeKind(kind);
        // A rectangle's box is what was dragged; an ellipse grows from the
        // press, so press at the centre and drag to a corner of its box.
        const QPoint a = kind == 1 ? QPoint(120, 90) : QPoint(190, 130), b(260, 170);
        drag(a, b);
        QVERIFY(m_canvas->movingSelection());
        QCOMPARE(m_canvas->selection().size(), 4);
        const QPointF oa = out(a), ob = out(b);
        QPointF c = kind == 1 ? (oa + ob) / 2 : oa;
        const double k = kind == 1 ? 1 : 2;
        double w = k * std::abs(ob.x() - oa.x()), h = k * std::abs(ob.y() - oa.y()), angle = 0;

        const QPoint corner = kind == 1 ? b : QPoint(260, 170);
        const QPoint from = handle == 0 ? QPoint(190, 130) : handle == 1 ? corner : corner + QPoint(12, 12);
        const QPoint to = from + QPoint(40, -30);
        drag(from, to);
        QVERIFY(m_canvas->movingSelection()); // still editable
        QVERIFY(!ed().can_undo());
        const QPointF f = out(from), t = out(to);
        if (handle == 0) {
            c += t - f;
        } else if (handle == 1) {
            w = 2 * std::abs(t.x() - c.x());
            h = 2 * std::abs(t.y() - c.y());
        } else {
            angle = std::atan2(t.y() - c.y(), t.x() - c.x()) - std::atan2(f.y() - c.y(), f.x() - c.x());
        }
        QTest::keyClick(m_win, Qt::Key_Return);
        QVERIFY(!m_canvas->movingSelection());
        const auto ref = reference(kind == 1 ? 3 : 4, {float(c.x()), float(c.y()), float(w), float(h),
                                                       float(qRadiansToDegrees(angle))});
        const double d = geometryDiff(ed(), *ref);
        QVERIFY2(d < 1e-2, qPrintable(QStringLiteral("differs by %1").arg(d)));
        // One undo step, as drawn and edited.
        m_canvas->undo();
        QVERIFY(!m_canvas->canUndo());
    }

    // Mischief commits an editable shape on a press elsewhere (which draws
    // nothing), Escape, another tool or shape, or a pen change; Undo
    // commits it and undoes it.
    void editableShapeIsCommitted_data()
    {
        QTest::addColumn<int>("how");
        QTest::newRow("press elsewhere") << 0;
        QTest::newRow("escape") << 1;
        QTest::newRow("another tool") << 2;
        QTest::newRow("another shape") << 3;
        QTest::newRow("pen change") << 4;
        QTest::newRow("another layer") << 5;
        QTest::newRow("undo") << 6;
    }

    void editableShapeIsCommitted()
    {
        QFETCH(int, how);
        m_canvas->setMode(8);
        drag(QPoint(120, 90), QPoint(260, 170));
        QVERIFY(m_canvas->movingSelection());
        QVERIFY(m_canvas->canUndo()); // undo would take it away
        switch (how) {
        case 0:
            drag(QPoint(20, 20), QPoint(60, 50));
            break;
        case 1:
            QTest::keyClick(m_win, Qt::Key_Escape);
            break;
        case 2:
            m_canvas->setMode(0);
            break;
        case 3:
            m_canvas->setShapeKind(2);
            break;
        case 4:
            m_canvas->setTool({{QStringLiteral("color"), QColor(Qt::red)}});
            break;
        case 5:
            m_canvas->addLayer();
            break;
        case 6:
            m_canvas->undo();
            break;
        }
        QVERIFY(!m_canvas->movingSelection());
        QVERIFY(m_canvas->selection().isEmpty());
        QCOMPARE(ed().live_snapshot()->ops().size(), size_t(0));
        QCOMPARE(ed().snapshot()->ops().size(), size_t(how == 6 ? 0 : 1));
        if (how == 4) // drawn with the pen it had
            QCOMPARE(ed().snapshot()->ops()[0].color.r, 0.0f);
    }

    // The shape stays where it was drawn when the view changes, and its
    // handles follow it.
    void editableShapeSurvivesAViewChange()
    {
        m_canvas->setMode(8);
        const QPoint a(120, 90), b(200, 150);
        drag(a, b);
        const Affine2 drawnIn = view();
        const QPointF oa = out(a), ob = out(b);
        m_canvas->zoomAt(QPointF(50, 50), 1.5); // about (50, 50): the box moves away from it
        QVERIFY(m_canvas->movingSelection());
        // Drag its (moved) centre: item (50, 50) + 1.5 × ((160, 120) − (50, 50)).
        const QPoint centre(215, 155);
        drag(centre, centre + QPoint(30, 0));
        QTest::keyClick(m_win, Qt::Key_Return);
        auto ref = wy::new_editor();
        ref->set_tool(ed().tool());
        // 30 item px at 1.5× is 20 in the pixels it was drawn in.
        const std::vector<float> v{float((oa.x() + ob.x()) / 2 + 20 * dpr()), float((oa.y() + ob.y()) / 2),
                                   float(std::abs(ob.x() - oa.x())), float(std::abs(ob.y() - oa.y()))};
        ref->add_shape(toXf(drawnIn), 3, rust::Slice<const float>(v.data(), v.size()));
        const double d = geometryDiff(ed(), *ref);
        QVERIFY2(d < 1e-2, qPrintable(QStringLiteral("differs by %1").arg(d)));
    }

    void clickWithoutDragAddsNoShape()
    {
        m_canvas->setMode(8);
        click(QPoint(100, 100));
        QVERIFY(!m_canvas->canUndo());
        QCOMPARE(ed().snapshot()->ops().size(), size_t(0));
    }

    void polylineTakesAPointPerClickAndReturnFinishes()
    {
        tiltView();
        m_canvas->setMode(8);
        m_canvas->setShapeKind(3);
        const QPoint pts[] = {{60, 60}, {200, 80}, {150, 220}};
        for (QPoint p : pts)
            click(p);
        QVERIFY(!m_canvas->canUndo()); // still being drawn
        QTest::keyClick(m_win, Qt::Key_Return);
        std::vector<float> v;
        for (QPoint p : pts)
            v.insert(v.end(), {float(out(p).x()), float(out(p).y()), 1});
        QCOMPARE(geometryDiff(ed(), *reference(1, v)), 0.0);
        m_canvas->undo();
        QVERIFY(!m_canvas->canUndo());
    }

    void polygonFinishesWithADoubleClick()
    {
        m_canvas->setMode(8);
        m_canvas->setShapeKind(4);
        const QPoint pts[] = {{60, 60}, {200, 80}, {150, 220}};
        for (QPoint p : pts)
            click(p);
        click(pts[2]); // the second click of a double-click adds no point
        QVERIFY(m_canvas->canUndo());
        std::vector<float> v;
        for (QPoint p : pts)
            v.insert(v.end(), {float(out(p).x()), float(out(p).y()), 1});
        QCOMPARE(geometryDiff(ed(), *reference(2, v)), 0.0);
    }

    void draggingMovesTheNewPolylinePoint()
    {
        m_canvas->setMode(8);
        m_canvas->setShapeKind(3);
        click(QPoint(60, 60));
        drag(QPoint(200, 80), QPoint(220, 150));
        QTest::keyClick(m_win, Qt::Key_Enter);
        const std::vector<float> v{float(out({60, 60}).x()), float(out({60, 60}).y()), 1,
                                   float(out({220, 150}).x()), float(out({220, 150}).y()), 1};
        QCOMPARE(geometryDiff(ed(), *reference(1, v)), 0.0);
    }

    void escapeCancelsAPolyline()
    {
        m_canvas->setMode(8);
        m_canvas->setShapeKind(3);
        click(QPoint(60, 60));
        click(QPoint(200, 80));
        QTest::keyClick(m_win, Qt::Key_Escape);
        QVERIFY(!m_canvas->canUndo());
        QCOMPARE(ed().snapshot()->ops().size(), size_t(0));
        QCOMPARE(ed().live_snapshot()->ops().size(), size_t(0)); // the preview is gone
    }

    void changingToolOrShapeFinishesAPolyline()
    {
        m_canvas->setMode(8);
        m_canvas->setShapeKind(3);
        click(QPoint(60, 60));
        click(QPoint(200, 80));
        m_canvas->setShapeKind(4);
        QCOMPARE(ed().snapshot()->ops().size(), size_t(1));
        click(QPoint(60, 160));
        click(QPoint(200, 180));
        m_canvas->setMode(0);
        QCOMPARE(ed().snapshot()->ops().size(), size_t(2));
        // A single point isn't a shape.
        m_canvas->setMode(8);
        click(QPoint(90, 90));
        m_canvas->setMode(0);
        QCOMPARE(ed().snapshot()->ops().size(), size_t(2));
    }

    // ---- Layer tools -----------------------------------------------------

    void layerTools_data()
    {
        QTest::addColumn<int>("mode");
        QTest::newRow("scale") << 4;
        QTest::newRow("move") << 5;
        QTest::newRow("rotate") << 6;
    }

    // Each drag transforms the active layer about the window centre, as
    // seen on screen: canvas matrix V⁻¹·X·V·old.
    void layerTools()
    {
        QFETCH(int, mode);
        drag(QPoint(100, 100), QPoint(250, 160)); // something to move
        tiltView();
        const Affine2 v = view();
        const Affine2 before = layerMatrix(0);
        m_canvas->setMode(mode);
        const QPoint a(300, 200), b(240, 120);
        press(a);
        move((a + b) / 2);
        move(b);
        // While dragging: a preview only, the document unchanged.
        QVERIFY(m_canvas->m_drag == DocCanvas::Drag::Layer);
        QVERIFY(!(m_canvas->m_layerPreview == Affine2{}));
        QVERIFY(near(layerMatrix(0), before));
        release(b);

        const QPointF c = m_canvas->outputCentre(), oa = out(a), ob = out(b);
        Affine2 x;
        if (mode == 4) {
            const double k = std::pow(1.01, a.y() - b.y());
            x = Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-c.x(), -c.y());
        } else if (mode == 5) {
            x = Affine2::translate(ob.x() - oa.x(), ob.y() - oa.y());
        } else {
            const double angle = std::atan2(ob.y() - c.y(), ob.x() - c.x()) - std::atan2(oa.y() - c.y(), oa.x() - c.x());
            x = Affine2::translate(c.x(), c.y()) * Affine2::rotate(angle) * Affine2::translate(-c.x(), -c.y());
        }
        const Affine2 expected = v.inverse() * x * v * before;
        QVERIFY2(near(layerMatrix(0), expected),
                 qPrintable(describe(layerMatrix(0)) + QStringLiteral(" != ") + describe(expected)));
        QVERIFY(m_canvas->m_layerPreview == Affine2{});
        m_canvas->undo();
        QVERIFY(near(layerMatrix(0), before));
    }

    void arrowKeysNudgeTheLayer()
    {
        drag(QPoint(100, 100), QPoint(250, 160));
        m_canvas->setMode(5);
        QTest::keyClick(m_win, Qt::Key_Right);
        QTest::keyClick(m_win, Qt::Key_Up, Qt::ShiftModifier);
        const Affine2 m = layerMatrix(0);
        QVERIFY2(near(m, Affine2::translate(dpr(), 10 * dpr())), qPrintable(describe(m)));
        m_canvas->undo(); // each nudge is its own step
        QVERIFY(near(layerMatrix(0), Affine2::translate(dpr(), 0)));
    }

    void layerToolsRefuseHiddenLayers()
    {
        drag(QPoint(100, 100), QPoint(250, 160));
        m_canvas->setLayerVisible(0, false);
        m_canvas->setMode(5);
        drag(QPoint(200, 150), QPoint(260, 180));
        QVERIFY(near(layerMatrix(0), Affine2{}));
        QVERIFY(m_canvas->status().contains(QStringLiteral("hidden"), Qt::CaseInsensitive));
        QTest::keyClick(m_win, Qt::Key_Left);
        QVERIFY(near(layerMatrix(0), Affine2{}));
    }

    void clickWithoutDragDoesntTransform()
    {
        drag(QPoint(100, 100), QPoint(250, 160));
        m_canvas->setMode(5);
        m_canvas->undo();
        click(QPoint(200, 150));
        QVERIFY(!m_canvas->canUndo());
    }

    // ---- Colour picker ---------------------------------------------------

    void pickerReadsTheCanvas()
    {
        m_canvas->setTool({{QStringLiteral("kind"), 0},
                           {QStringLiteral("color"), QColor(200, 30, 40)},
                           {QStringLiteral("size"), 60.0},
                           {QStringLiteral("sizeMin"), 0.0},
                           {QStringLiteral("opacity"), 1.0},
                           {QStringLiteral("opacityMin"), 0.0},
                           {QStringLiteral("noise"), 0.0},
                           {QStringLiteral("eraser"), false}});
        press(QPoint(80, 150));
        for (int x = 90; x <= 320; x += 10)
            move(QPoint(x, 150));
        release(QPoint(320, 150));
        m_canvas->setMode(7);
        QSignalSpy spy(m_canvas, &DocCanvas::colorPicked);

        click(QPoint(200, 150));
        QVERIFY(spy.wait(3000));
        const QColor ink = spy.takeLast().at(0).value<QColor>();
        QVERIFY2(std::abs(ink.red() - 200) <= 2 && std::abs(ink.green() - 30) <= 2 && std::abs(ink.blue() - 40) <= 2,
                 qPrintable(ink.name()));

        click(QPoint(20, 20)); // paper
        QVERIFY(spy.wait(3000));
        const QColor paper = spy.takeLast().at(0).value<QColor>();
        const wy::Rgba p = ed().snapshot()->paper();
        QVERIFY2(std::abs(paper.redF() - p.r) < 0.01 && std::abs(paper.greenF() - p.g) < 0.01
                     && std::abs(paper.blueF() - p.b) < 0.01,
                 qPrintable(paper.name()));
        QCOMPARE(ed().snapshot()->ops().size(), size_t(1)); // picking changes nothing
    }

    // ---- Space drags ---------------------------------------------------------

    // Space + drag pans, with Cmd/Ctrl zooms, with Shift rotates (the view;
    // nothing is drawn). With a layer tool chosen they move, scale and
    // rotate the active layer instead.
    void spaceDragsTransformTheViewOrTheLayer()
    {
        drag(QPoint(80, 150), QPoint(200, 120)); // something on the layer
        auto spaceDrag = [&](QPoint a, QPoint b, Qt::KeyboardModifiers m) {
            QTest::keyPress(m_win, Qt::Key_Space);
            drag(a, b, m);
            QTest::keyRelease(m_win, Qt::Key_Space);
        };
        const bool undoBefore = m_canvas->canUndo();
        Affine2 v0 = view();
        spaceDrag(QPoint(200, 150), QPoint(240, 170), {});
        QVERIFY(!near(view(), v0));
        QCOMPARE(view().uniformScale(), v0.uniformScale()); // pan only
        v0 = view();
        spaceDrag(QPoint(200, 150), QPoint(200, 100), Qt::ControlModifier);
        QVERIFY2(view().uniformScale() > v0.uniformScale() * 1.3, qPrintable(describe(view()))); // dragged up: zoom in
        v0 = view();
        spaceDrag(QPoint(300, 150), QPoint(200, 50), Qt::ShiftModifier);
        QVERIFY(std::abs(std::atan2(view().b, view().a) - std::atan2(v0.b, v0.a)) > 0.3); // rotated
        QCOMPARE(m_canvas->canUndo(), undoBefore); // view changes only

        // A layer tool: the layer moves, the view doesn't.
        m_canvas->setMode(5);
        v0 = view();
        Affine2 l0 = layerMatrix(0);
        spaceDrag(QPoint(200, 150), QPoint(200, 100), Qt::ControlModifier);
        QVERIFY(near(view(), v0));
        QVERIFY2(std::abs(layerMatrix(0).uniformScale() - l0.uniformScale()) > 0.1, qPrintable(describe(layerMatrix(0))));
        l0 = layerMatrix(0);
        spaceDrag(QPoint(200, 150), QPoint(230, 150), {});
        QVERIFY(!near(layerMatrix(0), l0));
        QCOMPARE(layerMatrix(0).uniformScale(), l0.uniformScale());
        QCOMPARE(m_canvas->mode(), 5); // the tool stays
    }

    // ---- Export, Save Selection As ----------------------------------------

    // Export renders the window's view: at the window's size it matches the
    // screen, and twice the size shows the same picture, larger.
    void exportShowsTheWindowsView()
    {
        tiltView();
        drag(QPoint(100, 100), QPoint(250, 160));
        QTRY_VERIFY(!m_canvas->m_editor->moving_selection());
        const QSize size = m_canvas->exportSize();
        QCOMPARE(size, QSize(qRound(400 * dpr()), qRound(300 * dpr())));
        const QString png = m_dir.filePath(QStringLiteral("export.png"));
        const QString jpg = m_dir.filePath(QStringLiteral("export2x.jpg"));
        QVERIFY(m_canvas->exportImage(QUrl::fromLocalFile(png), size.width(), size.height()));
        QVERIFY(m_canvas->exportImage(QUrl::fromLocalFile(jpg), size.width() * 2, size.height() * 2));
        const QImage a = QImage(png).convertToFormat(QImage::Format_RGB32);
        const QImage b = QImage(jpg).convertToFormat(QImage::Format_RGB32);
        QCOMPARE(a.size(), size);
        QCOMPARE(b.size(), size * 2);
        m_win->update();
        const QImage screen = m_win->grabWindow().convertToFormat(QImage::Format_RGB32);
        QCOMPARE(screen.size(), size);
        const QImage half = b.scaled(size, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
        double screenDiff = 0, halfDiff = 0;
        int ink = 0;
        for (int y = 0; y < size.height(); ++y)
            for (int x = 0; x < size.width(); ++x) {
                const int g = qGray(a.pixel(x, y));
                ink += g < 128;
                screenDiff += std::abs(g - qGray(screen.pixel(x, y)));
                halfDiff += std::abs(g - qGray(half.pixel(x, y)));
            }
        const double n = double(size.width()) * size.height();
        QVERIFY2(ink > 100, "the stroke is in the export");
        QVERIFY2(screenDiff / n < 0.5, qPrintable(QString::number(screenDiff / n)));
        QVERIFY2(halfDiff / n < 2, qPrintable(QString::number(halfDiff / n)));
    }

    // Save Selection As writes every layer's part of the selection, with
    // the current view, and counts as a recent file; nothing selected
    // writes nothing.
    void saveSelectionWritesANewDocument()
    {
        tiltView();
        drag(QPoint(100, 100), QPoint(250, 160));
        m_canvas->addLayer();
        drag(QPoint(100, 200), QPoint(250, 220));
        QSignalSpy used(m_canvas, &DocCanvas::fileUsed);
        const QString path = m_dir.filePath(QStringLiteral("part.art"));
        QVERIFY(!m_canvas->saveSelectionAs(QUrl::fromLocalFile(path))); // no selection
        m_canvas->setSelectionRect(QRectF(out(QPoint(140, 260)), out(QPoint(200, 80))).normalized());
        QVERIFY(m_canvas->saveSelectionAs(QUrl::fromLocalFile(m_dir.filePath(QStringLiteral("part")))));
        QCOMPARE(used.size(), 1);
        QCOMPARE(used[0][0].toUrl(), QUrl::fromLocalFile(path)); // .art added
        auto e = wy::open_editor(path.toStdString());
        QCOMPARE(e->layer_order().size(), size_t(2));
        QVERIFY(near(Affine2::from(e->saved_view()), view()));
        QCOMPARE(e->pins().size(), size_t(0));
        QVERIFY(!m_canvas->modified() || m_canvas->canUndo()); // the drawing itself is unchanged
        m_canvas->setSelectionRect(QRectF(out(QPoint(300, 290)), out(QPoint(390, 250))).normalized());
        QVERIFY(!m_canvas->saveSelectionAs(QUrl::fromLocalFile(m_dir.filePath(QStringLiteral("empty.art")))));
        QVERIFY(!QFile::exists(m_dir.filePath(QStringLiteral("empty.art"))));
    }

    // ---- Import Image ------------------------------------------------------

    // An imported image lands centred on a new layer with the selection
    // handles to place it; a click outside ends that and brings the tool back.
    // ---- Preferences -----------------------------------------------------

    // Freehand curve smoothing levels are Mischief's 4, 8, 16 and 24
    // curve-fit passes.
    void smoothingPreferenceSetsThePasses()
    {
        m_canvas->setSmoothing(3);
        // A wobbly line (corners aren't smoothed).
        std::vector<QPoint> path;
        for (int i = 0; i <= 40; ++i)
            path.emplace_back(60 + 6 * i, 150 + (i % 2 ? 3 : -3) + int(20 * std::sin(i * 0.3)));
        auto drawn = [&](wy::Editor &e) {
            e.begin_stroke(toXf(view()), float(out(path[0]).x()), float(out(path[0]).y()), 1);
            for (size_t i = 1; i < path.size(); ++i)
                e.add_sample(float(out(path[i]).x()), float(out(path[i]).y()), 1);
            e.end_stroke();
        };
        press(path[0]);
        for (size_t i = 1; i < path.size(); ++i)
            move(path[i]);
        release(path.back());
        auto smoothest = wy::new_editor();
        smoothest->set_tool(ed().tool());
        smoothest->set_smoothing(24);
        drawn(*smoothest);
        auto defaults = wy::new_editor();
        defaults->set_tool(ed().tool());
        drawn(*defaults);
        // The release repeats the last point, which dedupe drops.
        QCOMPARE(geometryDiff(ed(), *smoothest), 0.0);
        QVERIFY(geometryDiff(ed(), *defaults) > 0.1);
        m_canvas->setSmoothing(0);
        // A new drawing keeps the preference.
        m_canvas->setSmoothing(2);
        m_canvas->newDocument();
        QCOMPARE(m_canvas->smoothing(), 2);
        m_canvas->setSmoothing(0);
    }

    // The pressure curve maps pen pressure before the stroke is recorded;
    // mouse strokes keep pressure 1, and with no curve pen pressure is
    // recorded exactly as it came.
    void pressureCurveMapsPenPressureOnly()
    {
        QPointingDevice pen(QStringLiteral("test pen"), 1, QInputDevice::DeviceType::Stylus, QPointingDevice::PointerType::Pen,
                            QInputDevice::Capability::Position | QInputDevice::Capability::Pressure, 1, 3);
        std::vector<QPoint> path;
        std::vector<float> raw;
        for (int i = 0; i <= 30; ++i) {
            path.emplace_back(60 + 9 * i, 150 + int(40 * std::sin(i * 0.2)));
            raw.push_back(0.1f + 0.8f * float(i) / 30);
        }
        auto penStroke = [&] {
            auto send = [&](QEvent::Type type, size_t i) {
                const QPointF p(path[i]), g = m_win->mapToGlobal(p);
                const Qt::MouseButtons held = type == QEvent::TabletRelease ? Qt::NoButton : Qt::LeftButton;
                QTabletEvent e(type, &pen, p, g, raw[i], 0, 0, 0, 0, 0, {}, Qt::LeftButton, held);
                QCoreApplication::sendEvent(m_win, &e);
            };
            send(QEvent::TabletPress, 0);
            for (size_t i = 1; i < path.size(); ++i)
                send(QEvent::TabletMove, i);
            send(QEvent::TabletRelease, path.size() - 1); // repeats the last point
        };
        auto mouseStroke = [&] {
            press(path[0]);
            for (size_t i = 1; i < path.size(); ++i)
                move(path[i]);
            release(path.back());
        };
        // A reference drawn with pressure f(raw).
        auto reference = [&](auto f) {
            auto e = wy::new_editor();
            e->set_tool(ed().tool());
            e->set_smoothing(4);
            e->begin_stroke(toXf(view()), float(out(path[0]).x()), float(out(path[0]).y()), f(raw[0]));
            for (size_t i = 1; i < path.size(); ++i)
                e->add_sample(float(out(path[i]).x()), float(out(path[i]).y()), f(raw[i]));
            e->end_stroke();
            return e;
        };
        const auto unchanged = [](float p) { return p; };

        // No curve: exactly the raw pressure.
        penStroke();
        QCOMPARE(geometryDiff(ed(), *reference(unchanged)), 0.0);
        m_canvas->newDocument();

        // A curve that never reaches full output, so mouse pressure 1
        // shows whether it was mapped.
        const std::vector<float> points{0, 0, 0.5f, 0.4f, 1, 0.5f};
        m_canvas->setPressureCurve({0, 0, 0.5, 0.4, 1, 0.5});
        const rust::Vec<float> table = wy::pressure_curve_table(rust::Slice<const float>(points.data(), points.size()));
        const auto mapped = [&](float p) { return wy::map_pressure(rust::Slice<const float>(table.data(), table.size()), p); };
        QVERIFY(std::abs(mapped(1.0f) - 0.5f) < 1e-6);
        penStroke();
        QCOMPARE(geometryDiff(ed(), *reference(mapped)), 0.0);
        QVERIFY(geometryDiff(ed(), *reference(unchanged)) > 0.1);
        m_canvas->newDocument();

        mouseStroke();
        QCOMPARE(geometryDiff(ed(), *reference([](float) { return 1.0f; })), 0.0);
        m_canvas->newDocument();

        // A new drawing keeps the curve; an empty list clears it.
        QCOMPARE(m_canvas->pressureCurve().size(), 6);
        m_canvas->setPressureCurve({});
        penStroke();
        QCOMPARE(geometryDiff(ed(), *reference(unchanged)), 0.0);
    }

    // The curve editor's view of the engine's curve: valid points, and
    // samples that rise and match the canvas's mapping.
    void pressureCurveToolsForTheEditor()
    {
        QCOMPARE(PressureCurveTools::normalized({}), (QVariantList{0.0, 0.0, 1.0, 1.0}));
        // Unsorted and falling: sorted, the lower point raised.
        const QVariantList n = PressureCurveTools::normalized({0.8, 0.2, 0.2, 0.9});
        QCOMPARE(n.size(), 8);
        QVERIFY(std::abs(n.at(4).toDouble() - 0.8) < 1e-6);
        QVERIFY(std::abs(n.at(5).toDouble() - 0.9) < 1e-6);
        const QVariantList light{0, 0, 0.3, 0.65, 0.75, 1, 1, 1};
        const QVariantList s = PressureCurveTools::samples(light, 101);
        QCOMPARE(s.size(), 101);
        for (int i = 1; i < s.size(); ++i)
            QVERIFY(s.at(i).toDouble() >= s.at(i - 1).toDouble());
        QVERIFY(std::abs(s.at(30).toDouble() - 0.65) < 1e-3);
        QCOMPARE(s.at(80).toDouble(), 1.0);
    }

    // The cursor preference applies while drawing (brush and shapes); the
    // other tools keep the arrow.
    void cursorPreferenceAppliesWhileDrawing()
    {
        m_canvas->setCursorStyle(1);
        QCOMPARE(m_canvas->cursor().shape(), Qt::CrossCursor);
        m_canvas->setMode(8);
        QCOMPARE(m_canvas->cursor().shape(), Qt::CrossCursor);
        m_canvas->setMode(2);
        QCOMPARE(m_canvas->cursor().shape(), Qt::ArrowCursor);
        m_canvas->setMode(0);
        m_canvas->setCursorStyle(2);
        QCOMPARE(m_canvas->cursor().shape(), Qt::BlankCursor);
        // Brush size: a circle as wide as the pen (device pixels).
        m_canvas->setTool({{QStringLiteral("size"), 40.0}});
        m_canvas->setCursorStyle(0);
        QCOMPARE(m_canvas->cursor().shape(), Qt::BitmapCursor);
        const QPixmap ring = m_canvas->cursor().pixmap();
        QVERIFY(std::abs(ring.width() - (40 + 4 * dpr())) <= 2);
        m_canvas->setTool({{QStringLiteral("size"), 80.0}});
        QVERIFY(m_canvas->cursor().pixmap().width() > ring.width() + 30);
        m_canvas->setCursorStyle(3);
        QCOMPARE(m_canvas->cursor().shape(), Qt::ArrowCursor);
        m_canvas->setTool({{QStringLiteral("size"), 20.0}});
    }

    // Scale Brush Width with Canvas Zoom: the pen's sizes follow the zoom
    // from when it was turned on, the largest kept within 2–128 px.
    void brushWidthCanFollowTheZoom()
    {
        m_canvas->setTool({{QStringLiteral("size"), 20.0}, {QStringLiteral("sizeMin"), 0.5}});
        const QPointF c(200, 150);
        m_canvas->zoomAt(c, 3); // zoom before turning it on doesn't count
        m_canvas->setScaleBrushWithZoom(true);
        QCOMPARE(ed().tool().size, 20.0f);
        m_canvas->zoomAt(c, 2);
        QVERIFY(std::abs(ed().tool().size - 40) < 1e-3);
        QVERIFY(std::abs(ed().tool().size_min - 0.5) < 1e-4);
        m_canvas->zoomAt(c, 5);
        // 200 px is kept to 128; the smallest (100 px) isn't.
        QVERIFY(std::abs(ed().tool().size - 128) < 1e-3);
        QVERIFY(std::abs(ed().tool().size_min - (128.0 - 100.0) / 128.0) < 1e-4);
        // The brush panel's size is unchanged.
        QCOMPARE(m_canvas->tool().value(QStringLiteral("size")).toDouble(), 20.0);
        m_canvas->setScaleBrushWithZoom(false);
        QCOMPARE(ed().tool().size, 20.0f);
        m_canvas->zoomAt(c, 0.5);
        QCOMPARE(ed().tool().size, 20.0f);
        m_canvas->setTool({{QStringLiteral("sizeMin"), 1.0}});
    }

    void importedImageIsPlacedWithTheHandles()
    {
        tiltView();
        QImage black(60, 40, QImage::Format_RGB32);
        black.fill(Qt::black);
        const QString path = m_dir.filePath(QStringLiteral("black.png"));
        QVERIFY(black.save(path));
        auto centre = [&] {
            const QVariantList c = m_canvas->selection();
            QPointF sum;
            for (const QVariant &p : c)
                sum += p.toPointF();
            return c.size() == 4 ? sum / 4 : QPointF(-1, -1);
        };
        auto inkAt = [&](QPoint p) {
            const QImage screen = m_win->grabWindow();
            return qGray(screen.pixel(qRound(p.x() * screen.devicePixelRatio()), qRound(p.y() * screen.devicePixelRatio()))) < 64;
        };

        m_canvas->importImage(QUrl::fromLocalFile(path));
        QCOMPARE(m_canvas->layers().size(), 2);
        QCOMPARE(m_canvas->activeLayer(), 1);
        QCOMPARE(m_canvas->mode(), 9);
        QVERIFY(m_canvas->movingSelection());
        QVERIFY2(QLineF(centre(), QPointF(200, 150)).length() < 0.5, qPrintable(QString::number(centre().x())));
        const QVariantList corners = m_canvas->selection();
        QCOMPARE(QLineF(corners[0].toPointF(), corners[1].toPointF()).length(), 60 / dpr()); // its own size, unrotated
        QTRY_VERIFY(inkAt(QPoint(200, 150)));

        drag(QPoint(200, 150), QPoint(120, 100)); // moved
        QVERIFY(ed().placing_image());
        QVERIFY(QLineF(centre(), QPointF(120, 100)).length() < 0.5);
        QTRY_VERIFY(inkAt(QPoint(120, 100)));
        QVERIFY(!inkAt(QPoint(200, 150)));

        click(QPoint(350, 260)); // outside: done
        QVERIFY(!ed().placing_image());
        QVERIFY(!m_canvas->movingSelection());
        QCOMPARE(m_canvas->mode(), 0);
        QCOMPARE(m_canvas->layers().size(), 2);
        QVERIFY(!inkAt(QPoint(350, 260))); // the click didn't draw
        QVERIFY(inkAt(QPoint(120, 100)));

        m_canvas->undo(); // one step: the layer and the image
        QCOMPARE(m_canvas->layers().size(), 1);
        QTRY_VERIFY(!inkAt(QPoint(120, 100)));
        m_canvas->redo();
        QTRY_VERIFY(inkAt(QPoint(120, 100)));

        QFile junk(m_dir.filePath(QStringLiteral("junk.png")));
        QVERIFY(junk.open(QIODevice::WriteOnly) && junk.write("not an image") > 0);
        junk.close();
        m_canvas->importImage(QUrl::fromLocalFile(junk.fileName()));
        QVERIFY2(m_canvas->status().contains(QStringLiteral("unsupported")), qPrintable(m_canvas->status()));
        QCOMPARE(m_canvas->layers().size(), 2);
        QVERIFY(!m_canvas->movingSelection());
    }

    // ---- Opening -----------------------------------------------------------

    void opensOnAWorkerThread()
    {
        drag(QPoint(100, 100), QPoint(250, 160));
        m_canvas->addLayer();
        drag(QPoint(100, 200), QPoint(250, 220));
        const QString path = m_dir.filePath(QStringLiteral("two-layers.art"));
        QVERIFY(m_canvas->saveAs(QUrl::fromLocalFile(path)));

        m_canvas->newDocument();
        QCOMPARE(m_canvas->layers().size(), 1);
        m_canvas->open(QUrl::fromLocalFile(path));
        QVERIFY(m_canvas->status().startsWith(QStringLiteral("Opening"))); // returns before it's loaded
        QTRY_COMPARE(m_canvas->layers().size(), 2);
        QCOMPARE(m_canvas->documentName(), QStringLiteral("two-layers.art"));
        QVERIFY(m_canvas->savePath().isEmpty()); // only Save As overwrites it
        QVERIFY(!m_canvas->modified());
        QCOMPARE(ed().snapshot()->ops().size(), size_t(2));
    }

    // Open Recent's labels: the file's name, decoded (Android's content://
    // names come from Android through the same QFileInfo call).
    void fileLabelIsTheFilesName()
    {
        QCOMPARE(m_canvas->fileLabel(QUrl::fromLocalFile(m_dir.filePath(QStringLiteral("my drawing é.art")))),
                 QStringLiteral("my drawing é.art"));
        QCOMPARE(m_canvas->fileLabel(QUrl(QStringLiteral("file:///tmp/a%20b.art"))), QStringLiteral("a b.art"));
    }

    void openErrorsAreReported()
    {
        m_canvas->open(QUrl::fromLocalFile(m_dir.filePath(QStringLiteral("missing.art"))));
        QTRY_VERIFY(m_canvas->status().startsWith(QStringLiteral("Couldn't open")));
        QVERIFY(m_canvas->documentName().isEmpty()); // a new drawing
    }

    // The engine's error codes become messages (bridgeErrorText): a file
    // that isn't a drawing, and one cut short.
    void openErrorsSayWhy()
    {
        const QString notArt = m_dir.filePath(QStringLiteral("notes.art"));
        QFile text(notArt);
        QVERIFY(text.open(QIODevice::WriteOnly));
        text.write("not a drawing");
        text.close();
        m_canvas->open(QUrl::fromLocalFile(notArt));
        QTRY_COMPARE(m_canvas->status(), QStringLiteral("Couldn't open notes.art: it isn't a Mischief drawing"));

        const QString whole = m_dir.filePath(QStringLiteral("whole.art"));
        drag(QPoint(100, 100), QPoint(250, 160));
        QVERIFY(m_canvas->saveAs(QUrl::fromLocalFile(whole)));
        QFile file(whole);
        QVERIFY(file.open(QIODevice::ReadOnly));
        const QByteArray bytes = file.readAll();
        file.close();
        const QString cut = m_dir.filePath(QStringLiteral("cut.art"));
        QFile cutFile(cut);
        QVERIFY(cutFile.open(QIODevice::WriteOnly));
        cutFile.write(bytes.left(bytes.size() / 2));
        cutFile.close();
        m_canvas->open(QUrl::fromLocalFile(cut));
        QTRY_VERIFY(m_canvas->status().startsWith(QStringLiteral("Couldn't open cut.art: it's damaged")));
    }

    // Only the latest request counts: an older open finishing later, or one
    // overtaken by New, doesn't replace the document.
    void onlyTheLatestOpenCounts()
    {
        const QString path = m_dir.filePath(QStringLiteral("one.art"));
        drag(QPoint(100, 100), QPoint(250, 160));
        QVERIFY(m_canvas->saveAs(QUrl::fromLocalFile(path)));
        m_canvas->newDocument();

        m_canvas->open(QUrl::fromLocalFile(path));
        m_canvas->open(QUrl::fromLocalFile(m_dir.filePath(QStringLiteral("missing.art"))));
        QTRY_VERIFY(m_canvas->status().startsWith(QStringLiteral("Couldn't open")));
        QTest::qWait(300);
        QVERIFY(m_canvas->documentName().isEmpty()); // a new drawing

        m_canvas->open(QUrl::fromLocalFile(path));
        m_canvas->newDocument();
        QTest::qWait(500);
        QCOMPARE(ed().snapshot()->ops().size(), size_t(0));
    }

    // ---- Thumbnails --------------------------------------------------------

    void thumbnailsFollowEdits()
    {
        QSignalSpy spy(m_canvas, &DocCanvas::thumbnailsChanged);
        drag(QPoint(100, 100), QPoint(250, 160));
        QVERIFY(spy.wait(5000));
        // The worker may still be on the empty document's; wait for ink.
        auto ink = [&] {
            const QImage img = ThumbnailStore::instance().get(m_canvas->m_editorGeneration, 0);
            int n = 0;
            for (int y = 0; y < img.height(); ++y)
                for (int x = 0; x < img.width(); ++x)
                    n += qGray(img.pixel(x, y)) < 128;
            return n;
        };
        QTRY_VERIFY(ink() > 100);
        const QImage img = ThumbnailStore::instance().get(m_canvas->m_editorGeneration, 0);
        QCOMPARE(img.size(), QSize(140, 100));
        const QString url = m_canvas->thumbnailUrl(0);

        // Clearing updates it; the URL changes so QML reloads.
        m_canvas->clearActiveLayer();
        QTRY_COMPARE(ink(), 0);
        QTRY_VERIFY(m_canvas->thumbnailUrl(0) != url);
    }

    // ---- Selections ----------------------------------------------------------

    QRectF selectionRect() const
    {
        const QVariantList c = m_canvas->selection();
        if (c.size() != 4)
            return {};
        return QRectF(c[0].toPointF(), c[2].toPointF()).normalized();
    }
    wy::Rgba outputRect(QPoint a, QPoint b) const
    {
        const QRectF r = QRectF(out(a), out(b)).normalized();
        return {float(r.x()), float(r.y()), float(r.width()), float(r.height())};
    }

    void marqueeSelects()
    {
        m_canvas->setMode(9);
        drag(QPoint(100, 80), QPoint(220, 160));
        QCOMPARE(selectionRect(), QRectF(100, 80, 120, 80));
        QVERIFY(!m_canvas->movingSelection());
        drag(QPoint(320, 260), QPoint(250, 250), Qt::ShiftModifier); // square, towards the pointer
        QCOMPARE(selectionRect(), QRectF(250, 190, 70, 70));
        click(QPoint(30, 30)); // a click elsewhere drops it
        QVERIFY(m_canvas->selection().isEmpty());
        QVERIFY(!m_canvas->canUndo());
    }

    // Copy and paste as the editor does them: the copy lands centred on a
    // new layer and the layer move tool is chosen.
    void copyAndPaste()
    {
        tiltView();
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->setMode(9);
        drag(QPoint(150, 100), QPoint(250, 200));
        QVERIFY(!m_canvas->canPaste());
        m_canvas->copySelection();
        QVERIFY(m_canvas->canPaste());
        QVERIFY(m_canvas->selection().isEmpty()); // copying drops the selection, as in Mischief
        m_canvas->pasteSelection();
        QCOMPARE(m_canvas->mode(), 5);
        QCOMPARE(m_canvas->layers().size(), 2);

        auto ref = wy::new_editor();
        ref->set_tool(ed().tool());
        ref->begin_stroke(toXf(view()), float(out({80, 150}).x()), float(out({80, 150}).y()), 1);
        for (int i = 1; i <= 4; ++i) {
            const QPoint p = QPoint(80, 150) + (QPoint(320, 150) - QPoint(80, 150)) * i / 4;
            ref->add_sample(float(out(p).x()), float(out(p).y()), 1);
        }
        ref->add_sample(float(out({320, 150}).x()), float(out({320, 150}).y()), 1);
        ref->end_stroke();
        const wy::Rgba r = outputRect({150, 100}, {250, 200});
        QVERIFY(ref->copy_selection(toXf(view()), r));
        const float w = float(m_canvas->width() * dpr()), h = float(m_canvas->height() * dpr());
        QVERIFY(ref->paste(toXf(view()), (w - r.b) / 2, (h - r.a) / 2));
        QCOMPARE(geometryDiff(ed(), *ref), 0.0);
        QVERIFY(m_canvas->canUndo());
    }

    void cutClearsAndRefusesEmptyOrHidden()
    {
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->setMode(9);
        drag(QPoint(100, 20), QPoint(200, 60)); // nothing there
        m_canvas->cutSelection();
        QVERIFY(m_canvas->status().contains(QStringLiteral("Nothing")));
        QCOMPARE(ed().snapshot()->ops().size(), size_t(1));
        drag(QPoint(150, 100), QPoint(250, 200));
        m_canvas->cutSelection();
        QCOMPARE(ed().snapshot()->ops().size(), size_t(2)); // the stroke and the cut
        QVERIFY(m_canvas->canPaste());
        m_canvas->setLayerVisible(0, false);
        drag(QPoint(150, 100), QPoint(250, 200));
        m_canvas->copySelection();
        QVERIFY(m_canvas->status().contains(QStringLiteral("hidden"), Qt::CaseInsensitive));
    }

    void moveSelection_data()
    {
        QTest::addColumn<int>("handle"); // 0 move, 1 scale, 2 rotate
        QTest::newRow("move") << 0;
        QTest::newRow("scale") << 1;
        QTest::newRow("rotate") << 2;
    }

    // Dragging the selection moves, scales or rotates it about its centre,
    // as the editor's selection transform with the same matrix.
    void moveSelection()
    {
        QFETCH(int, handle);
        tiltView();
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->setMode(9);
        const QPoint a(150, 100), b(250, 200);
        drag(a, b);
        const wy::Rgba r = outputRect(a, b);
        const QPointF c(r.r + r.b / 2, r.g + r.a / 2);
        // Inside, on the bottom-right corner, or just outside it.
        const QPoint from = handle == 0 ? QPoint(200, 150) : handle == 1 ? b : b + QPoint(12, 12);
        const QPoint to = from + QPoint(40, -30);
        drag(from, to);
        QVERIFY(m_canvas->movingSelection());
        QCOMPARE(m_canvas->selection().size(), 4);

        Affine2 xf;
        double zoom = 1;
        const QPointF f = out(from), t = out(to);
        if (handle == 0) {
            xf = Affine2::translate(t.x() - f.x(), t.y() - f.y());
        } else if (handle == 1) {
            const double sx = 2 * std::abs(t.x() - c.x()) / r.b, sy = 2 * std::abs(t.y() - c.y()) / r.a;
            xf = Affine2::translate(c.x(), c.y()) * Affine2{sx, 0, 0, sy, 0, 0} * Affine2::translate(-c.x(), -c.y());
            zoom = (sx + sy) / 2;
        } else {
            const double angle = std::atan2(t.y() - c.y(), t.x() - c.x()) - std::atan2(f.y() - c.y(), f.x() - c.x());
            xf = Affine2::translate(c.x(), c.y()) * Affine2::rotate(angle) * Affine2::translate(-c.x(), -c.y());
        }
        QTest::keyClick(m_win, Qt::Key_Return);
        QVERIFY(!m_canvas->movingSelection());
        QVERIFY(m_canvas->selection().isEmpty());

        auto ref = wy::new_editor();
        ref->set_tool(ed().tool());
        ref->begin_stroke(toXf(view()), float(out({80, 150}).x()), float(out({80, 150}).y()), 1);
        for (int i = 1; i <= 4; ++i) {
            const QPoint p = QPoint(80, 150) + (QPoint(320, 150) - QPoint(80, 150)) * i / 4;
            ref->add_sample(float(out(p).x()), float(out(p).y()), 1);
        }
        ref->add_sample(float(out({320, 150}).x()), float(out({320, 150}).y()), 1);
        ref->end_stroke();
        QVERIFY(ref->begin_selection_transform(toXf(view()), r));
        ref->set_selection_transform(toXf(xf), float(zoom));
        QVERIFY(ref->end_selection_transform());
        const double d = geometryDiff(ed(), *ref);
        QVERIFY2(d < 1e-2, qPrintable(QStringLiteral("differs by %1").arg(d)));
        // One undo step puts it back.
        m_canvas->undo();
        QCOMPARE(ed().snapshot()->ops().size(), size_t(1));
    }

    void clickInsideWithoutMovingChangesNothing()
    {
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->setMode(9);
        drag(QPoint(150, 100), QPoint(250, 200));
        click(QPoint(200, 150));
        QVERIFY(m_canvas->movingSelection());
        click(QPoint(20, 20)); // elsewhere: finishes, and nothing moved
        QVERIFY(!m_canvas->movingSelection());
        QCOMPARE(ed().snapshot()->ops().size(), size_t(1));
        m_canvas->undo();
        QVERIFY(!m_canvas->canUndo()); // only the stroke was there to undo
    }

    // Edit > Transform Selection starts the move without a press; then a
    // drag anywhere inside moves it as usual. Nothing happens without a
    // selection, and a hidden layer is refused.
    void transformSelectionCommand()
    {
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->setMode(9);
        m_canvas->transformSelection(); // no selection yet
        QVERIFY(!m_canvas->movingSelection());
        drag(QPoint(150, 100), QPoint(250, 200));
        m_canvas->transformSelection();
        QVERIFY(m_canvas->movingSelection());
        QCOMPARE(m_canvas->selection().size(), 4);
        m_canvas->transformSelection(); // already moving: unchanged
        QVERIFY(m_canvas->movingSelection());
        drag(QPoint(200, 150), QPoint(200, 60));
        QTest::keyClick(m_win, Qt::Key_Return);
        QVERIFY(!m_canvas->movingSelection());
        QVERIFY(ed().snapshot()->ops().size() > 1);

        m_canvas->setLayerVisible(0, false);
        drag(QPoint(150, 100), QPoint(250, 200));
        m_canvas->transformSelection();
        QVERIFY(!m_canvas->movingSelection());
        QVERIFY(m_canvas->status().contains(QStringLiteral("hidden"), Qt::CaseInsensitive));
    }

    // ---- Flip, zoom keys, Clear Canvas -----------------------------------------

    // Flip Canvas mirrors the view about the window centre; twice undoes it.
    // + and − zoom ×1.5 and ×⅔ about the centre.
    void flipCanvasAndZoomSteps()
    {
        tiltView();
        const Affine2 v0 = view();
        const QPointF c = m_canvas->outputCentre();
        const Affine2 toC = Affine2::translate(c.x(), c.y()), fromC = Affine2::translate(-c.x(), -c.y());
        m_canvas->flipCanvas(true);
        QVERIFY2(near(view(), toC * Affine2{-1, 0, 0, 1, 0, 0} * fromC * v0), qPrintable(describe(view())));
        m_canvas->flipCanvas(true);
        QVERIFY(near(view(), v0));
        m_canvas->flipCanvas(false);
        QVERIFY(near(view(), toC * Affine2{1, 0, 0, -1, 0, 0} * fromC * v0));
        m_canvas->flipCanvas(false);
        m_canvas->zoomStep(true);
        QVERIFY(near(view(), toC * Affine2::scale(1.5) * fromC * v0));
        QVERIFY(std::abs(m_canvas->zoom() - 1.5 * v0.uniformScale()) < 1e-6);
        m_canvas->zoomStep(false);
        QVERIFY(near(view(), v0));
        QVERIFY(!m_canvas->canUndo()); // view changes aren't edits
    }

    // View All Strokes fits the drawing's on-screen bounds to the window
    // and centres it, keeping the rotation; View All Pins does the same
    // with the points the pins centre.
    // Touch: one finger draws; a second finger drops that stroke and the
    // two pan and zoom about their centre; after a gesture the finger left
    // down does nothing.
    void oneFingerDraws()
    {
        QPointingDevice *touch = touchDevice();
        QTest::touchEvent(m_win, touch).press(0, QPoint(100, 100));
        for (int i = 1; i <= 4; ++i)
            QTest::touchEvent(m_win, touch).move(0, QPoint(100 + 30 * i, 100 + 10 * i));
        QTest::touchEvent(m_win, touch).release(0, QPoint(220, 140));
        QVERIFY(m_canvas->canUndo());
    }

    void twoFingersPanAndZoom()
    {
        QPointingDevice *touch = touchDevice();
        tiltView();
        const Affine2 v0 = view();
        const QPoint a(100, 100), b(200, 150), a1(60, 120), b1(260, 220);
        QTest::touchEvent(m_win, touch).press(0, a);
        QTest::touchEvent(m_win, touch).move(0, a + QPoint(5, 0)); // the first finger starts a stroke
        // (QTest's stationary() gives a held finger a bogus position, so
        // held fingers are sent as moves to where they are.)
        QTest::touchEvent(m_win, touch).move(0, a + QPoint(5, 0)).press(1, b);
        QVERIFY(near(view(), v0));
        QTest::touchEvent(m_win, touch).move(0, a1).move(1, b1);
        const QPointF c0 = m_canvas->toOutput(QPointF(a + QPoint(5, 0) + b) / 2);
        const QPointF c1 = m_canvas->toOutput(QPointF(a1 + b1) / 2);
        const double k = QLineF(a1, b1).length() / QLineF(a + QPoint(5, 0), b).length();
        const Affine2 want = Affine2::translate(c1.x(), c1.y()) * Affine2::scale(k) * Affine2::translate(-c0.x(), -c0.y()) * v0;
        // (Qt Quick delivers touch moves with the next frame.)
        QTRY_VERIFY2(near(view(), want), qPrintable(describe(view())));
        // Lift one; the other moving doesn't draw or pan.
        QTest::touchEvent(m_win, touch).move(0, a1).release(1, b1);
        QTest::touchEvent(m_win, touch).move(0, QPoint(30, 30));
        QTest::touchEvent(m_win, touch).release(0, QPoint(30, 30));
        QVERIFY(near(view(), want));
        QVERIFY(!m_canvas->canUndo());
        // Fingers work again afterwards.
        QTest::touchEvent(m_win, touch).press(0, QPoint(100, 100));
        QTest::touchEvent(m_win, touch).move(0, QPoint(180, 120));
        QTest::touchEvent(m_win, touch).release(0, QPoint(200, 130));
        QVERIFY(m_canvas->canUndo());
    }

    // Two fingers turning: nothing below the threshold (8°), then the view
    // follows the turn beyond it, without jumping.
    void twoFingersRotatePastAThreshold()
    {
        QPointingDevice *touch = touchDevice();
        const Affine2 v0 = view();
        const QPointF centre(200, 150);
        auto at = [&](double degrees, double side) {
            const double r = qDegreesToRadians(degrees);
            return (centre + side * 100 * QPointF(std::cos(r), std::sin(r))).toPoint();
        };
        auto viewAngle = [](const Affine2 &v) { return qRadiansToDegrees(std::atan2(v.b, v.a)); };
        QTest::touchEvent(m_win, touch).press(0, at(0, -1));
        QTest::touchEvent(m_win, touch).move(0, at(0, -1)).press(1, at(0, 1));
        QTest::touchEvent(m_win, touch).move(0, at(5, -1)).move(1, at(5, 1));
        QTRY_VERIFY(!near(view(), v0, 1e-9)); // the event arrived (a tiny zoom from rounding)
        QVERIFY(std::abs(viewAngle(view()) - viewAngle(v0)) < 1e-9);
        // 30° on screen (clockwise, y down) is −30° in output pixels (y up);
        // the first 8° are taken by the threshold.
        QTest::touchEvent(m_win, touch).move(0, at(30, -1)).move(1, at(30, 1));
        const QPoint a = at(30, -1), b = at(30, 1);
        const double turned = -qRadiansToDegrees(std::atan2(b.y() - a.y(), b.x() - a.x()));
        QTRY_VERIFY2(std::abs(viewAngle(view()) - viewAngle(v0) - (turned + 8)) < 1e-6,
                     qPrintable(QString::number(viewAngle(view()))));
        QTest::touchEvent(m_win, touch).release(0, a).release(1, b);
        QVERIFY(!m_canvas->canUndo());
    }

    // A second finger landing during a shape drag drops the shape.
    void secondFingerDropsAShape()
    {
        QPointingDevice *touch = touchDevice();
        m_canvas->setMode(8);
        QTest::touchEvent(m_win, touch).press(0, QPoint(100, 100));
        QTest::touchEvent(m_win, touch).move(0, QPoint(160, 140));
        QTest::touchEvent(m_win, touch).move(0, QPoint(160, 140)).press(1, QPoint(250, 200));
        QTest::touchEvent(m_win, touch).release(0, QPoint(160, 140)).release(1, QPoint(250, 200));
        QVERIFY(!m_canvas->canUndo());
    }

    // Reset Canvas View goes to the plain view, as Mischief's does, even
    // when the drawing was saved with another.
    void resetViewIgnoresTheSavedView()
    {
        m_canvas->m_docView = Affine2::translate(40, 20) * Affine2::rotate(0.11) * Affine2::scale(0.9);
        m_canvas->m_user = {};
        tiltView();
        m_canvas->resetView();
        const Affine2 v = view();
        QVERIFY(std::abs(v.a - 1) < 1e-9 && std::abs(v.b) < 1e-9 && std::abs(v.c) < 1e-9 && std::abs(v.d - 1) < 1e-9);
        QVERIFY(std::abs(v.tx) < 1e-6 && std::abs(v.ty) < 1e-6);
    }

    void viewAllStrokesAndPins()
    {
        tiltView();
        drag(QPoint(60, 140), QPoint(160, 170));
        const double angle = std::atan2(view().b, view().a);
        m_canvas->viewAllStrokes();
        QVERIFY(std::abs(std::atan2(view().b, view().a) - angle) < 1e-9);
        const wy::Rgba b = ed().content_bounds(toXf(view()));
        const QPointF size = out(QPoint(400, 0)), c = m_canvas->outputCentre();
        QVERIFY(std::abs((b.r + b.b) / 2 - c.x()) < 1e-3 && std::abs((b.g + b.a) / 2 - c.y()) < 1e-3);
        // One side fills the window, the other fits inside it.
        const double fx = (b.b - b.r) / size.x(), fy = (b.a - b.g) / size.y();
        QVERIFY2(std::abs(std::max(fx, fy) - 1) < 1e-3, qPrintable(QStringLiteral("%1 %2").arg(fx).arg(fy)));
        QVERIFY(!m_canvas->modified() || m_canvas->canUndo()); // only the stroke is an edit

        // Two pins: the box round the points they centre fills the window
        // one way and is centred.
        m_canvas->resetView();
        m_canvas->addPin();
        m_canvas->panBy(QPointF(120, 50));
        m_canvas->addPin();
        m_canvas->zoomStep(true);
        m_canvas->viewAllPins();
        double x0 = HUGE_VAL, x1 = -HUGE_VAL, y0 = HUGE_VAL, y1 = -HUGE_VAL;
        for (const wy::PinInfo &pin : ed().pins()) {
            const Affine2 p = view() * Affine2::from(pin.matrix).inverse();
            x0 = std::min(x0, p.tx), x1 = std::max(x1, p.tx);
            y0 = std::min(y0, p.ty), y1 = std::max(y1, p.ty);
        }
        const QString pins = QStringLiteral("%1..%2 %3..%4").arg(x0).arg(x1).arg(y0).arg(y1);
        QVERIFY2(std::abs((x0 + x1) / 2 - c.x()) < 1e-3 && std::abs((y0 + y1) / 2 - c.y()) < 1e-3, qPrintable(pins));
        QVERIFY2(std::abs(std::max((x1 - x0) / size.x(), (y1 - y0) / size.y()) - 1) < 1e-3, qPrintable(pins));
    }

    // The glide between two views turns and zooms about the one screen
    // point the change leaves where it is, the short way round; a slide
    // goes straight; a mirrored view can't be reached by a gesture.
    void viewGlidePath()
    {
        auto near = [](const Affine2 &x, const Affine2 &y) {
            return std::abs(x.a - y.a) + std::abs(x.b - y.b) + std::abs(x.c - y.c) + std::abs(x.d - y.d) < 1e-9
                   && std::abs(x.tx - y.tx) + std::abs(x.ty - y.ty) < 1e-6;
        };
        auto apply = [](const Affine2 &m, QPointF p) {
            return QPointF(m.a * p.x() + m.c * p.y() + m.tx, m.b * p.x() + m.d * p.y() + m.ty);
        };
        const Affine2 from = Affine2::translate(30, -20) * Affine2::rotate(0.4) * Affine2::scale(1.3);
        const QPointF f(210, 140); // the fixed screen point
        const Affine2 change = Affine2::translate(f.x(), f.y()) * Affine2::rotate(3.0) * Affine2::scale(8)
                               * Affine2::translate(-f.x(), -f.y());
        const auto glide = ViewGlide::between(from, change * from);
        QVERIFY(glide);
        QVERIFY(near(glide->at(0), from));
        QVERIFY(near(glide->at(1), change * from));
        // Half way: half the turn, the zoom's geometric mean, and the
        // canvas point under f still under it.
        const Affine2 half = glide->at(0.5);
        const Affine2 expect = Affine2::translate(f.x(), f.y()) * Affine2::rotate(1.5) * Affine2::scale(std::sqrt(8.0))
                               * Affine2::translate(-f.x(), -f.y()) * from;
        QVERIFY(near(half, expect));
        const QPointF canvasAtF = apply(from.inverse(), f);
        for (double t : {0.1, 0.37, 0.8}) {
            const QPointF p = apply(glide->at(t), canvasAtF);
            QVERIFY2(QLineF(p, f).length() < 1e-6, qPrintable(QStringLiteral("%1: %2,%3").arg(t).arg(p.x()).arg(p.y())));
        }

        // Turning 300° the other way round is turning 60° this way.
        const auto turn = ViewGlide::between(from, Affine2::rotate(-5.0 * M_PI / 3) * from);
        QVERIFY(turn);
        const Affine2 mid = turn->at(0.5) * from.inverse();
        QVERIFY(std::abs(std::atan2(mid.b, mid.a) - M_PI / 6) < 1e-9);

        // A slide moves straight, at the same pace.
        const auto slide = ViewGlide::between(from, Affine2::translate(300, -120) * from);
        QVERIFY(slide);
        QVERIFY(near(slide->at(0.25), Affine2::translate(75, -30) * from));

        // Mirrored at one end only, or skewed: no gesture gets there.
        QVERIFY(!ViewGlide::between(from, Affine2{-1, 0, 0, 1, 0, 0} * from));
        QVERIFY(!ViewGlide::between(from, Affine2{1, 0, 0.5, 1, 0, 0} * from));
        // Mirrored at both ends is fine.
        const Affine2 flipped = Affine2{-1, 0, 0, 1, 0, 0} * from;
        QVERIFY(ViewGlide::between(flipped, Affine2::rotate(1) * flipped));
    }

    // Go to Pin glides there over a moment and ends on the pin exactly; a
    // press on the way stops it where it is.
    void goToPinGlides()
    {
        while (!ed().pins().empty())
            m_canvas->removePin(0);
        m_canvas->resetView();
        m_canvas->addPin();
        const Affine2 pinned = view();
        m_canvas->zoomAt(QPointF(300, 80), 3.0);
        tiltView();
        const Affine2 away = view();

        m_canvas->goToPin(0);
        QVERIFY(m_canvas->m_glide && m_canvas->m_glide->state() == QAbstractAnimation::Running);
        QTRY_VERIFY(m_canvas->m_glide->state() == QAbstractAnimation::Stopped);
        const Affine2 there = view();
        QVERIFY(std::abs(there.a - pinned.a) + std::abs(there.b - pinned.b) + std::abs(there.c - pinned.c)
                    + std::abs(there.d - pinned.d) < 1e-9
                && std::abs(there.tx - pinned.tx) + std::abs(there.ty - pinned.ty) < 1e-6);

        m_canvas->setView(away);
        m_canvas->goToPin(0);
        QTest::qWait(m_canvas->m_glide->duration() / 3);
        m_canvas->setMode(2); // pan: a click leaves the view
        click(QPoint(5, 5));
        m_canvas->setMode(0);
        QVERIFY(m_canvas->m_glide->state() == QAbstractAnimation::Stopped);
        const Affine2 stopped = view();
        QVERIFY(!(stopped == pinned) && !(stopped == away));
        QTest::qWait(50);
        QVERIFY(view() == stopped);

        // Changing the view another way stops it too.
        m_canvas->setView(away);
        m_canvas->goToPin(0);
        QTest::qWait(30);
        m_canvas->zoomStep(true);
        const Affine2 zoomed = view();
        QTest::qWait(50);
        QVERIFY(view() == zoomed);
        QVERIFY(m_canvas->m_glide->state() == QAbstractAnimation::Stopped);
        m_canvas->removePin(0);
    }

    // Flip Layer mirrors the active layer as seen on screen, about the
    // window centre, as one undoable layer transform; hidden layers refuse.
    void flipLayerMirrorsAboutTheCentre()
    {
        tiltView();
        drag(QPoint(80, 150), QPoint(200, 120));
        const Affine2 before = layerMatrix(0);
        m_canvas->flipLayer(true);
        const QPointF c = m_canvas->outputCentre();
        const Affine2 xf = Affine2::translate(c.x(), c.y()) * Affine2{-1, 0, 0, 1, 0, 0} * Affine2::translate(-c.x(), -c.y());
        const Affine2 want = view().inverse() * xf * view() * before;
        QVERIFY2(near(layerMatrix(0), want), qPrintable(describe(layerMatrix(0))));
        m_canvas->flipLayer(true);
        QVERIFY(near(layerMatrix(0), before));
        m_canvas->undo();
        m_canvas->undo();
        QVERIFY(near(layerMatrix(0), before));
        m_canvas->undo(); // the stroke
        QVERIFY(!m_canvas->canUndo());

        m_canvas->setLayerVisible(0, false);
        m_canvas->flipLayer(false);
        QVERIFY(!m_canvas->canUndo());
        QVERIFY(m_canvas->status().contains(QStringLiteral("hidden"), Qt::CaseInsensitive));
    }

    // Clear Canvas clears every layer, hidden ones too, in one undo step.
    void clearCanvasIsOneStep()
    {
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->addLayer();
        drag(QPoint(80, 100), QPoint(320, 100));
        m_canvas->setLayerVisible(m_canvas->activeLayer(), false);
        const size_t ops = ed().snapshot()->ops().size();
        m_canvas->clearCanvas();
        QVERIFY(ed().snapshot()->ops().size() > ops);
        m_canvas->undo();
        QCOMPARE(ed().snapshot()->ops().size(), ops);
    }

    void changingToolFinishesAMove()
    {
        drag(QPoint(80, 150), QPoint(320, 150));
        m_canvas->setMode(9);
        drag(QPoint(150, 100), QPoint(250, 200));
        drag(QPoint(200, 150), QPoint(200, 60));
        QVERIFY(m_canvas->movingSelection());
        m_canvas->setMode(0);
        QVERIFY(!m_canvas->movingSelection());
        QVERIFY(m_canvas->selection().isEmpty());
        QVERIFY(ed().snapshot()->ops().size() > 1);
    }

    // ---- Palettes (palettes.js) ----------------------------------------------

    void palettesFollowMischiefsRules()
    {
        QFile f(QStringLiteral(WASCAWY_SOURCE_DIR "/palettes.js"));
        QVERIFY(f.open(QIODevice::ReadOnly));
        QString code = QString::fromUtf8(f.readAll());
        code.remove(QStringLiteral(".pragma library")); // a QML directive
        QJSEngine js;
        js.installExtensions(QJSEngine::ConsoleExtension);
        const QJSValue r = js.evaluate(code);
        QVERIFY2(!r.isError(), qPrintable(r.toString()));
        auto run = [&](const QString &expr) {
            const QJSValue v = js.evaluate(expr);
            if (v.isError())
                qWarning() << expr << v.toString();
            return v;
        };
        auto names = [&](const QString &expr) {
            return run(QStringLiteral("JSON.stringify((%1).map(p => p.name))").arg(expr)).toString();
        };

        // Default names count up from the palette count, skipping used ones.
        QCOMPARE(names(QStringLiteral("add(load('', ''))")), QStringLiteral("[\"Swatch_1\",\"Swatch_2\"]"));
        QCOMPARE(names(QStringLiteral("add([empty('Swatch_2')])")), QStringLiteral("[\"Swatch_2\",\"Swatch_3\"]"));
        // At most 8.
        run(QStringLiteral("var l = load('', ''); for (let i = 0; i < 12; ++i) l = add(l)"));
        QCOMPARE(run(QStringLiteral("l.length")).toInt(), 8);
        QCOMPARE(run(QStringLiteral("l[3].colors.length")).toInt(), 18);
        // Removing the only palette leaves a new empty one.
        QCOMPARE(names(QStringLiteral("remove([empty('Mine')], 0)")), QStringLiteral("[\"Swatch_1\"]"));
        QCOMPARE(run(QStringLiteral("activeAfterRemove(3, 1, 4)")).toInt(), 2);
        QCOMPARE(run(QStringLiteral("activeAfterRemove(3, 3, 3)")).toInt(), 2);
        // Renaming ignores blank names; colours change only in their palette.
        QCOMPARE(names(QStringLiteral("rename(rename(l, 0, '  Skin  '), 1, ' ')")).left(24),
                 QStringLiteral("[\"Skin\",\"Swatch_2\",\"Swat"));
        QCOMPARE(run(QStringLiteral("JSON.stringify(setColor(l, 1, 4, '#ff0000').map(p => p.colors[4]).slice(0, 3))")).toString(),
                 QStringLiteral("[\"\",\"#ff0000\",\"\"]"));
        QCOMPARE(run(QStringLiteral("l[1].colors[4]")).toString(), QString()); // unchanged
        // The old single list of 16 becomes the first palette.
        QCOMPARE(run(QStringLiteral("JSON.stringify(load('', JSON.stringify(['#111111', '', '#222222'])))")).toString(),
                 QStringLiteral("[{\"name\":\"Swatch_1\",\"colors\":[\"#111111\",\"\",\"#222222\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"]}]"));
        // Damaged settings fall back to one empty palette.
        QCOMPARE(names(QStringLiteral("load('not json', '')")), QStringLiteral("[\"Swatch_1\"]"));
        QCOMPARE(run(QStringLiteral("load(JSON.stringify([{name: 'X', colors: ['#010203']}]), '')[0].colors.length")).toInt(), 18);
    }

    // ---- Panel fitting (panels.js) -------------------------------------------

    void panelsShrinkRatherThanOverlap()
    {
        QFile f(QStringLiteral(WASCAWY_SOURCE_DIR "/panels.js"));
        QVERIFY(f.open(QIODevice::ReadOnly));
        QString code = QString::fromUtf8(f.readAll());
        code.remove(QStringLiteral(".pragma library"));
        QJSEngine js;
        QVERIFY(!js.evaluate(code).isError());
        // Colour (top left), brushes (bottom left), tools (top right), layers
        // (bottom right), sizes as on screen.
        js.evaluate(QStringLiteral(
            "var ps = ["
            " {visible: true, right: false, bottom: false, mx: 12, my: 12, w: 186, h: 400},"
            " {visible: true, right: false, bottom: true, mx: 12, my: 12, w: 120, h: 300},"
            " {visible: true, right: true, bottom: false, mx: 12, my: 12, w: 50, h: 420},"
            " {visible: true, right: true, bottom: true, mx: 12, my: 12, w: 300, h: 340}]"));
        auto k = [&](int i, int w, int h) {
            return js.evaluate(QStringLiteral("squeeze(ps, %1, %2, %3)").arg(i).arg(w).arg(h)).toNumber();
        };
        // Room for everything: full size.
        for (int i = 0; i < 4; ++i)
            QCOMPARE(k(i, 1400, 1000), 1.0);
        // A short window: each column shares its height, with the gap.
        const double left = (600.0 - 12 - 12 - 8) / (400 + 300), right = (600.0 - 12 - 12 - 8) / (420 + 340);
        QCOMPARE(k(0, 1400, 600), left);
        QCOMPARE(k(1, 1400, 600), left);
        QCOMPARE(k(2, 1400, 600), right);
        QVERIFY(qAbs(400 * left + 300 * left + 12 + 12 + 8 - 600) < 1e-9); // just fits
        // Never below half size.
        QCOMPARE(k(0, 1400, 300), 0.5);
        // A hidden panel takes no room.
        js.evaluate(QStringLiteral("ps[1].visible = false"));
        QCOMPARE(k(0, 1400, 600), 1.0);
        // A narrow window: the bottom row shares its width.
        js.evaluate(QStringLiteral("ps[1].visible = true; ps[1].w = 400"));
        QCOMPARE(k(3, 700, 1000), (700.0 - 12 - 12 - 8) / (400 + 300));
    }

    // ---- Renderer ------------------------------------------------------------

    // The renderer's cached, incremental drawing (appends, undo, merges,
    // clears, transforms, panning spread over frames) must match drawing
    // everything from scratch.
    void cachedRenderingMatchesAFullRedraw()
    {
        Offscreen gpu;
        if (!gpu.create(QSize(320, 240)))
            QSKIP("no GPU");
        auto e = wy::new_editor();
        const Affine2 v = Affine2::translate(20, 10) * Affine2::scale(0.8);
        SceneRenderer r;
        r.attach(gpu.rhi.get());
        r.syncEditor(*e, true);
        gpu.frame(r, v, false);
        auto check = [&](const char *what, const Affine2 &view) {
            r.syncEditor(*e, false);
            while (true) {
                gpu.frame(r, view, false);
                if (!r.redrawing())
                    break;
            }
            const int d = Offscreen::maxDiff(gpu.frame(r, view), gpu.fresh(*e, view));
            QVERIFY2(d <= 1, qPrintable(QStringLiteral("%1: differs by %2").arg(QLatin1String(what)).arg(d)));
        };

        e->set_tool(pen(0, 200, 40, 40, 30));
        stroke(*e, v, {20, 40}, {300, 60});
        check("marker", v);
        e->set_tool(pen(1, 30, 30, 160, 12));
        stroke(*e, v, {20, 120}, {300, 100});
        check("pencil", v);
        e->set_tool(pen(2, 20, 120, 40, 25));
        stroke(*e, v, {40, 200}, {280, 160});
        check("chisel", v);
        e->set_tool(pen(0, 0, 0, 0, 20, true));
        stroke(*e, v, {150, 10}, {170, 230});
        check("eraser", v);

        e->add_layer();
        e->set_tool(pen(0, 250, 200, 0, 40));
        stroke(*e, v, {10, 230}, {310, 20});
        e->set_layer_opacity(1, 0.6f);
        check("second layer at 60%", v);
        const std::vector<float> rect{160, 120, 120, 80};
        e->add_shape(toXf(v), 3, rust::Slice<const float>(rect.data(), rect.size()));
        check("shape", v);
        QVERIFY(e->transform_active_layer(toXf(v), toXf(Affine2::translate(30, -20) * Affine2::rotate(0.2)), 1));
        check("layer transform", v);
        e->undo();
        check("undo", v);

        e->set_tool(pen(1, 10, 10, 10, 8));
        const wy::Xf xf = toXf(v);
        e->begin_stroke(xf, 30, 30, 0.7f);
        for (int i = 1; i < 40; ++i)
            e->add_sample(30 + i * 6, 30 + i * 4, 0.7f);
        check("live stroke", v);
        e->end_stroke();
        check("ended stroke", v);

        QVERIFY(e->merge_active_layer_down());
        check("merge down", v);

        // Pastes draw through scratch layers: copy and paste, then move a
        // selection twice (the second paste holds the first).
        const wy::Rgba sel{60, 40, 140, 120};
        QVERIFY(e->copy_selection(toXf(v), sel));
        QVERIFY(e->paste(toXf(v), 150, 90));
        check("paste", v);
        QVERIFY(e->begin_selection_transform(toXf(v), sel));
        e->set_selection_transform(toXf(Affine2::translate(160, 60) * Affine2::rotate(0.4)), 1);
        QVERIFY(e->end_selection_transform());
        check("moved selection", v);
        e->set_active_layer(0);
        QVERIFY(e->begin_selection_transform(toXf(v), wy::Rgba{40, 20, 260, 200}));
        e->set_selection_transform(toXf(Affine2::translate(-20, 15)), 1);
        QVERIFY(e->end_selection_transform());
        check("nested paste", v);
        e->add_layer();
        stroke(*e, v, {60, 60}, {200, 200});
        QVERIFY(e->clear_active_layer());
        check("clear", v);
        QVERIFY(e->delete_active_layer());
        check("delete", v);

        // Zoomed in (most ops culled) and panned with redraws spread over
        // frames.
        r.setFrameBudget(2000);
        const Affine2 zoomed = Affine2::translate(-200, -150) * Affine2::scale(3) * v;
        check("zoomed in", zoomed);
        for (int i = 1; i <= 5; ++i)
            gpu.frame(r, Affine2::translate(7 * i, 3 * i) * zoomed, false);
        check("after panning", Affine2::translate(35, 15) * zoomed);
        r.releaseResources();
    }

    // Putting the pen down while a redraw is spread over frames doesn't
    // finish the redraw first: the stroke is drawn over its layer's shown
    // image, moved to the new view, and the result matches a full redraw.
    void liveStrokeDuringARedrawDoesntWait_data()
    {
        QTest::addColumn<bool>("eraser");
        QTest::newRow("brush") << false;
        QTest::newRow("eraser") << true;
    }
    void liveStrokeDuringARedrawDoesntWait()
    {
        QFETCH(bool, eraser);
        Offscreen gpu;
        const QSize size(320, 240);
        if (!gpu.create(size))
            QSKIP("no GPU");
        auto e = wy::new_editor();
        const Affine2 v = Affine2::translate(20, 10) * Affine2::scale(0.8);
        for (int i = 0; i < 30; ++i) {
            e->set_tool(pen(0, uint8_t(40 + i * 6), 60, uint8_t(200 - i * 5), 14));
            stroke(*e, v, {10.0 + i * 3, 20.0 + i * 6}, {300.0 - i * 4, 40.0 + i * 5});
        }
        e->add_layer(); // the stroke goes on a layer of its own at 70%
        e->set_tool(pen(0, 250, 180, 0, 30));
        stroke(*e, v, {30, 200}, {290, 30});
        e->set_layer_opacity(1, 0.7f);

        SceneRenderer r;
        r.attach(gpu.rhi.get());
        r.syncEditor(*e, true);
        gpu.frame(r, v, false);
        r.setFrameBudget(2000); // a few strokes a frame
        const Affine2 v2 = Affine2::translate(12, -8) * v; // whole pixels
        gpu.frame(r, v2, false);
        QVERIFY(r.redrawing());

        e->set_tool(pen(0, 20, 20, 20, 24, eraser));
        e->begin_stroke(toXf(v2), 60, 60, 0.8f);
        for (int i = 1; i < 30; ++i)
            e->add_sample(60 + i * 7, 60 + i * 4, 0.8f);
        r.syncEditor(*e, false);
        const QByteArray shown = gpu.frame(r, v2);
        QVERIFY(r.redrawing()); // still spread over frames

        // Away from the edges the pan exposed, it's what a full redraw gives.
        const QByteArray want = gpu.fresh(*e, v2);
        QCOMPARE(shown.size(), want.size());
        int worst = 0;
        for (int y = 20; y < size.height() - 20; ++y)
            for (int x = 20 * 4; x < (size.width() - 20) * 4; ++x) {
                const qsizetype i = qsizetype(y) * size.width() * 4 + x;
                worst = std::max(worst, std::abs(int(uchar(shown[i])) - int(uchar(want[i]))));
            }
        QVERIFY2(worst <= 2, qPrintable(QStringLiteral("while redrawing: differs by %1").arg(worst)));

        while (r.redrawing())
            gpu.frame(r, v2, false);
        QVERIFY(Offscreen::maxDiff(gpu.frame(r, v2), gpu.fresh(*e, v2)) <= 1);
        e->end_stroke();
        r.syncEditor(*e, false);
        QVERIFY(Offscreen::maxDiff(gpu.frame(r, v2), gpu.fresh(*e, v2)) <= 1);
        r.releaseResources();
    }

    // A redraw that takes a checkpoint partway through a run of strokes on
    // one layer still draws each stroke over the earlier ones. (The
    // checkpoint ends a render pass; the depth bands that order strokes
    // within a pass must follow the passes the strokes are drawn in, or
    // strokes after the checkpoint go under ones before it: issue #18.)
    void checkpointKeepsStrokeOrder()
    {
        Offscreen gpu;
        if (!gpu.create(QSize(320, 240)))
            QSKIP("no GPU");
        auto e = wy::new_editor();
        const Affine2 v{};
        // A stroke a frame never splits a pass; that's the reference.
        SceneRenderer oneAtATime;
        oneAtATime.attach(gpu.rhi.get());
        oneAtATime.syncEditor(*e, true);
        // Enough strokes that the checkpoint (64 ops from the end) lands
        // past the middle of a 255-stroke pass, all over the same path.
        for (int i = 0; i < 270; ++i) {
            e->set_tool(pen(0, uint8_t(i * 37), uint8_t(255 - i), uint8_t(i * 11), 30));
            stroke(*e, v, {40, 120}, {280, 120});
            oneAtATime.syncEditor(*e, false);
            gpu.frame(oneAtATime, v, false);
        }
        const QByteArray want = gpu.frame(oneAtATime, v);
        oneAtATime.releaseResources();
        const int d = Offscreen::maxDiff(gpu.fresh(*e, v), want);
        QVERIFY2(d <= 1, qPrintable(QStringLiteral("full redraw differs by %1").arg(d)));
    }

    // Playback at each beat looks like the drawing did then: a second
    // editor given the same steps up to that point, drawn from scratch.
    // Scrubbing goes forwards and backwards, across a layer move and a
    // merge (whose upper layer has left the display order).
    void playbackMatchesTheDrawingAtEachStep()
    {
        Offscreen gpu;
        if (!gpu.create(QSize(320, 240)))
            QSKIP("no GPU");
        const Affine2 v = Affine2::translate(20, 10) * Affine2::scale(0.8);
        const wy::Xf xf = toXf(v);
        // Each step adds one beat.
        const std::vector<std::function<void(wy::Editor &)>> steps{
            [&](wy::Editor &e) {
                e.set_tool(pen(0, 200, 40, 40, 30));
                stroke(e, v, {20, 40}, {300, 60});
            },
            [&](wy::Editor &e) {
                e.set_tool(pen(1, 30, 30, 160, 12));
                stroke(e, v, {20, 120}, {300, 100});
            },
            [&](wy::Editor &e) {
                e.add_layer();
                e.set_layer_opacity(1, 0.6f);
                e.set_tool(pen(0, 250, 200, 0, 40));
                stroke(e, v, {10, 230}, {310, 20});
            },
            [&](wy::Editor &e) { QVERIFY(e.transform_active_layer(xf, toXf(Affine2::translate(30, -20) * Affine2::rotate(0.2)), 1)); },
            [&](wy::Editor &e) {
                e.set_tool(pen(2, 20, 120, 40, 25));
                stroke(e, v, {40, 200}, {280, 160});
            },
            [&](wy::Editor &e) { QVERIFY(e.merge_active_layer_down()); },
            [&](wy::Editor &e) {
                QVERIFY(e.copy_selection(xf, wy::Rgba{60, 40, 140, 120}));
                QVERIFY(e.paste(xf, 150, 90));
            },
            [&](wy::Editor &e) {
                e.set_tool(pen(0, 0, 0, 0, 20, true));
                stroke(e, v, {150, 10}, {170, 230});
            },
        };
        auto e = wy::new_editor();
        for (const auto &step : steps)
            step(*e);
        const rust::Box<wy::Playback> p = e->playback();
        QCOMPARE(p->beat_count(), steps.size());

        SceneRenderer r;
        r.attach(gpu.rhi.get());
        r.syncEditor(*e, true);
        gpu.frame(r, v, false);
        for (size_t beat : {size_t(8), size_t(0), size_t(1), size_t(2), size_t(3), size_t(4), size_t(5), size_t(6),
                            size_t(7), size_t(8), size_t(6), size_t(5), size_t(3), size_t(2), size_t(0), size_t(8)}) {
            r.setLayers(p->layers_at(beat), p->order());
            r.setOpLimit(p->ops_at(beat));
            auto then = wy::new_editor();
            for (size_t i = 0; i < beat; ++i)
                steps[i](*then);
            const int d = Offscreen::maxDiff(gpu.frame(r, v), gpu.fresh(*then, v));
            QVERIFY2(d <= 1, qPrintable(QStringLiteral("beat %1: differs by %2").arg(beat).arg(d)));
        }
        r.releaseResources();
    }

    // Playback freezes the document: presses do nothing (not even move
    // the view), and an edit (here an undo) ends it.
    void playbackEndsOnEdits()
    {
        drag(QPoint(100, 100), QPoint(250, 160));
        drag(QPoint(100, 200), QPoint(250, 220));
        QVERIFY(m_canvas->startPlayback());
        QVERIFY(m_canvas->playback());
        QCOMPARE(m_canvas->playbackBeats(), 2);
        QCOMPARE(m_canvas->playbackBeat(), 0);
        m_canvas->setPlaybackBeat(5);
        QCOMPARE(m_canvas->playbackBeat(), 2);
        const size_t ops = ed().ops_from(0).size();
        const Affine2 before = view();
        drag(QPoint(100, 150), QPoint(200, 150));
        QCOMPARE(ed().ops_from(0).size(), ops);
        QVERIFY(near(view(), before));
        m_canvas->undo();
        QVERIFY(!m_canvas->playback());
        QCOMPARE(m_canvas->playbackBeats(), 0);
    }

    // Playback's whole-drawing camera shows the finished drawing, upright
    // and inside the window, whatever view it was drawn in. The drawing's
    // own view stays as it was. With nothing drawn there's nothing to play.
    void playbackShowsTheWholeDrawingUpright()
    {
        m_canvas->setPlaybackFollow(false);
        QVERIFY(!m_canvas->startPlayback());
        QVERIFY(!m_canvas->playback());
        drag(QPoint(100, 100), QPoint(250, 160));
        m_canvas->setView(m_canvas->aboutCentre(Affine2::rotate(0.7) * Affine2::scale(3)) * m_canvas->view());
        drag(QPoint(150, 120), QPoint(180, 200));
        const Affine2 before = view();
        QVERIFY(m_canvas->startPlayback());
        const Affine2 cam = m_canvas->playbackView();
        QVERIFY(std::abs(cam.b) < 1e-9 && std::abs(cam.c) < 1e-9);
        QVERIFY(cam.a > 0);
        QCOMPARE(cam.a, cam.d);
        const QPointF size = m_canvas->toOutput({m_canvas->width(), 0});
        const wy::Rgba b = ed().content_bounds(toXf(cam));
        const double slack = 0.5;
        QVERIFY(b.r >= -slack && b.g >= -slack && b.b <= size.x() + slack && b.a <= size.y() + slack);
        // Centred, filling the window but for its margin one way.
        QVERIFY(std::abs((b.r + b.b) / 2 - size.x() / 2) < 1 && std::abs((b.g + b.a) / 2 - size.y() / 2) < 1);
        const double fill = std::max((b.b - b.r) / size.x(), (b.a - b.g) / size.y());
        QVERIFY2(std::abs(fill - 0.88) < 0.01, qPrintable(QString::number(fill)));
        // The renderer draws it in the camera's view; a resize refits it.
        m_canvas->setWidth(m_canvas->width() / 2);
        const Affine2 smaller = m_canvas->playbackView();
        QVERIFY(smaller.a < cam.a);
        m_canvas->setWidth(m_canvas->width() * 2);
        QVERIFY(near(view(), before));
        m_canvas->stopPlayback();
        QVERIFY(near(view(), before));
        m_canvas->setPlaybackFollow(true);
    }

    // Following the artist, the camera sees a stroke as it was drawn
    // (turned and zoomed in) and ends on the drawing's saved view (a new
    // drawing's: the plain view), as the whole-drawing camera does.
    void playbackFollowsTheArtist()
    {
        QVERIFY(m_canvas->playbackFollow()); // the default
        drag(QPoint(60, 60), QPoint(340, 240));
        m_canvas->setView(m_canvas->aboutCentre(Affine2::rotate(0.7) * Affine2::scale(4)) * m_canvas->view());
        for (int i = 0; i < 6; ++i)
            drag(QPoint(150, 100 + 15 * i), QPoint(250, 110 + 15 * i));
        QVERIFY(m_canvas->startPlayback());
        m_canvas->setPlaybackBeat(6);
        const Affine2 detail = m_canvas->playbackView();
        QVERIFY2(std::abs(std::atan2(detail.b, detail.a) - 0.7) < 1e-3, qPrintable(QString::number(std::atan2(detail.b, detail.a))));
        // No closer than it was drawn (the view now).
        QVERIFY(detail.uniformScale() <= view().uniformScale() + 1e-6);
        m_canvas->setPlaybackTime(m_canvas->playbackDuration());
        const Affine2 end = m_canvas->playbackView();
        QVERIFY(near(Affine2{end.a, end.b, end.c, end.d, 0, 0}, Affine2{}));
        QVERIFY2(detail.uniformScale() > 1.5 * end.a, qPrintable(QStringLiteral("%1 vs %2").arg(detail.uniformScale()).arg(end.a)));
        m_canvas->setPlaybackFollow(false);
        QVERIFY(near(m_canvas->playbackView(), end));
        m_canvas->setPlaybackFollow(true);
        m_canvas->stopPlayback();
    }

    // Playing follows the clock: a stall skips ahead instead of stretching
    // the playback. It stops at the end, and playing from the end starts
    // again.
    void playbackFollowsTheClock()
    {
        for (int i = 0; i < 4; ++i)
            drag(QPoint(100, 60 + 40 * i), QPoint(250, 70 + 40 * i));
        m_canvas->setPlaybackDuration(1); // clamped
        QCOMPARE(m_canvas->playbackDuration(), DocCanvas::kMinPlaybackDuration);
        QVERIFY(m_canvas->startPlayback());
        m_canvas->setPlaying(true);
        QVERIFY(m_canvas->playing());
        QThread::msleep(1200); // a stall: no ticks
        QTRY_VERIFY(m_canvas->playbackTime() > 1.1);
        QVERIFY(m_canvas->playbackBeat() > 0);
        m_canvas->setPlaybackTime(m_canvas->playbackDuration() - 0.1);
        QTRY_VERIFY(!m_canvas->playing());
        QCOMPARE(m_canvas->playbackTime(), m_canvas->playbackDuration());
        QCOMPARE(m_canvas->playbackBeat(), 4);
        m_canvas->setPlaying(true);
        QVERIFY(m_canvas->playbackTime() < 0.1);
        QCOMPARE(m_canvas->playbackBeat(), 0);
        // A new length keeps the beat shown.
        m_canvas->setPlaying(false);
        m_canvas->setPlaybackBeat(3);
        m_canvas->setPlaybackDuration(60);
        QCOMPARE(m_canvas->playbackBeat(), 3);
        m_canvas->stopPlayback();
        QVERIFY(!m_canvas->playing());
        m_canvas->setPlaybackDuration(30);
    }

    // Spread-out redraws take less per frame when frames run slow, and
    // more again (up to the limit) when they keep up.
    void frameBudgetFollowsFrameTimes()
    {
        const size_t max = 3'000'000;
        size_t b = max;
        b = SceneRenderer::adaptFrameBudget(b, 100'000'000, max); // 100 ms
        QVERIFY(b < max / 2);
        for (int i = 0; i < 20; ++i)
            b = SceneRenderer::adaptFrameBudget(b, 500'000'000, max);
        QCOMPARE(b, size_t(20'000)); // never below a few strokes
        QCOMPARE(SceneRenderer::adaptFrameBudget(b, 20'000'000, max), b); // 20 ms: about right
        for (int i = 0; i < 100; ++i)
            b = SceneRenderer::adaptFrameBudget(b, 8'000'000, max);
        QCOMPARE(b, max);
    }

    // Moving a selection again and again: the first move adds a hidden
    // sketch layer, and later moves paste it again (each selection holds
    // only the last paste). Sketch layers get no textures (pastes draw
    // them into their layer).
    void sketchLayersGetNoTextures()
    {
        Offscreen gpu;
        if (!gpu.create(QSize(320, 240)))
            QSKIP("no GPU");
        auto e = wy::new_editor();
        const Affine2 v{};
        e->set_tool(pen(0, 200, 40, 40, 30));
        stroke(*e, v, {40, 60}, {280, 160});
        SceneRenderer r;
        r.attach(gpu.rhi.get());
        for (int i = 0; i < 6; ++i) {
            QVERIFY(e->begin_selection_transform(toXf(v), wy::Rgba{20, 20, 280, 200}));
            e->set_selection_transform(toXf(Affine2::translate(i % 2 ? -5 : 5, 3)), 1);
            QVERIFY(e->end_selection_transform());
            r.syncEditor(*e, i == 0);
            gpu.frame(r, v, false);
        }
        QCOMPARE(e->layer_infos().size(), size_t(2)); // the layer and one sketch layer
        QCOMPARE(r.layerTextureCount(), size_t(1));
        const int d = Offscreen::maxDiff(gpu.frame(r, v), gpu.fresh(*e, v));
        QVERIFY2(d <= 1, qPrintable(QStringLiteral("differs by %1").arg(d)));
        // Undo back past the checkpoint still matches.
        for (int i = 0; i < 3; ++i)
            QVERIFY(e->undo());
        r.syncEditor(*e, false);
        QVERIFY(Offscreen::maxDiff(gpu.frame(r, v), gpu.fresh(*e, v)) <= 1);
        r.releaseResources();
    }

    // The preview shown while a layer tool is dragged matches the result.
    void layerPreviewMatchesTheTransform()
    {
        Offscreen gpu;
        if (!gpu.create(QSize(320, 240)))
            QSKIP("no GPU");
        auto e = wy::new_editor();
        const Affine2 v{};
        e->set_tool(pen(0, 200, 40, 40, 30));
        stroke(*e, v, {40, 60}, {200, 90});
        e->add_layer();
        e->set_tool(pen(0, 30, 30, 200, 30));
        stroke(*e, v, {60, 160}, {220, 120});

        SceneRenderer r;
        r.attach(gpu.rhi.get());
        r.syncEditor(*e, true);
        gpu.frame(r, v, false);
        const Affine2 move = Affine2::translate(40, -30); // whole pixels: no resampling
        r.setLayerPreview(1, move);
        const QByteArray preview = gpu.frame(r, v);
        r.setLayerPreview(-1, {});
        QVERIFY(e->transform_active_layer(toXf(v), toXf(move), 1));
        r.syncEditor(*e, false);
        const QByteArray done = gpu.frame(r, v);
        QVERIFY(Offscreen::inkPixels(done) > 1000);
        const int d = Offscreen::maxDiff(preview, done);
        QVERIFY2(d <= 1, qPrintable(QStringLiteral("preview differs by %1").arg(d)));
        r.releaseResources();
    }
};

QTEST_MAIN(TestCanvas)
#include "tst_canvas.moc"
