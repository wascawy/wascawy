#include "doccanvas.h"
#include "macpen.h"

#include <QNativeGestureEvent>
#include <QQuickWindow>
#include <QTabletEvent>

#include <algorithm>
#include <cmath>

namespace {

kw::Xf toXf(const Affine2 &a)
{
    return {float(a.a), float(a.b), float(a.c), float(a.d), float(a.tx), float(a.ty)};
}

} // namespace

class DocCanvasRenderer : public QQuickRhiItemRenderer
{
public:
    void initialize(QRhiCommandBuffer *) override {}

    void synchronize(QQuickRhiItem *item) override
    {
        // The GUI thread is blocked here, so reading the editor is safe.
        auto *canvas = static_cast<DocCanvas *>(item);
        const kw::Editor &editor = *canvas->m_editor;
        const bool newDocument = canvas->m_editorGeneration != m_generation;
        if (newDocument || editor.revision() != m_revision) {
            m_scene.setScene(editor.snapshot());
            m_revision = editor.revision();
            m_generation = canvas->m_editorGeneration;
        }
        if (newDocument || editor.live_revision() != m_liveRevision) {
            m_scene.setLive(editor.live_snapshot());
            m_liveRevision = editor.live_revision();
        }
        m_view = canvas->view();
    }

    void render(QRhiCommandBuffer *cb) override { m_scene.render(rhi(), cb, renderTarget(), m_view); }

private:
    SceneRenderer m_scene;
    Affine2 m_view;
    quint64 m_generation = ~0ull;
    uint64_t m_revision = ~0ull;
    uint64_t m_liveRevision = ~0ull;
};

DocCanvas::DocCanvas()
    : m_editor(kw::new_editor())
{
    setAcceptedMouseButtons(Qt::LeftButton | Qt::MiddleButton);
    setFlag(ItemAcceptsInputMethod, false);
    setFocus(true);
    setStatus(QStringLiteral("New drawing"));
}

DocCanvas::~DocCanvas()
{
    if (m_filteredWindow)
        m_filteredWindow->removeEventFilter(this);
}

QQuickRhiItemRenderer *DocCanvas::createRenderer()
{
    return new DocCanvasRenderer;
}

void DocCanvas::setStatus(const QString &s)
{
    if (s == m_status)
        return;
    m_status = s;
    emit statusChanged();
}

bool DocCanvas::canUndo() const
{
    return m_editor->can_undo();
}

// ---- Documents --------------------------------------------------------------

void DocCanvas::setEditor(rust::Box<kw::Editor> editor, const QString &name)
{
    m_editor = std::move(editor);
    ++m_editorGeneration;
    m_docView = Affine2::from(m_editor->saved_view());
    m_user = {};
    m_drawing = false;
    m_modified = false;
    QStringList notes;
    for (const auto &w : m_editor->editor_warnings())
        notes << QString::fromStdString(std::string(w));
    setStatus(notes.isEmpty() ? name : name + QStringLiteral(" (") + notes.join(QStringLiteral("; ")) + QStringLiteral(")"));
    emit documentChanged();
    emit toolChanged();
    update();
}

void DocCanvas::newDocument()
{
    m_savePath = QUrl();
    emit savePathChanged();
    setEditor(kw::new_editor(), QStringLiteral("New drawing"));
}

void DocCanvas::open(const QUrl &url)
{
    const QString path = url.isLocalFile() ? url.toLocalFile() : url.toString();
    try {
        setEditor(kw::open_editor(path.toStdString()), url.fileName());
        // Opened files are only overwritten after an explicit Save As.
        m_savePath = QUrl();
        emit savePathChanged();
    } catch (const rust::Error &e) {
        setStatus(QStringLiteral("Couldn't open: ") + QString::fromUtf8(e.what()));
    }
}

bool DocCanvas::saveAs(const QUrl &url)
{
    QString path = url.isLocalFile() ? url.toLocalFile() : url.toString();
    if (!path.endsWith(QLatin1String(".art"), Qt::CaseInsensitive))
        path += QLatin1String(".art");
    try {
        m_editor->save(path.toStdString(), toXf(view()));
    } catch (const rust::Error &e) {
        setStatus(QStringLiteral("Couldn't save: ") + QString::fromUtf8(e.what()));
        return false;
    }
    m_savePath = QUrl::fromLocalFile(path);
    m_modified = false;
    emit savePathChanged();
    emit documentChanged();
    setStatus(QStringLiteral("Saved ") + m_savePath.fileName());
    return true;
}

void DocCanvas::undo()
{
    if (m_editor->undo()) {
        m_modified = true;
        emit documentChanged();
        update();
    }
}

void DocCanvas::resetView()
{
    m_user = {};
    update();
}

// ---- Tool -------------------------------------------------------------------

kw::ToolSettings DocCanvas::tool() const
{
    return m_editor->tool();
}

void DocCanvas::setTool(const kw::ToolSettings &t)
{
    m_editor->set_tool(t);
    emit toolChanged();
}

int DocCanvas::brush() const { return int(tool().kind); }
void DocCanvas::setBrush(int kind)
{
    kw::ToolSettings t = tool();
    if (int(t.kind) == kind)
        return;
    t.kind = uint32_t(std::clamp(kind, 0, 2));
    t.noise = t.kind == 1 ? 0.2f : 0.0f; // Mischief's pencil default
    setTool(t);
}
bool DocCanvas::eraser() const { return tool().eraser; }
void DocCanvas::setEraser(bool on)
{
    kw::ToolSettings t = tool();
    t.eraser = on;
    setTool(t);
}
qreal DocCanvas::brushSize() const { return tool().size; }
void DocCanvas::setBrushSize(qreal size)
{
    kw::ToolSettings t = tool();
    t.size = float(std::clamp(size, 1.0, 256.0));
    setTool(t);
}
qreal DocCanvas::brushOpacity() const { return tool().opacity; }
void DocCanvas::setBrushOpacity(qreal opacity)
{
    kw::ToolSettings t = tool();
    t.opacity = float(std::clamp(opacity, 0.0, 1.0));
    setTool(t);
}
QColor DocCanvas::color() const
{
    const kw::ToolSettings t = tool();
    return QColor(t.r, t.g, t.b);
}
void DocCanvas::setColor(const QColor &c)
{
    kw::ToolSettings t = tool();
    t.r = uint8_t(c.red());
    t.g = uint8_t(c.green());
    t.b = uint8_t(c.blue());
    setTool(t);
}

// ---- View -------------------------------------------------------------------

QPointF DocCanvas::toOutput(QPointF p) const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    return {p.x() * dpr, (height() - p.y()) * dpr};
}

void DocCanvas::zoomAt(QPointF itemPos, double factor)
{
    const QPointF c = toOutput(itemPos);
    m_user = Affine2::translate(c.x(), c.y()) * Affine2::scale(factor) * Affine2::translate(-c.x(), -c.y()) * m_user;
    update();
}

void DocCanvas::panBy(QPointF d)
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    m_user = Affine2::translate(d.x() * dpr, -d.y() * dpr) * m_user;
    update();
}

// ---- Input ------------------------------------------------------------------

void DocCanvas::penSample(Phase phase, QPointF itemPos, qreal pressure)
{
    const QPointF o = toOutput(itemPos);
    const float p = float(std::clamp(pressure, 0.0, 1.0));
    switch (phase) {
    case Phase::Press:
        m_drawing = true;
        m_editor->begin_stroke(toXf(view()), float(o.x()), float(o.y()), p);
        break;
    case Phase::Move:
        if (m_drawing)
            m_editor->add_sample(float(o.x()), float(o.y()), p);
        break;
    case Phase::Release:
        if (m_drawing) {
            m_editor->add_sample(float(o.x()), float(o.y()), p);
            m_editor->end_stroke();
            m_drawing = false;
            m_modified = true;
            emit documentChanged();
        }
        break;
    }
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

bool DocCanvas::eventFilter(QObject *watched, QEvent *e)
{
    switch (e->type()) {
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease:
        if (handleWindowTablet(static_cast<QTabletEvent *>(e)))
            return true;
        break;
    default:
        break;
    }
    return QQuickRhiItem::eventFilter(watched, e);
}

bool DocCanvas::handleWindowTablet(QTabletEvent *e)
{
    const QPointF local = mapFromScene(e->position());
    if (e->type() == QEvent::TabletPress) {
        if (!contains(local) || m_spaceHeld)
            return false; // toolbar etc., or panning
        m_tabletStroke = true;
        penSample(Phase::Press, local, e->pressure());
    } else if (!m_tabletStroke) {
        return false;
    } else if (e->type() == QEvent::TabletRelease) {
        m_tabletStroke = false;
        penSample(Phase::Release, local, e->pressure());
    } else {
        penSample(Phase::Move, local, e->pressure());
    }
    e->accept();
    return true;
}

bool DocCanvas::event(QEvent *e)
{
    if (e->type() == QEvent::NativeGesture) {
        auto *g = static_cast<QNativeGestureEvent *>(e);
        if (g->gestureType() == Qt::ZoomNativeGesture) {
            zoomAt(g->position(), 1.0 + g->value());
            return true;
        }
    }
    return QQuickRhiItem::event(e);
}

void DocCanvas::wheelEvent(QWheelEvent *e)
{
    if (e->modifiers() & (Qt::ControlModifier | Qt::MetaModifier)) {
        zoomAt(e->position(), std::pow(1.0015, e->angleDelta().y()));
    } else {
        // Trackpads give pixel deltas; mouse wheels only angle deltas.
        panBy(e->pixelDelta().isNull() ? QPointF(e->angleDelta()) / 2.0 : QPointF(e->pixelDelta()));
    }
    e->accept();
}

void DocCanvas::mousePressEvent(QMouseEvent *e)
{
    forceActiveFocus();
    if (e->button() == Qt::MiddleButton || m_spaceHeld) {
        m_panning = true;
        m_lastPan = e->position();
    } else {
        // Pen input that arrives as mouse events: real pressure from macOS.
        MacPenSample native;
        const qreal p = macPenLookup(e->timestamp(), &native) ? native.pressure : 1.0;
        penSample(Phase::Press, e->position(), p);
    }
    e->accept();
}

void DocCanvas::mouseMoveEvent(QMouseEvent *e)
{
    if (m_panning) {
        panBy(e->position() - m_lastPan);
        m_lastPan = e->position();
        return;
    }
    MacPenSample native;
    const qreal p = macPenLookup(e->timestamp(), &native) ? native.pressure : 1.0;
    penSample(Phase::Move, e->position(), p);
}

void DocCanvas::mouseReleaseEvent(QMouseEvent *e)
{
    if (m_panning) {
        m_panning = false;
        return;
    }
    MacPenSample native;
    const qreal p = macPenLookup(e->timestamp(), &native) ? native.pressure : 1.0;
    penSample(Phase::Release, e->position(), p);
}

void DocCanvas::keyPressEvent(QKeyEvent *e)
{
    if (e->key() == Qt::Key_Space && !e->isAutoRepeat()) {
        m_spaceHeld = true;
        return;
    }
    QQuickRhiItem::keyPressEvent(e);
}

void DocCanvas::keyReleaseEvent(QKeyEvent *e)
{
    if (e->key() == Qt::Key_Space && !e->isAutoRepeat()) {
        m_spaceHeld = false;
        return;
    }
    QQuickRhiItem::keyReleaseEvent(e);
}
