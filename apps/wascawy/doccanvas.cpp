// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: construction, status, undo and redo, the tool (pen settings and
// cursor) and the view (zoom, pan, rotate, fit). The rest of the class is
// in doccanvas_*.cpp, by area, and the render-thread side in
// doccanvasrenderer.cpp.

#include "doccanvas.h"
#include "doccanvas_p.h"
#include "viewglide.h"

#include <QColor>
#include <QQuickWindow>
#include <QTimer>
#include <QVariantAnimation>
#include <QCursor>
#include <QFile>
#include <QPainter>
#include <QPixmap>
#include <QFileInfo>

#include <algorithm>
#include <cmath>

DocCanvas::DocCanvas()
    : m_editor(wy::new_editor())
{
    setAcceptedMouseButtons(Qt::LeftButton | Qt::MiddleButton);
    setAcceptTouchEvents(true);
    setFlag(ItemAcceptsInputMethod, false);
    setFocus(true);
    m_thumbTimer = new QTimer(this);
    m_thumbTimer->setSingleShot(true);
    m_thumbTimer->setInterval(300);
    connect(m_thumbTimer, &QTimer::timeout, this, &DocCanvas::updateThumbnails);
    m_thumbTimer->start();
    m_tool = {{QStringLiteral("kind"), 0},
              {QStringLiteral("color"), QColor(Qt::black)},
              {QStringLiteral("size"), 20.0},
              {QStringLiteral("sizeMin"), 1.0},
              {QStringLiteral("opacity"), 1.0},
              {QStringLiteral("opacityMin"), 0.0},
              {QStringLiteral("noise"), 0.0},
              {QStringLiteral("eraser"), false}};
    connect(this, &DocCanvas::modeChanged, this, &DocCanvas::updateCursor);
    connect(this, &DocCanvas::viewChanged, this, [this] {
        if (m_scaleBrush)
            applyTool();
    });
    applyTool();
}

DocCanvas::~DocCanvas()
{
    if (m_filteredWindow)
        m_filteredWindow->removeEventFilter(this);
}

void DocCanvas::setStatus(const QString &s)
{
    if (s == m_status)
        return;
    m_status = s;
    emit statusChanged();
}

// An editable shape can be undone: Mischief commits it, then undoes it.
bool DocCanvas::canUndo() const { return m_shapePending || m_editor->can_undo(); }
bool DocCanvas::canRedo() const { return m_editor->can_redo(); }

void DocCanvas::edited()
{
    m_modified = true;
    emit documentChanged();
    update();
    m_thumbTimer->start();
}

void DocCanvas::undo()
{
    finishSelection();
    if (m_editor->undo())
        edited();
}

void DocCanvas::redo()
{
    finishSelection();
    if (m_editor->redo())
        edited();
}

// A status message that clears itself after a few seconds.
void DocCanvas::flashStatus(const QString &s)
{
    setStatus(s);
    QTimer::singleShot(3000, this, [this, s] {
        if (m_status == s)
            setStatus(QString());
    });
}

void DocCanvas::setTool(const QVariantMap &tool)
{
    for (auto it = tool.begin(); it != tool.end(); ++it)
        m_tool.insert(it.key(), it.value());
    applyTool();
    emit toolChanged();
}

void DocCanvas::applyTool()
{
    // An editable shape keeps the pen it was drawn with (Mischief's does).
    finishPendingShape();
    const QColor c = m_tool.value(QStringLiteral("color")).value<QColor>();
    wy::ToolSettings t{};
    t.kind = uint32_t(std::clamp(m_tool.value(QStringLiteral("kind")).toInt(), 0, 2));
    t.r = uint8_t(c.red());
    t.g = uint8_t(c.green());
    t.b = uint8_t(c.blue());
    const auto [size, sensitivity] =
        scaledPen(std::clamp(m_tool.value(QStringLiteral("size")).toDouble(), 0.5, 1000.0),
                  std::clamp(m_tool.value(QStringLiteral("sizeMin")).toDouble(), 0.0, 1.0));
    t.size = float(size);
    t.size_min = float(sensitivity);
    t.opacity = float(std::clamp(m_tool.value(QStringLiteral("opacity")).toDouble(), 0.0, 1.0));
    t.opacity_min = float(std::clamp(m_tool.value(QStringLiteral("opacityMin")).toDouble(), 0.0, 1.0));
    t.noise = float(std::clamp(m_tool.value(QStringLiteral("noise")).toDouble(), 0.0, 1.0));
    t.eraser = m_tool.value(QStringLiteral("eraser")).toBool();
    m_editor->set_tool(t);
    // A new editor (New, Open) starts with the default smoothing.
    static constexpr uint32_t passes[] = {4, 8, 16, 24};
    m_editor->set_smoothing(passes[m_smoothing]);
    updateCursor();
}

// Mischief's BrushPresets::getBrush with zoom scaling on: both sizes
// (the largest, and the smallest under light pressure) are multiplied by
// the zoom, the largest kept within 2–128 and the smallest at most 128.
std::pair<double, double> DocCanvas::scaledPen(double size, double sensitivity) const
{
    if (!m_scaleBrush)
        return {size, sensitivity};
    const double z = m_brushZoomFrom > 0 ? zoom() / m_brushZoomFrom : 1.0;
    const double largest = std::clamp(size * z, 2.0, 128.0);
    const double smallest = std::min(size * (1 - sensitivity) * z, 128.0);
    return {largest, std::clamp((largest - smallest) / largest, 0.0, 1.0)};
}

void DocCanvas::setPressureCurve(const QVariantList &points)
{
    if (points == m_pressureCurve)
        return;
    std::vector<float> flat;
    flat.reserve(points.size());
    for (const QVariant &v : points)
        flat.push_back(v.toFloat());
    m_pressureCurve = points;
    m_pressureTable.clear();
    if (!flat.empty()) {
        const rust::Vec<float> table = wy::pressure_curve_table(rust::Slice<const float>(flat.data(), flat.size()));
        m_pressureTable.assign(table.begin(), table.end());
    }
    emit preferencesChanged();
}

void DocCanvas::setCursorStyle(int style)
{
    style = std::clamp(style, 0, 3);
    if (style == m_cursorStyle)
        return;
    m_cursorStyle = style;
    updateCursor();
    emit preferencesChanged();
}

void DocCanvas::setSmoothing(int level)
{
    level = std::clamp(level, 0, 3);
    if (level == m_smoothing)
        return;
    m_smoothing = level;
    applyTool();
    emit preferencesChanged();
}

void DocCanvas::setScaleBrushWithZoom(bool on)
{
    if (on == m_scaleBrush)
        return;
    m_scaleBrush = on;
    m_brushZoomFrom = zoom();
    applyTool();
    emit preferencesChanged();
}

// The cursor over the canvas: the preference while drawing (brush, eraser
// and shapes, as Mischief's _appSetToolCursor), otherwise the arrow.
void DocCanvas::updateCursor()
{
    const bool drawing = m_mode == 0 || m_mode == 8;
    const int style = drawing ? m_cursorStyle : 3;
    if (style != 0)
        m_cursorSize = -1;
    switch (style) {
    case 1:
        setCursor(Qt::CrossCursor);
        return;
    case 2:
        setCursor(Qt::BlankCursor);
        return;
    case 3:
        unsetCursor();
        return;
    }
    // A circle the pen's size: white under black, so it shows on any colour.
    const double size = scaledPen(std::clamp(m_tool.value(QStringLiteral("size")).toDouble(), 0.5, 1000.0), 0).first;
    const double d = std::clamp(size, 3.0, 400.0);
    if (d == m_cursorSize)
        return;
    m_cursorSize = d;
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : qApp->devicePixelRatio();
    const int side = int(std::ceil(d + 4 * dpr)) | 1;
    QImage img(side, side, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    {
        QPainter p(&img);
        p.setRenderHint(QPainter::Antialiasing);
        p.setBrush(Qt::NoBrush);
        const QPointF centre(side / 2.0, side / 2.0);
        p.setPen(QPen(QColor(255, 255, 255, 200), 3 * dpr));
        p.drawEllipse(centre, d / 2, d / 2);
        p.setPen(QPen(QColor(0, 0, 0, 230), dpr));
        p.drawEllipse(centre, d / 2, d / 2);
    }
    QPixmap pixmap = QPixmap::fromImage(img);
    pixmap.setDevicePixelRatio(dpr);
    setCursor(QCursor(pixmap));
}

void DocCanvas::setMode(int mode)
{
    if (mode == m_mode)
        return;
    finishPolyline(true);
    finishSelection();
    m_mode = mode;
    emit modeChanged();
}

QPointF DocCanvas::toOutput(QPointF p) const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    return {p.x() * dpr, (height() - p.y()) * dpr};
}

QPointF DocCanvas::outputCentre() const
{
    return toOutput({width() / 2, height() / 2});
}

void DocCanvas::setView(const Affine2 &v)
{
    m_user = v * m_docView.inverse();
    limitZoom(outputCentre());
    emit viewChanged();
    update();
}

void DocCanvas::glideTo(const Affine2 &v)
{
    stopGlide();
    const std::optional<ViewGlide> glide = ViewGlide::between(view(), v);
    if (!glide) {
        setView(v);
        return;
    }
    // Quick for a short way, slower for a long one, never dawdling.
    const QPointF size = toOutput({width(), 0});
    const double length = glide->length(outputCentre(), std::hypot(size.x(), size.y()));
    if (!(length > 1e-6)) {
        setView(v);
        return;
    }
    if (!m_glide) {
        m_glide = new QVariantAnimation(this);
        m_glide->setStartValue(0.0);
        m_glide->setEndValue(1.0);
        m_glide->setEasingCurve(QEasingCurve::InOutCubic);
    }
    m_glide->disconnect(this);
    connect(m_glide, &QVariantAnimation::valueChanged, this, [this, glide = *glide, v](const QVariant &value) {
        if (!(m_user == m_glideUser)) { // something else moved the view
            m_glide->stop();
            return;
        }
        const double t = value.toDouble();
        setView(t >= 1 ? v : glide.at(t)); // ending on the pin exactly
        m_glideUser = m_user;
    });
    m_glide->setDuration(int(std::lround(250 + 250 * std::min(length, 2.0))));
    m_glideUser = m_user;
    m_glide->start();
}

void DocCanvas::stopGlide()
{
    if (m_glide)
        m_glide->stop();
}

// Mischief's Reset Canvas View: the plain view (no zoom, rotation or
// pan; _gfxResetCanvasXform), not the view the drawing was saved with.
QString DocCanvas::fileLabel(const QUrl &url) const
{
    return QFileInfo(localPath(url)).fileName();
}

void DocCanvas::resetView()
{
    m_user = m_docView.inverse();
    emit viewChanged();
    update();
}

Affine2 DocCanvas::aboutCentre(const Affine2 &xf) const
{
    const QPointF c = outputCentre();
    return Affine2::translate(c.x(), c.y()) * xf * Affine2::translate(-c.x(), -c.y());
}

// Like Mischief, these first finish a selection being moved (its box is in
// window pixels).
void DocCanvas::flipCanvas(bool horizontally)
{
    if (m_moving)
        finishSelection();
    setView(aboutCentre(horizontally ? Affine2{-1, 0, 0, 1, 0, 0} : Affine2{1, 0, 0, -1, 0, 0}) * view());
}

void DocCanvas::zoomStep(bool in)
{
    if (m_moving)
        finishSelection();
    setView(aboutCentre(Affine2::scale(in ? 1.5 : 2.0 / 3.0)) * view());
}

// Mischief's _appProcessShowScreenRectange: scales `r` (output pixels) to
// fit the window, without a margin, and centres it, keeping the view's
// rotation and flips. False if the view's scale ends up out of range
// (Mischief warns but keeps the view).
bool DocCanvas::fitOutputRect(const QRectF &r)
{
    if (m_moving)
        finishSelection();
    const QPointF size = toOutput({width(), 0});
    if (r.width() <= 0 && r.height() <= 0)
        return true;
    if (size.x() <= 0 || size.y() <= 0)
        return true;
    const double k = r.width() / size.x() <= r.height() / size.y() ? size.y() / r.height() : size.x() / r.width();
    const double total = view().uniformScale() * k;
    const QPointF c = outputCentre();
    setView(Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-r.center().x(), -r.center().y())
            * view());
    return total > 1e-9 && total < 50000;
}

void DocCanvas::viewAllStrokes()
{
    const wy::Rgba b = m_editor->content_bounds(toXf(view()));
    if (!fitOutputRect(QRectF(QPointF(b.r, b.g), QPointF(b.b, b.a))))
        flashStatus(tr("Maximum zoom reached. Pan around to find strokes or choose a pin."));
}

void DocCanvas::viewAllPins()
{
    // A pin's place is the canvas point it centres in the window.
    // (QRectF::united skips empty rectangles, so the bounds are kept here.)
    double x0 = HUGE_VAL, y0 = HUGE_VAL, x1 = -HUGE_VAL, y1 = -HUGE_VAL;
    for (const wy::PinInfo &pin : m_editor->pins()) {
        const Affine2 toWindow = view() * Affine2::from(pin.matrix).inverse();
        x0 = std::min(x0, toWindow.tx), x1 = std::max(x1, toWindow.tx);
        y0 = std::min(y0, toWindow.ty), y1 = std::max(y1, toWindow.ty);
    }
    if (x0 <= x1 && !fitOutputRect(QRectF(QPointF(x0, y0), QPointF(x1, y1))))
        flashStatus(tr("Maximum zoom reached. Pan around to find pins or choose a pin."));
}

void DocCanvas::zoomAt(QPointF itemPos, double factor)
{
    const QPointF c = toOutput(itemPos);
    m_user = Affine2::translate(c.x(), c.y()) * Affine2::scale(factor) * Affine2::translate(-c.x(), -c.y()) * m_user;
    limitZoom(c);
    emit viewChanged();
    update();
}

// Mischief's zoom range (it warns outside it when fitting a view). Strokes
// are stored through f32 pen transforms, so far beyond it they'd jitter.
static constexpr double kMinZoom = 1e-9, kMaxZoom = 50000;

void DocCanvas::limitZoom(QPointF about)
{
    const double s = view().uniformScale();
    if (!(s > 0) || !std::isfinite(s)) { // a broken saved view
        m_docView = {};
        m_user = {};
        return;
    }
    const double k = std::clamp(s, kMinZoom, kMaxZoom) / s;
    if (k != 1)
        m_user = Affine2::translate(about.x(), about.y()) * Affine2::scale(k) * Affine2::translate(-about.x(), -about.y()) * m_user;
}

void DocCanvas::panBy(QPointF d)
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    m_user = Affine2::translate(d.x() * dpr, -d.y() * dpr) * m_user;
    update();
}

void DocCanvas::itemChange(ItemChange change, const ItemChangeData &value)
{
    // Qt Quick gives tablet events to pointer handlers, not items, so take
    // them at the window (see apps/pen-spike/README.md).
    if (change == ItemSceneChange) {
        if (m_filteredWindow)
            m_filteredWindow->removeEventFilter(this);
        m_filteredWindow = value.window;
        if (value.window)
            value.window->installEventFilter(this);
    }
    QQuickRhiItem::itemChange(change, value);
}
