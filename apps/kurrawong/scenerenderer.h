#pragma once

// GPU renderer for a Kurrawong scene (built by the Rust engine, see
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
#include "kw_bridge/lib.h"

// 2D affine map: x' = a·x + c·y + tx, y' = b·x + d·y + ty.
struct Affine2
{
    double a = 1, b = 0, c = 0, d = 1, tx = 0, ty = 0;

    static Affine2 from(const kw::Xf &x) { return {x.a, x.b, x.c, x.d, x.tx, x.ty}; }
    static Affine2 translate(double x, double y) { return {1, 0, 0, 1, x, y}; }
    static Affine2 scale(double k) { return {k, 0, 0, k, 0, 0}; }
    static Affine2 rotate(double radians)
    {
        const double c = std::cos(radians), s = std::sin(radians);
        return {c, s, -s, c, 0, 0};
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

    void setScene(rust::Box<kw::Scene> scene);
    // The in-progress stroke, drawn after the document's operations.
    void setLive(rust::Box<kw::Scene> live);
    bool hasScene() const { return m_scene.has_value(); }
    // Canvas → output pixels for the view saved in the document.
    Affine2 savedView() const;

    // Records a frame into `target` (which must belong to `rhi`).
    // `canvasToOutput` maps canvas units to output pixels, y up. If
    // `readback` is given, `readTexture` (the target's texture) is read
    // back at the end of the frame.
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
    };

    void createStaticResources();
    void uploadImages(QRhiResourceUpdateBatch *u);
    std::unique_ptr<QRhiShaderResourceBindings> textureSrb(QRhiTexture *tex, QRhiSampler *sampler);
    void ensureTargets(QSize size);
    void ensureCompositePipeline(QRhiRenderPassDescriptor *rp);
    // depth: 0 none, 1 depth-only max pass, 2 colour pass (EQUAL + stencil).
    std::unique_ptr<QRhiGraphicsPipeline> makePipeline(const char *vert, const char *frag,
                                                      const QRhiVertexInputLayout &layout, int blend,
                                                      int depth, QRhiRenderPassDescriptor *rp,
                                                      QRhiShaderResourceBindings *srb);

    std::optional<rust::Box<kw::Scene>> m_scene;
    rust::Vec<kw::Op> m_ops;
    rust::Vec<kw::Layer> m_layers;
    rust::Vec<uint32_t> m_order;
    kw::Rgba m_paper{1, 1, 1, 1};
    bool m_geometryDirty = false;
    std::optional<rust::Box<kw::Scene>> m_live;
    rust::Vec<kw::Op> m_liveOps;
    bool m_liveDirty = false;
    std::unique_ptr<QRhiBuffer> m_liveMarker, m_liveChisel, m_livePencil;

    QRhi *m_rhi = nullptr;
    std::unique_ptr<QRhiBuffer> m_marker, m_chisel, m_pencil, m_fill, m_quad, m_ubuf;
    quint32 m_uboStride = 0;
    quint32 m_uboSlots = 0;
    std::unique_ptr<QRhiSampler> m_sampler;
    std::unique_ptr<QRhiShaderResourceBindings> m_strokeSrb;

    QSize m_targetSize;
    std::vector<LayerTarget> m_targets;
    std::unique_ptr<QRhiRenderBuffer> m_depth;
    std::unique_ptr<QRhiRenderPassDescriptor> m_layerRp;

    // [brush][eraser] for marker (0), pencil (1), chisel (2).
    std::unique_ptr<QRhiGraphicsPipeline> m_strokePipelines[3][2];
    // Depth-only first pass for marker and chisel (index by brush).
    std::unique_ptr<QRhiGraphicsPipeline> m_maxPipelines[3];
    std::unique_ptr<QRhiGraphicsPipeline> m_fillPipeline, m_mergePipeline, m_compositePipeline;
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
