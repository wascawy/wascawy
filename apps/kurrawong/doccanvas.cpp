#include "doccanvas.h"

#include <QNativeGestureEvent>
#include <QQuickWindow>

#include <cmath>

class DocCanvasRenderer : public QQuickRhiItemRenderer
{
public:
    void initialize(QRhiCommandBuffer *) override {}

    void synchronize(QQuickRhiItem *item) override
    {
        auto *canvas = static_cast<DocCanvas *>(item);
        if (canvas->m_pending) {
            m_scene.setScene(std::move(*canvas->m_pending));
            canvas->m_pending.reset();
        }
        m_view = canvas->m_user * canvas->m_docView;
    }

    void render(QRhiCommandBuffer *cb) override
    {
        if (!m_scene.hasScene()) {
            cb->beginPass(renderTarget(), QColor(200, 200, 200), {1.0f, 0});
            cb->endPass();
            return;
        }
        m_scene.render(rhi(), cb, renderTarget(), m_view);
    }

private:
    SceneRenderer m_scene;
    Affine2 m_view;
};

DocCanvas::DocCanvas()
{
    setAcceptedMouseButtons(Qt::LeftButton | Qt::MiddleButton);
    setStatus(QStringLiteral("Open a Mischief .art file"));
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

void DocCanvas::setSource(const QUrl &url)
{
    if (url == m_source)
        return;
    m_source = url;
    emit sourceChanged();
    const QString path = url.isLocalFile() ? url.toLocalFile() : url.toString();
    try {
        rust::Box<kw::Scene> scene = kw::open_scene(path.toStdString());
        m_docView = Affine2::from(scene->view());
        m_user = {};
        QStringList notes;
        for (const auto &w : scene->warnings())
            notes << QString::fromStdString(std::string(w));
        m_pending.emplace(std::move(scene));
        setStatus(notes.isEmpty() ? url.fileName() : url.fileName() + QStringLiteral(" (") + notes.join(QStringLiteral("; ")) + QStringLiteral(")"));
    } catch (const rust::Error &e) {
        setStatus(QStringLiteral("Couldn't open: ") + QString::fromUtf8(e.what()));
    }
    update();
}

void DocCanvas::resetView()
{
    m_user = {};
    update();
}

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
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    if (e->modifiers() & (Qt::ControlModifier | Qt::MetaModifier)) {
        zoomAt(e->position(), std::pow(1.0015, e->angleDelta().y()));
    } else {
        // Trackpads give pixel deltas; mouse wheels only angle deltas.
        const QPointF d = e->pixelDelta().isNull() ? QPointF(e->angleDelta()) / 2.0 : QPointF(e->pixelDelta());
        m_user = Affine2::translate(d.x() * dpr, -d.y() * dpr) * m_user;
        update();
    }
    e->accept();
}

void DocCanvas::mousePressEvent(QMouseEvent *e)
{
    m_lastDrag = e->position();
    e->accept();
}

void DocCanvas::mouseMoveEvent(QMouseEvent *e)
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    const QPointF d = e->position() - m_lastDrag;
    m_lastDrag = e->position();
    m_user = Affine2::translate(d.x() * dpr, -d.y() * dpr) * m_user;
    update();
}
