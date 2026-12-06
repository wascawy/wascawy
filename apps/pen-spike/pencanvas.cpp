// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "pencanvas.h"
#include "macpen.h"

#include <QFile>
#include <QQuickWindow>
#include <QTabletEvent>
#include <rhi/qrhi.h>

#include <algorithm>
#include <cmath>
#include <vector>

namespace {

QShader loadShader(const QString &path)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        qFatal("missing shader %s", qPrintable(path));
    return QShader::fromSerialized(f.readAll());
}

QString deviceName(const QPointingDevice *d)
{
    if (!d)
        return QStringLiteral("?");
    QString type;
    switch (d->type()) {
    case QInputDevice::DeviceType::Mouse: type = "mouse"; break;
    case QInputDevice::DeviceType::TouchPad: type = "touchpad"; break;
    case QInputDevice::DeviceType::Stylus: type = "stylus"; break;
    case QInputDevice::DeviceType::Airbrush: type = "airbrush"; break;
    case QInputDevice::DeviceType::Puck: type = "puck"; break;
    default: type = "other"; break;
    }
    return QStringLiteral("%1 \"%2\"").arg(type, d->name());
}

// ---- Renderer (runs on Qt Quick's render thread) --------------------------

class PenRenderer : public QQuickRhiItemRenderer
{
public:
    void initialize(QRhiCommandBuffer *) override
    {
        if (m_rhi != rhi()) {
            m_pipeline.reset();
            m_vbuf.reset();
            m_rhi = rhi();
        }
        if (m_pipeline)
            return;

        m_ubuf.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::UniformBuffer, 80));
        m_ubuf->create();
        m_srb.reset(m_rhi->newShaderResourceBindings());
        m_srb->setBindings({QRhiShaderResourceBinding::uniformBuffer(
            0, QRhiShaderResourceBinding::VertexStage | QRhiShaderResourceBinding::FragmentStage,
            m_ubuf.get())});
        m_srb->create();

        m_pipeline.reset(m_rhi->newGraphicsPipeline());
        QRhiGraphicsPipeline::TargetBlend blend;
        blend.enable = true;
        blend.srcColor = QRhiGraphicsPipeline::One;
        blend.dstColor = QRhiGraphicsPipeline::OneMinusSrcAlpha;
        blend.srcAlpha = QRhiGraphicsPipeline::One;
        blend.dstAlpha = QRhiGraphicsPipeline::OneMinusSrcAlpha;
        m_pipeline->setTargetBlends({blend});
        m_pipeline->setShaderStages(
            {{QRhiShaderStage::Vertex, loadShader(":/shaders/stamp.vert.qsb")},
             {QRhiShaderStage::Fragment, loadShader(":/shaders/stamp.frag.qsb")}});
        QRhiVertexInputLayout layout;
        layout.setBindings({{PEN_FLOATS_PER_VERTEX * sizeof(float)}});
        layout.setAttributes({{0, 0, QRhiVertexInputAttribute::Float2, 0},
                              {0, 1, QRhiVertexInputAttribute::Float3, 2 * sizeof(float)}});
        m_pipeline->setVertexInputLayout(layout);
        m_pipeline->setSampleCount(renderTarget()->sampleCount());
        m_pipeline->setShaderResourceBindings(m_srb.get());
        m_pipeline->setRenderPassDescriptor(renderTarget()->renderPassDescriptor());
        m_pipeline->create();
    }

    void synchronize(QQuickRhiItem *item) override
    {
        auto *canvas = static_cast<PenCanvas *>(item);
        m_shared = canvas->shared();
        m_size = QSizeF(item->width(), item->height());
        m_inputNs = m_shared->lastInputNs.load();

        size_t len = 0;
        const float *data = pen_canvas_vertices(canvas->core(), &len);
        const uint64_t generation = pen_canvas_generation(canvas->core());
        if (generation != m_generation) {
            m_vertices.clear();
            m_uploaded = 0;
            m_generation = generation;
        }
        // Finished strokes (before stable_len) never change; the stroke in
        // progress is rebuilt on every sample, so replace everything after.
        const size_t keep = std::min({m_vertices.size(), pen_canvas_stable_len(canvas->core()), len});
        m_vertices.resize(keep);
        m_uploaded = std::min<quint32>(m_uploaded, quint32(keep * sizeof(float)));
        m_vertices.insert(m_vertices.end(), data + keep, data + len);
    }

    void render(QRhiCommandBuffer *cb) override
    {
        QRhiResourceUpdateBatch *u = m_rhi->nextResourceUpdateBatch();

        const quint32 bytes = quint32(m_vertices.size() * sizeof(float));
        if (bytes > 0 && (!m_vbuf || m_vbuf->size() < bytes)) {
            m_vbuf.reset(m_rhi->newBuffer(QRhiBuffer::Static, QRhiBuffer::VertexBuffer,
                                          std::max<quint32>(bytes * 2, 1 << 20)));
            m_vbuf->create();
            m_uploaded = 0;
        }
        if (bytes > m_uploaded) {
            u->uploadStaticBuffer(m_vbuf.get(), m_uploaded, bytes - m_uploaded,
                                  reinterpret_cast<const char *>(m_vertices.data()) + m_uploaded);
            m_uploaded = bytes;
        }

        QMatrix4x4 mvp = m_rhi->clipSpaceCorrMatrix();
        mvp.ortho(0, float(m_size.width()), float(m_size.height()), 0, -1, 1);
        const float color[4] = {0.0f, 0.0f, 0.0f, 1.0f};
        u->updateDynamicBuffer(m_ubuf.get(), 0, 64, mvp.constData());
        u->updateDynamicBuffer(m_ubuf.get(), 64, 16, color);

        const QSize px = renderTarget()->pixelSize();
        cb->beginPass(renderTarget(), Qt::white, {1.0f, 0}, u);
        const int count = int(m_vertices.size() / PEN_FLOATS_PER_VERTEX);
        if (count > 0) {
            cb->setGraphicsPipeline(m_pipeline.get());
            cb->setViewport({0, 0, float(px.width()), float(px.height())});
            cb->setShaderResources();
            const QRhiCommandBuffer::VertexInput input(m_vbuf.get(), 0);
            cb->setVertexInput(0, 1, &input);
            cb->draw(count);
        }
        cb->endPass();

        if (m_shared && m_inputNs > 0)
            m_shared->renderLatencyNs = m_shared->clock.nsecsElapsed() - m_inputNs;
    }

private:
    QRhi *m_rhi = nullptr;
    std::unique_ptr<QRhiBuffer> m_ubuf, m_vbuf;
    std::unique_ptr<QRhiShaderResourceBindings> m_srb;
    std::unique_ptr<QRhiGraphicsPipeline> m_pipeline;
    std::vector<float> m_vertices;
    quint32 m_uploaded = 0;
    uint64_t m_generation = 0;
    QSizeF m_size;
    qint64 m_inputNs = 0;
    std::shared_ptr<PenCanvas::Shared> m_shared;
};

} // namespace

// ---- PenCanvas (GUI thread) ------------------------------------------------

PenCanvas::PenCanvas()
    : m_core(pen_canvas_new()), m_shared(std::make_shared<Shared>())
{
    m_shared->clock.start();
    setAcceptedMouseButtons(Qt::LeftButton);
    applyBrush();
    // PEN_SPIKE_SMOOTHING=n sets the initial smoothing passes.
    bool ok = false;
    const int smoothing = qEnvironmentVariableIntValue("PEN_SPIKE_SMOOTHING", &ok);
    m_smoothing = -1;
    setSmoothing(ok ? smoothing : 3);

    connect(&m_statsTimer, &QTimer::timeout, this, &PenCanvas::updateStats);
    m_statsTimer.start(250);

    // PEN_SPIKE_LOG=/path/file.csv records every sample.
    const QString logPath = qEnvironmentVariable("PEN_SPIKE_LOG");
    if (!logPath.isEmpty()) {
        m_log.setFileName(logPath);
        if (m_log.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text))
            m_log.write("ms,source,phase,x,y,pressure,xtilt,ytilt\n");
    }
}

PenCanvas::~PenCanvas()
{
    if (m_filteredWindow)
        m_filteredWindow->removeEventFilter(this);
    pen_canvas_free(m_core);
}

QQuickRhiItemRenderer *PenCanvas::createRenderer()
{
    return new PenRenderer;
}

void PenCanvas::setBrushSize(qreal size)
{
    if (qFuzzyCompare(size, m_brushSize))
        return;
    m_brushSize = size;
    applyBrush();
    emit brushSizeChanged();
}

void PenCanvas::applyBrush()
{
    pen_canvas_set_brush(m_core, float(m_brushSize), 0.8f, 0.8f, 0.5f);
}

void PenCanvas::setSmoothing(int passes)
{
    passes = std::clamp(passes, 0, 16);
    if (passes == m_smoothing)
        return;
    m_smoothing = passes;
    pen_canvas_set_smoothing(m_core, uint32_t(passes));
    emit smoothingChanged();
}

bool PenCanvas::replayLog(const QString &path)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text))
        return false;
    f.readLine(); // header: ms,source,phase,x,y,pressure,xtilt,ytilt
    while (!f.atEnd()) {
        const QList<QByteArray> c = f.readLine().trimmed().split(',');
        if (c.size() < 6)
            continue;
        const Phase phase = c[2] == "press" ? Phase::Press
                          : c[2] == "release" ? Phase::Release
                                              : Phase::Move;
        handleSample(phase, {c[3].toDouble(), c[4].toDouble()}, c[5].toDouble(), "replay");
    }
    return true;
}

void PenCanvas::clear()
{
    pen_canvas_clear(m_core);
    m_minPressure = 2;
    m_maxPressure = -1;
    m_pressureBuckets.clear();
    update();
}

void PenCanvas::itemChange(ItemChange change, const ItemChangeData &value)
{
    if (change == ItemSceneChange) {
        if (m_filteredWindow)
            m_filteredWindow->removeEventFilter(this);
        m_filteredWindow = value.window;
        if (value.window)
            value.window->installEventFilter(this);
    }
    QQuickRhiItem::itemChange(change, value);
}

// Qt Quick gives tablet events to pointer handlers, not to items, and then
// sends items synthesized mouse events without pressure. So the canvas takes
// tablet events here, at the window, before Qt Quick sees them. Consuming
// them also stops the synthesized mouse events.
bool PenCanvas::eventFilter(QObject *watched, QEvent *e)
{
    switch (e->type()) {
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease:
        m_window.hit(m_shared->clock.elapsed());
        if (handleWindowTablet(static_cast<QTabletEvent *>(e)))
            return true;
        break;
    default:
        break;
    }
    return QQuickRhiItem::eventFilter(watched, e);
}

bool PenCanvas::handleWindowTablet(QTabletEvent *e)
{
    // At the window, position() is in window (scene) coordinates.
    const QPointF scenePos = e->position();
    const QPointF local = mapFromScene(scenePos);
    m_xTilt = e->xTilt();
    m_yTilt = e->yTilt();

    if (e->type() == QEvent::TabletPress) {
        const bool onOverlay = m_overlay
            && m_overlay->contains(m_overlay->mapFromScene(scenePos));
        if (!contains(local) || onOverlay)
            return false; // let Qt Quick handle it (buttons, slider)
        m_tabletStroke = true;
        m_device = deviceName(e->pointingDevice()) + " (tablet events)";
        handleSample(Phase::Press, local, e->pressure(), "tablet");
    } else if (!m_tabletStroke) {
        return false; // hover, or a stroke that began on the overlay
    } else if (e->type() == QEvent::TabletRelease) {
        m_tabletStroke = false;
        handleSample(Phase::Release, local, e->pressure(), "tablet");
    } else {
        handleSample(Phase::Move, local, e->pressure(), "tablet");
    }
    e->accept();
    return true;
}

void PenCanvas::setOverlay(QQuickItem *overlay)
{
    if (m_overlay == overlay)
        return;
    m_overlay = overlay;
    emit overlayChanged();
}

bool PenCanvas::event(QEvent *e)
{
    switch (e->type()) {
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease:
        handleTablet(static_cast<QTabletEvent *>(e));
        return true;
    default:
        return QQuickRhiItem::event(e);
    }
}

void PenCanvas::handleTablet(QTabletEvent *e)
{
    m_item.hit(m_shared->clock.elapsed());
    m_device = deviceName(e->pointingDevice());
    m_xTilt = e->xTilt();
    m_yTilt = e->yTilt();
    e->accept();

    if (e->type() == QEvent::TabletPress) {
        handleSample(Phase::Press, e->position(), e->pressure(), "tablet");
    } else if (e->type() == QEvent::TabletRelease) {
        handleSample(Phase::Release, e->position(), e->pressure(), "tablet");
    } else if (m_drawing) {
        handleSample(Phase::Move, e->position(), e->pressure(), "tablet");
    }
}

// Mouse/trackpad, or pen input Qt delivered as mouse events. On macOS the
// real pressure and tilt are looked up from the native event (macpen.mm).
void PenCanvas::handleMouse(Phase phase, QMouseEvent *e)
{
    m_mouse.hit(m_shared->clock.elapsed());
    qreal pressure = e->points().first().pressure();
    const char *source = "mouse";
    MacPenSample native;
    if (macPenLookup(e->timestamp(), &native)) {
        source = native.tablet ? "mouse+native-pen" : "mouse+native";
        if (phase != Phase::Release)
            pressure = native.pressure;
        if (native.tablet) {
            // macOS reports tilt as -1..1; show it in degrees like Qt (±60).
            m_xTilt = native.tiltX * 60;
            m_yTilt = native.tiltY * 60;
        }
    }
    if (phase == Phase::Press)
        m_device = deviceName(e->pointingDevice()) + " (as mouse; " + source + ")";
    handleSample(phase, e->position(), pressure, source);
}

void PenCanvas::mousePressEvent(QMouseEvent *e)
{
    handleMouse(Phase::Press, e);
}

void PenCanvas::mouseMoveEvent(QMouseEvent *e)
{
    handleMouse(Phase::Move, e);
}

void PenCanvas::mouseReleaseEvent(QMouseEvent *e)
{
    handleMouse(Phase::Release, e);
}

void PenCanvas::handleSample(Phase phase, QPointF pos, qreal pressure, const char *source)
{
    m_shared->lastInputNs = m_shared->clock.nsecsElapsed();
    if (phase != Phase::Release) {
        m_lastPressure = pressure;
        m_minPressure = std::min(m_minPressure, pressure);
        m_maxPressure = std::max(m_maxPressure, pressure);
        m_pressureBuckets.insert(int(pressure * 1000));
    }

    const float x = float(pos.x()), y = float(pos.y()), p = float(pressure);
    switch (phase) {
    case Phase::Press:
        m_drawing = true;
        pen_stroke_begin(m_core, x, y, p);
        break;
    case Phase::Move:
        pen_stroke_add(m_core, x, y, p);
        break;
    case Phase::Release:
        m_drawing = false;
        pen_stroke_end(m_core);
        break;
    }

    if (m_log.isOpen()) {
        static const char *names[] = {"press", "move", "release"};
        m_log.write(QStringLiteral("%1,%2,%3,%4,%5,%6,%7,%8\n")
                        .arg(m_shared->clock.elapsed())
                        .arg(source, names[int(phase)])
                        .arg(x).arg(y).arg(p).arg(m_xTilt).arg(m_yTilt)
                        .toUtf8());
    }
    update();
}

void PenCanvas::drawTestStroke()
{
    const qreal w = width(), h = height();
    const int n = 400;
    for (int i = 0; i <= n; ++i) {
        const qreal t = qreal(i) / n;
        const QPointF pos(w * (0.1 + 0.8 * t), h * (0.5 + 0.25 * std::sin(t * 4 * M_PI)));
        handleSample(i == 0 ? Phase::Press : i == n ? Phase::Release : Phase::Move, pos, t,
                     "selftest");
    }
}

void PenCanvas::noteQmlSample(qreal pressure, int deviceType)
{
    m_qml.hit(m_shared->clock.elapsed());
    m_qmlPressure = pressure;
    m_qmlDevice = QString::number(deviceType);
}

void PenCanvas::Rate::hit(qint64 nowMs)
{
    times.push_back(nowMs);
    ++total;
    perSecond(nowMs);
}

int PenCanvas::Rate::perSecond(qint64 nowMs)
{
    while (!times.empty() && times.front() < nowMs - 1000)
        times.pop_front();
    return int(times.size());
}

void PenCanvas::updateStats()
{
    const qint64 now = m_shared->clock.elapsed();
    const auto line = [now](const char *name, Rate &r) {
        return QStringLiteral("%1: %2/s (total %3)").arg(name).arg(r.perSecond(now)).arg(r.total);
    };
    QStringList s;
    s << QStringLiteral("device: %1").arg(m_device.isEmpty() ? "-" : m_device);
    s << line("window tablet events", m_window);
    s << line("item tablet events", m_item);
    s << line("mouse events", m_mouse);
    s << line("QML PointHandler", m_qml)
             + QStringLiteral(", pressure %1, device type %2")
                   .arg(m_qmlPressure, 0, 'f', 3)
                   .arg(m_qmlDevice);
    s << QStringLiteral("pressure: now %1, range %2..%3, %4 distinct values")
             .arg(m_lastPressure, 0, 'f', 3)
             .arg(m_maxPressure < 0 ? 0 : m_minPressure, 0, 'f', 3)
             .arg(std::max<qreal>(m_maxPressure, 0), 0, 'f', 3)
             .arg(m_pressureBuckets.size());
    s << QStringLiteral("tilt: x %1, y %2").arg(m_xTilt, 0, 'f', 1).arg(m_yTilt, 0, 'f', 1);
#ifdef Q_OS_MACOS
    const MacPenStats mac = macPenStats();
    s << QStringLiteral("macOS events: %1 (pen-flagged %2, proximity %3), last type %4 subtype %5 pressure %6")
             .arg(mac.events).arg(mac.tabletPoints).arg(mac.proximity)
             .arg(mac.lastType).arg(mac.lastSubtype).arg(mac.lastPressure, 0, 'f', 3);
    s << QStringLiteral("Qt mouse events matched to macOS events: %1, missed %2")
             .arg(mac.matched).arg(mac.missed);
#endif
    s << QStringLiteral("input to render: %1 ms")
             .arg(m_shared->renderLatencyNs.load() / 1e6, 0, 'f', 1);
    s << QStringLiteral("stamps: %1").arg(pen_canvas_stamp_count(m_core));
    if (m_log.isOpen())
        m_log.flush();

    const QString joined = s.join('\n');
    if (joined != m_stats) {
        m_stats = joined;
        emit statsChanged();
    }
}
