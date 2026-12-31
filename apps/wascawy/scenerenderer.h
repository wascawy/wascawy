// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

#include <algorithm>
#include <cstdint>

// GPU renderer for a Wascawy scene (built by the Rust engine, see
// crates/engine/src/gpu.rs). Draws each layer into its own texture, in
// action-log order, then composites the layers over the paper colour.
// Used by the interactive canvas and by the headless --export mode.

#include <QMatrix4x4>
#include <cmath>
#include <QSize>
#include <rhi/qrhi.h>

#include <memory>
#include <optional>
#include <vector>

#include "rust/cxx.h"
#include "wy_bridge/lib.h"

// 2D affine map: x' = a·x + c·y + tx, y' = b·x + d·y + ty.
struct Affine2
{
    double a = 1, b = 0, c = 0, d = 1, tx = 0, ty = 0;

    static Affine2 from(const wy::Xf &x) { return {x.a, x.b, x.c, x.d, x.tx, x.ty}; }
    static Affine2 translate(double x, double y) { return {1, 0, 0, 1, x, y}; }
    static Affine2 scale(double k) { return {k, 0, 0, k, 0, 0}; }
    static Affine2 rotate(double radians)
    {
        const double c = std::cos(radians), s = std::sin(radians);
        return {c, s, -s, c, 0, 0};
    }
    bool operator==(const Affine2 &o) const
    {
        return a == o.a && b == o.b && c == o.c && d == o.d && tx == o.tx && ty == o.ty;
    }
    Affine2 inverse() const
    {
        const double det = a * d - b * c;
        if (det == 0)
            return {};
        const double ia = d / det, ib = -b / det, ic = -c / det, id = a / det;
        return {ia, ib, ic, id, -(ia * tx + ic * ty), -(ib * tx + id * ty)};
    }
    // this ∘ o (apply o first).
    Affine2 operator*(const Affine2 &o) const
    {
        return {a * o.a + c * o.b, b * o.a + d * o.b, a * o.c + c * o.d, b * o.c + d * o.d,
                a * o.tx + c * o.ty + tx, b * o.tx + d * o.ty + ty};
    }
    double uniformScale() const { return std::sqrt(std::abs(a * d - b * c)); }
    QMatrix4x4 toMatrix() const
    {
        QMatrix4x4 m;
        m(0, 0) = float(a);
        m(1, 0) = float(b);
        m(0, 1) = float(c);
        m(1, 1) = float(d);
        m(0, 3) = float(tx);
        m(1, 3) = float(ty);
        return m;
    }
};

class SceneRenderer
{
public:
    SceneRenderer();
    ~SceneRenderer();

    // One-shot use (export, benchmark): the whole scene, uploaded by the
    // next render().
    void setScene(rust::Box<wy::Scene> scene);

    // Incremental use (the canvas), between frames on the render thread.
    // `attach` first; uploads made by the sync calls go out with the next
    // frame.
    void attach(QRhi *rhi);
    // A new document: paper, view, layers and images (no geometry); clears
    // ops and geometry.
    void setDocument(rust::Box<wy::Scene> doc);
    // Keeps the first `keep` ops and appends `tail`.
    void syncOps(size_t keep, rust::Vec<wy::Op> tail);
    // Geometry `kind` (0 marker, 1 chisel, 2 pencil, 3 fill) is now `all`,
    // of which the first `keep` floats are unchanged since the last sync.
    void syncGeometry(int kind, rust::Slice<const float> all, size_t keep);
    void setLayers(rust::Vec<wy::Layer> layers, rust::Vec<uint32_t> order);
    // Draws only the first `limit` ops (playback; SIZE_MAX, the default:
    // all). Lowering it goes back like an undo; raising it draws only the
    // ops it adds. It must not fall inside a paste.
    void setOpLimit(size_t limit);
    // The in-progress stroke, drawn after the document's operations.
    void setLive(rust::Box<wy::Scene> live);
    // All of the above from the editor: what changed since the last call
    // (everything if `newDocument`). Needs `attach` first.
    void syncEditor(wy::Editor &editor, bool newDocument);

    // Limits how much drawing one frame does (in vertices, roughly; 0, the
    // default, draws everything). After a view change, a redraw over the
    // limit is spread over several frames into a second set of layers,
    // while the layers from the last complete redraw are shown moved to
    // the new view; `redrawing()` is true until it's done (render again).
    // A live stroke meanwhile is drawn over its layer's shown image.
    void setFrameBudget(size_t cost) { m_frameBudget = cost; }
    // The next budget, given the last one and how long that frame took
    // (`frameNs`, from one frame's start to the next): smaller when frames
    // run slower than about 60 fps, larger again (up to `max`) when they
    // keep up.
    static size_t adaptFrameBudget(size_t budget, qint64 frameNs, size_t max);
    bool redrawing() const { return m_redrawing; }
    // Shows `layer` (-1: none) moved by `xf` (output pixels), drawn from its
    // cached image: a cheap preview while a layer transform is dragged.
    void setLayerPreview(int layer, const Affine2 &xf) { m_previewLayer = layer; m_previewXf = xf; }
    // Off: draw ops even when they're outside the output (for checking).
    void setCulling(bool on) { m_culling = on; }

    bool hasScene() const { return m_doc.has_value(); }
    // Layers that have textures (for tests).
    size_t layerTextureCount() const
    {
        return size_t(std::count_if(m_targets.begin(), m_targets.end(), [](const LayerTarget &t) { return bool(t.texture); }));
    }
    // Canvas → output pixels for the view saved in the document.
    Affine2 savedView() const;

    // Records a frame into `target` (which must belong to `rhi`).
    // `canvasToOutput` maps canvas units to output pixels, y up. If
    // `readback` is given, `readTexture` (the target's texture) is read
    // back at the end of the frame.
    //
    // Layers are kept rendered between frames: while the view and size
    // stay the same, only operations added since the last frame are drawn
    // (the in-progress stroke goes on a copy of its layer). Operations
    // that fall outside the output aren't drawn.
    void render(QRhi *rhi, QRhiCommandBuffer *cb, QRhiRenderTarget *target, const Affine2 &canvasToOutput,
                QRhiReadbackResult *readback = nullptr, QRhiTexture *readTexture = nullptr);

    void releaseResources();

private:
    struct LayerTarget
    {
        std::unique_ptr<QRhiTexture> texture;
        std::unique_ptr<QRhiTextureRenderTarget> clearTarget; // clears on begin
        std::unique_ptr<QRhiTextureRenderTarget> loadTarget;  // keeps contents
        std::unique_ptr<QRhiShaderResourceBindings> srb;      // samples this layer
        std::unique_ptr<QRhiShaderResourceBindings> smoothSrb; // same, bilinear
        bool cleared = false;
    };
    // A vertex buffer with room to grow; `size` floats are valid.
    struct Geometry
    {
        std::unique_ptr<QRhiBuffer> buffer;
        size_t capacity = 0;
        size_t size = 0;
    };

    // An op to draw this frame: index into m_ops (SIZE_MAX for the live
    // stroke's) and source (0 document, 1 live).
    struct Item
    {
        const wy::Op *op;
        size_t index;
        int source;
    };

    QRhiResourceUpdateBatch *batch();
    // Appends ops from `from` on that touch the output at `view`, until
    // their cost reaches `budget` (0: no limit); returns the index after
    // the last op looked at.
    size_t collect(size_t from, const Affine2 &view, QSize size, size_t budget, std::vector<Item> &out) const;
    void createStaticResources();
    void uploadImages(QRhiResourceUpdateBatch *u);
    void makeImageSrbs();
    std::unique_ptr<QRhiShaderResourceBindings> textureSrb(QRhiTexture *tex, QRhiSampler *sampler);
    LayerTarget makeTarget();
    void ensureTargets(QSize size);
    void ensureUbo(quint32 slotCount);
    void rebuildBindings();
    void ensureCompositePipeline(QRhiRenderPassDescriptor *rp);
    // depth: 0 none, 1 depth-only max pass, 2 colour pass (EQUAL + stencil).
    std::unique_ptr<QRhiGraphicsPipeline> makePipeline(const char *vert, const char *frag,
                                                      const QRhiVertexInputLayout &layout, int blend,
                                                      int depth, QRhiRenderPassDescriptor *rp,
                                                      QRhiShaderResourceBindings *srb);

    // The document (for export: including geometry, loaded on render).
    std::optional<rust::Box<wy::Scene>> m_doc;
    bool m_loadDocGeometry = false;
    bool m_imagesDirty = false;
    std::vector<wy::Op> m_ops;
    size_t m_opLimit = SIZE_MAX;
    size_t shownOps() const { return std::min(m_ops.size(), m_opLimit); }
    rust::Vec<wy::Layer> m_layers;
    rust::Vec<uint32_t> m_order;
    wy::Rgba m_paper{1, 1, 1, 1};
    Geometry m_geometry[4]; // marker, chisel, pencil, fill
    std::optional<rust::Box<wy::Scene>> m_live;
    rust::Vec<wy::Op> m_liveOps;
    bool m_liveDirty = false;
    uint64_t m_layersRevision = ~0ull, m_liveRevision = ~0ull, m_imagesRevision = 0;
    std::unique_ptr<QRhiBuffer> m_liveMarker, m_liveChisel, m_livePencil;

    // Layer cache: valid for m_cacheView at m_targetSize, with the first
    // m_drawnOps ops drawn.
    bool m_cacheValid = false;
    Affine2 m_cacheView;
    size_t m_drawnOps = 0;
    // A copy of the layers as they were after m_checkpointOps ops, kept a
    // few dozen ops behind, so undo restores it and redraws only the ops
    // since instead of everything.
    std::vector<std::unique_ptr<QRhiTexture>> m_checkpoint;
    size_t m_checkpointOps = 0;
    size_t m_checkpointCount = 0; // layers that existed then
    std::vector<bool> m_checkpointHas; // per layer: had a texture then
    bool m_checkpointValid = false;
    bool m_restoreCheckpoint = false;

    // A redraw for m_buildView in progress in m_back, with ops up to
    // m_buildNext drawn (see setFrameBudget).
    size_t m_frameBudget = 0;
    bool m_culling = true;
    int m_previewLayer = -1;
    Affine2 m_previewXf;
    bool m_building = false;
    bool m_redrawing = false; // the last frame showed an older view
    Affine2 m_buildView;
    size_t m_buildNext = 0;
    bool m_buildCheckpoint = false; // took the checkpoint for it
    size_t m_buildPasteDepth = 0;   // pastes open where it stopped
    std::vector<LayerTarget> m_back;

    QRhi *m_rhi = nullptr;
    QRhiResourceUpdateBatch *m_pending = nullptr;
    std::unique_ptr<QRhiBuffer> m_quad, m_ubuf;
    quint32 m_uboStride = 0;
    quint32 m_uboSlots = 0;
    std::unique_ptr<QRhiSampler> m_sampler;
    std::unique_ptr<QRhiShaderResourceBindings> m_strokeSrb;

    QSize m_targetSize;
    std::vector<LayerTarget> m_targets;
    LayerTarget m_scratch; // the live stroke's layer, copied
    // Pastes draw into these (one per nesting level), then composite.
    std::vector<LayerTarget> m_pasteTargets;
    // For each op, the first op of the outermost paste it's in (or its
    // own index): redraws and checkpoints start only there.
    std::vector<size_t> m_groupStart;
    // Per layer: shown or drawn on, so it needs textures (see markNeeded).
    std::vector<bool> m_needed;
    void markNeeded(uint32_t layer);
    void markNeeded(const rust::Vec<uint32_t> &layers);
    bool needed(size_t layer) const;
    std::unique_ptr<QRhiRenderBuffer> m_depth;
    std::unique_ptr<QRhiRenderPassDescriptor> m_layerRp;

    // [brush][eraser] for marker (0), pencil (1), chisel (2).
    std::unique_ptr<QRhiGraphicsPipeline> m_strokePipelines[3][2];
    // Depth-only first pass for marker and chisel (index by brush).
    std::unique_ptr<QRhiGraphicsPipeline> m_maxPipelines[3];
    std::unique_ptr<QRhiGraphicsPipeline> m_fillPipeline, m_mergePipeline, m_compositePipeline, m_movedPipeline;
    std::unique_ptr<QRhiGraphicsPipeline> m_pastePipeline; // a paste's scratch, inside its quad
    // A layer's image moved to another view, into the live stroke's copy.
    std::unique_ptr<QRhiGraphicsPipeline> m_movedLayerPipeline;
    QRhiRenderPassDescriptor *m_compositeRp = nullptr;

    // Placed images (index = document image) and the paper texture.
    std::unique_ptr<QRhiBuffer> m_unitQuad;
    std::unique_ptr<QRhiSampler> m_linearSampler, m_paperSampler;
    std::vector<std::unique_ptr<QRhiTexture>> m_images;
    std::vector<std::unique_ptr<QRhiShaderResourceBindings>> m_imageSrbs;
    std::unique_ptr<QRhiTexture> m_paperTexture;
    std::unique_ptr<QRhiShaderResourceBindings> m_paperSrb;
    std::unique_ptr<QRhiGraphicsPipeline> m_imagePipeline, m_paperPipeline;
    std::vector<float> m_paperPasses;
    float m_paperStrength = 1.0f;
    int m_paperImage = -1;
};
