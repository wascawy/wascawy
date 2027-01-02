// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas's render-thread side: a QQuickRhiItemRenderer that takes the
// editor's changes while the GUI thread waits (synchronize) and draws the
// scene with SceneRenderer.

#include "doccanvas.h"
#include "doccanvas_p.h"

#include <QColor>
#include <QQuickWindow>
#include <QElapsedTimer>

#include <memory>
#include <optional>

class DocCanvasRenderer : public QQuickRhiItemRenderer
{
public:
    // Big redraws (after a view change) are spread over frames of at most
    // this much drawing (see SceneRenderer::setFrameBudget), less on GPUs
    // that can't draw it in a frame (see SceneRenderer::adaptFrameBudget).
    static constexpr size_t kFrameBudget = 3'000'000;

    DocCanvasRenderer() { m_scene.setFrameBudget(m_budget); }

    void initialize(QRhiCommandBuffer *) override {}

    void synchronize(QQuickRhiItem *item) override
    {
        // The GUI thread is blocked here, so reading the editor is safe.
        // Only what changed since the last frame is sent to the GPU.
        auto *canvas = static_cast<DocCanvas *>(item);
        QRhi *rhi = item->window() ? item->window()->rhi() : nullptr;
        if (!rhi) {
            m_resync = true;
            return;
        }
        m_resync = false;
        m_scene.attach(rhi);
        const bool newDocument = canvas->m_editorGeneration != m_generation;
        m_generation = canvas->m_editorGeneration;
        m_scene.syncEditor(*canvas->m_editor, newDocument);
        syncPlayback(*canvas);
        m_view = canvas->m_playback ? canvas->playbackView() : canvas->view();
        m_scene.setLayerPreview(canvas->m_drag == DocCanvas::Drag::Layer ? int(canvas->m_editor->active_layer()) : -1,
                                canvas->m_layerPreview);
        if (canvas->m_pickPending) {
            m_pick = canvas->m_pickAt;
            m_canvas = canvas;
            canvas->m_pickPending = false;
        }
    }

    void render(QRhiCommandBuffer *cb) override
    {
        // While a redraw is spread over frames, the time from one frame to
        // the next (which waits for the GPU once it falls behind) sizes the
        // next frame's share.
        if (m_scene.redrawing() && m_frameClock.isValid()) {
            m_budget = SceneRenderer::adaptFrameBudget(m_budget, m_frameClock.nsecsElapsed(), kFrameBudget);
            m_scene.setFrameBudget(m_budget);
        }
        m_scene.render(rhi(), cb, renderTarget(), m_view);
        if (m_scene.redrawing())
            m_frameClock.restart();
        else
            m_frameClock.invalidate();
        if (m_pick && colorTexture())
            readPixel(cb, *m_pick);
        // Readbacks complete when the next frame starts, so a pick needs one.
        if (m_resync || m_scene.redrawing() || *m_readbacksPending > 0)
            update(); // the scene graph wasn't ready, a redraw continues, or a pick waits
    }

private:
    // Playback shows a prefix of the scene with the layers as they were
    // then; set again when it moves, and after syncEditor put the editor's
    // layers back (a layer shown or hidden meanwhile).
    void syncPlayback(DocCanvas &canvas)
    {
        const uint64_t revision = canvas.m_editor->revision();
        if (canvas.m_playbackSerial == m_playbackSerial && (!canvas.m_playback || revision == m_playbackRevision))
            return;
        m_playbackSerial = canvas.m_playbackSerial;
        m_playbackRevision = revision;
        if (canvas.m_playback) {
            const wy::Playback &p = **canvas.m_playback;
            const size_t beat = size_t(canvas.m_playbackBeat);
            m_scene.setLayers(p.layers_at(beat), p.order());
            m_scene.setOpLimit(p.ops_at(beat));
        } else {
            m_scene.setLayers(canvas.m_editor->scene_layers(), canvas.m_editor->scene_order());
            m_scene.setOpLimit(SIZE_MAX);
        }
    }

    // Reads one pixel of what was just drawn (output pixel, y up) and
    // hands its colour to the canvas.
    void readPixel(QRhiCommandBuffer *cb, QPoint at)
    {
        m_pick.reset();
        const QSize size = colorTexture()->pixelSize();
        if (at.x() < 0 || at.y() < 0 || at.x() >= size.width() || at.y() >= size.height())
            return;
        QRhiReadbackDescription d(colorTexture());
        d.setRect(QRect(at.x(), size.height() - 1 - at.y(), 1, 1)); // rows top first
        auto result = std::make_shared<QRhiReadbackResult>();
        QPointer<DocCanvas> canvas = m_canvas;
        std::shared_ptr<int> pending = m_readbacksPending;
        ++*pending;
        result->completed = [result, canvas, pending] {
            --*pending; // on the render thread, like render()
            const QByteArray &px = result->data;
            if (px.size() < 4 || !canvas)
                return;
            QColor c;
            if (result->format == QRhiTexture::BGRA8)
                c = QColor(uchar(px[2]), uchar(px[1]), uchar(px[0]));
            else
                c = QColor(uchar(px[0]), uchar(px[1]), uchar(px[2]));
            QMetaObject::invokeMethod(canvas, [canvas, c] { if (canvas) emit canvas->colorPicked(c); },
                                      Qt::QueuedConnection);
        };
        m_readbacks.push_back(result); // kept until the frame completes
        if (m_readbacks.size() > 8)
            m_readbacks.erase(m_readbacks.begin());
        QRhiResourceUpdateBatch *u = rhi()->nextResourceUpdateBatch();
        u->readBackTexture(d, result.get());
        cb->resourceUpdate(u);
    }

    SceneRenderer m_scene;
    size_t m_budget = kFrameBudget;
    QElapsedTimer m_frameClock;
    std::optional<QPoint> m_pick;
    QPointer<DocCanvas> m_canvas;
    std::vector<std::shared_ptr<QRhiReadbackResult>> m_readbacks;
    std::shared_ptr<int> m_readbacksPending = std::make_shared<int>(0);
    Affine2 m_view;
    quint64 m_generation = ~0ull;
    quint64 m_playbackSerial = 0;
    uint64_t m_playbackRevision = ~0ull;
    bool m_resync = false;
};

QQuickRhiItemRenderer *DocCanvas::createRenderer()
{
    return new DocCanvasRenderer;
}
