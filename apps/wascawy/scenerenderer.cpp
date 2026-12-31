// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "scenerenderer.h"

#include <QFile>
#include <QImage>

#include <algorithm>
#include <cstring>

namespace {

enum Blend { NoBlend, Over, Erase };

constexpr int kMarker = 0, kPencil = 1, kChisel = 2;
constexpr float kBandStep = 1.0f / 32768.0f; // VBO_Z_BAND_INCREMENT in Mischief
// Strokes per pass: the stencil reference (1..255) must not repeat within
// a pass, so a new pass (clearing depth and stencil) starts every 255.
constexpr int kMaxBands = 255;
constexpr float kAaPadPx = 2.0f;

// Layout of the uniform block shared by all shaders (std140).
struct Uniforms
{
    float mvp[16];
    float toOut[16];
    float color[4];
    float pen[4];   // size, size ratio, opacity ratio, noise
    float misc[4];  // px per geom unit, depth band, strong, nib scale (chisel)
    float clip[4];  // x, y, w, h
    float flags[4]; // has clip, AA pad px, opacity, unused
    float paper[16];    // paper texture passes: (scale, alpha) pairs
    float paperInfo[4]; // pass count, strength, texture width, height
};

QShader loadShader(const char *name)
{
    QFile f(QStringLiteral(":/shaders/%1.qsb").arg(QLatin1String(name)));
    if (!f.open(QIODevice::ReadOnly))
        qFatal("missing shader %s", name);
    return QShader::fromSerialized(f.readAll());
}

QRhiVertexInputLayout layout(quint32 stride, std::initializer_list<QRhiVertexInputAttribute> attrs)
{
    QRhiVertexInputLayout l;
    l.setBindings({{stride}});
    l.setAttributes(attrs);
    return l;
}

using A = QRhiVertexInputAttribute;
using B = QRhiVertexInputBinding;
// Marker and chisel: the points buffer bound twice, one point apart, so
// instance i sees segment (point i, point i + 1).
QRhiVertexInputLayout segmentLayout()
{
    QRhiVertexInputLayout l;
    l.setBindings({B(3 * 4, B::PerInstance), B(3 * 4, B::PerInstance)});
    l.setAttributes({A(0, 0, A::Float3, 0), A(1, 1, A::Float3, 0)});
    return l;
}
const QRhiVertexInputLayout markerLayout = segmentLayout();
const QRhiVertexInputLayout chiselLayout = segmentLayout();
QRhiVertexInputLayout stampLayout()
{
    QRhiVertexInputLayout l;
    l.setBindings({B(4 * 4, B::PerInstance)});
    l.setAttributes({A(0, 0, A::Float4, 0)});
    return l;
}
const QRhiVertexInputLayout pencilLayout = stampLayout();
const QRhiVertexInputLayout pointLayout = layout(2 * 4, {A(0, 0, A::Float2, 0)});

std::unique_ptr<QRhiBuffer> staticBuffer(QRhi *rhi, QRhiResourceUpdateBatch *u, rust::Slice<const float> data)
{
    const quint32 bytes = quint32(std::max<size_t>(data.size() * sizeof(float), 16));
    std::unique_ptr<QRhiBuffer> buf(rhi->newBuffer(QRhiBuffer::Immutable, QRhiBuffer::VertexBuffer, bytes));
    buf->create();
    if (!data.empty())
        u->uploadStaticBuffer(buf.get(), 0, quint32(data.size() * sizeof(float)), data.data());
    return buf;
}

// Rough GPU cost of an op, for spreading redraws over frames: vertices
// drawn (six per instance; marker and chisel draw theirs twice);
// full-layer passes count as a few thousand.
size_t opCost(const wy::Op &op)
{
    switch (op.kind) {
    case 0:
        return size_t(op.count) * 6 * (op.brush == kPencil ? 1 : 2) + 32;
    case 3:
        return 20000;
    default:
        return 4000;
    }
}

// Ops share a render pass while they draw on the same target: a layer (or
// the live stroke's copy of it), or a paste's scratch at some depth.
int64_t passKeyOf(uint32_t layer, int64_t pasteDepth, int source)
{
    return (int64_t(layer) * 64 + pasteDepth) * 2 + source;
}

// Whether a stroke or image can touch the output (strokes' bounds leave
// out the anti-aliasing room, a few pixels). Clears and merges always do.
bool onScreen(const wy::Op &op, const Affine2 &toOut, QSize size)
{
    if (op.kind != 0 && op.kind != 3)
        return true;
    const wy::Rgba &b = op.bounds;
    double x0 = INFINITY, y0 = INFINITY, x1 = -INFINITY, y1 = -INFINITY;
    for (auto [x, y] : {std::pair<double, double>{b.r, b.g}, {b.b, b.g}, {b.b, b.a}, {b.r, b.a}}) {
        const double ox = toOut.a * x + toOut.c * y + toOut.tx, oy = toOut.b * x + toOut.d * y + toOut.ty;
        x0 = std::min(x0, ox);
        x1 = std::max(x1, ox);
        y0 = std::min(y0, oy);
        y1 = std::max(y1, oy);
    }
    constexpr double pad = 8;
    return x1 >= -pad && y1 >= -pad && x0 <= size.width() + pad && y0 <= size.height() + pad;
}

} // namespace

SceneRenderer::SceneRenderer() = default;
SceneRenderer::~SceneRenderer()
{
    if (m_pending)
        m_pending->release();
}

// ---- Scene data ---------------------------------------------------------------

void SceneRenderer::attach(QRhi *rhi)
{
    if (m_rhi == rhi)
        return;
    releaseResources();
    m_rhi = rhi;
    if (rhi)
        createStaticResources();
}

QRhiResourceUpdateBatch *SceneRenderer::batch()
{
    if (!m_pending)
        m_pending = m_rhi->nextResourceUpdateBatch();
    return m_pending;
}

void SceneRenderer::setScene(rust::Box<wy::Scene> scene)
{
    m_doc.emplace(std::move(scene));
    m_loadDocGeometry = true; // uploaded in render(), when the QRhi is known
    m_imagesDirty = true;
    m_cacheValid = false;
}

void SceneRenderer::setDocument(rust::Box<wy::Scene> doc)
{
    m_doc.emplace(std::move(doc));
    const wy::Scene &d = **m_doc;
    m_layers = d.layers();
    m_order = d.order();
    m_paper = d.paper();
    m_paperImage = d.paper_image();
    m_paperStrength = d.paper_strength();
    const auto passes = d.paper_passes();
    m_paperPasses.assign(passes.begin(), passes.end());
    m_ops.clear();
    m_needed.clear();
    markNeeded(m_order);
    for (Geometry &g : m_geometry)
        g.size = 0;
    m_imagesDirty = true;
    m_cacheValid = false;
}

void SceneRenderer::markNeeded(uint32_t layer)
{
    if (m_needed.size() <= layer)
        m_needed.resize(layer + 1, false);
    m_needed[layer] = true;
}

void SceneRenderer::markNeeded(const rust::Vec<uint32_t> &layers)
{
    for (uint32_t l : layers)
        markNeeded(l);
}

bool SceneRenderer::needed(size_t layer) const
{
    return layer < m_needed.size() && m_needed[layer];
}

void SceneRenderer::syncOps(size_t keep, rust::Vec<wy::Op> tail)
{
    keep = std::min(keep, m_ops.size());
    if (m_building && keep < m_buildNext)
        m_building = false; // start that redraw again
    if (keep < m_drawnOps) { // drawn ops were removed (undo)
        if (m_cacheValid && m_checkpointValid && keep >= m_checkpointOps)
            m_restoreCheckpoint = true;
        else
            m_cacheValid = false;
    }
    m_ops.resize(keep);
    m_ops.insert(m_ops.end(), tail.begin(), tail.end());
    // Layers that ops draw on (or merge from) need textures; others, such
    // as the hidden sketch layers pastes draw from, don't.
    for (size_t i = keep; i < m_ops.size(); ++i) {
        markNeeded(m_ops[i].layer);
        if (m_ops[i].kind == 2)
            markNeeded(m_ops[i].from);
    }
    // Where each op's outermost paste starts (pastes are appended whole,
    // so `keep` is never inside one).
    m_groupStart.resize(keep);
    size_t depth = 0, start = keep;
    for (size_t i = keep; i < m_ops.size(); ++i) {
        if (depth == 0)
            start = i;
        if (m_ops[i].kind == 4)
            ++depth;
        else if (m_ops[i].kind == 5 && depth > 0)
            --depth;
        m_groupStart.push_back(start);
    }
}

void SceneRenderer::setOpLimit(size_t limit)
{
    const size_t shown = std::min(limit, m_ops.size());
    if (m_building && shown < m_buildNext)
        m_building = false; // start that redraw again
    if (shown < m_drawnOps) { // as for an undo (see syncOps)
        if (m_cacheValid && m_checkpointValid && shown >= m_checkpointOps)
            m_restoreCheckpoint = true;
        else
            m_cacheValid = false;
    }
    m_opLimit = limit;
}

void SceneRenderer::syncGeometry(int kind, rust::Slice<const float> all, size_t keep)
{
    Geometry &g = m_geometry[kind];
    if (!m_rhi)
        return;
    keep = std::min({keep, g.size, all.size()});
    if (!g.buffer || all.size() > g.capacity) {
        // Grow (by half again, so appends rarely reallocate) and upload all.
        g.capacity = std::max<size_t>(all.size() + all.size() / 2, 1 << 16);
        g.buffer.reset(m_rhi->newBuffer(QRhiBuffer::Static, QRhiBuffer::VertexBuffer, quint32(g.capacity * sizeof(float))));
        g.buffer->create();
        keep = 0;
    }
    if (all.size() > keep)
        batch()->uploadStaticBuffer(g.buffer.get(), quint32(keep * sizeof(float)),
                                    quint32((all.size() - keep) * sizeof(float)), all.data() + keep);
    g.size = all.size();
}

void SceneRenderer::setLayers(rust::Vec<wy::Layer> layers, rust::Vec<uint32_t> order)
{
    // Visibility, opacity and order only affect compositing; a moved
    // layer, or fewer layers, needs a redraw.
    bool moved = layers.size() < m_layers.size();
    for (size_t i = 0; i < std::min(layers.size(), m_layers.size()) && !moved; ++i)
        moved = !(Affine2::from(layers[i].matrix) == Affine2::from(m_layers[i].matrix));
    if (moved)
        m_cacheValid = false;
    m_layers = std::move(layers);
    m_order = std::move(order);
    markNeeded(m_order);
}

void SceneRenderer::setLive(rust::Box<wy::Scene> live)
{
    m_liveOps = live->ops();
    m_live.emplace(std::move(live));
    m_liveDirty = true;
}

void SceneRenderer::syncEditor(wy::Editor &editor, bool newDocument)
{
    wy::SyncLens keep = editor.take_sync();
    // An imported (or undone) image: everything again, with the images.
    if (editor.images_revision() != m_imagesRevision)
        newDocument = true;
    m_imagesRevision = editor.images_revision();
    if (newDocument) {
        setDocument(editor.document_snapshot());
        keep = {};
    } else if (editor.revision() != m_layersRevision) {
        setLayers(editor.scene_layers(), editor.scene_order());
    }
    m_layersRevision = editor.revision();
    syncOps(keep.ops, editor.ops_from(keep.ops));
    syncGeometry(0, editor.scene_marker(), keep.marker);
    syncGeometry(1, editor.scene_chisel(), keep.chisel);
    syncGeometry(2, editor.scene_pencil(), keep.pencil);
    syncGeometry(3, editor.scene_fill(), keep.fill);
    if (newDocument || editor.live_revision() != m_liveRevision) {
        setLive(editor.live_snapshot());
        m_liveRevision = editor.live_revision();
    }
}

Affine2 SceneRenderer::savedView() const
{
    return m_doc ? Affine2::from((*m_doc)->view()) : Affine2{};
}

void SceneRenderer::releaseResources()
{
    if (m_pending) {
        m_pending->release();
        m_pending = nullptr;
    }
    for (auto &row : m_strokePipelines)
        for (auto &p : row)
            p.reset();
    for (auto &p : m_maxPipelines)
        p.reset();
    m_fillPipeline.reset();
    m_mergePipeline.reset();
    m_pastePipeline.reset();
    m_pasteTargets.clear();
    m_compositePipeline.reset();
    m_compositeRp = nullptr;
    m_imagePipeline.reset();
    m_paperPipeline.reset();
    m_imageSrbs.clear();
    m_images.clear();
    m_paperSrb.reset();
    m_paperTexture.reset();
    m_unitQuad.reset();
    m_linearSampler.reset();
    m_paperSampler.reset();
    m_targets.clear();
    m_back.clear();
    m_building = false;
    m_movedPipeline.reset();
    m_movedLayerPipeline.reset();
    m_scratch = {};
    m_checkpoint.clear();
    m_checkpointHas.clear();
    m_checkpointValid = false;
    m_restoreCheckpoint = false;
    m_depth.reset();
    m_layerRp.reset();
    m_strokeSrb.reset();
    m_sampler.reset();
    for (Geometry &g : m_geometry)
        g = {}; // the next sync uploads everything again
    m_liveMarker.reset();
    m_liveChisel.reset();
    m_livePencil.reset();
    m_liveDirty = m_live.has_value();
    m_quad.reset();
    m_ubuf.reset();
    m_uboSlots = 0;
    m_targetSize = {};
    m_rhi = nullptr;
    m_imagesDirty = m_doc.has_value();
    m_cacheValid = false;
}

// ---- GPU resources --------------------------------------------------------------

std::unique_ptr<QRhiGraphicsPipeline> SceneRenderer::makePipeline(const char *vert, const char *frag,
                                                                  const QRhiVertexInputLayout &layout,
                                                                  int blend, int depth,
                                                                  QRhiRenderPassDescriptor *rp,
                                                                  QRhiShaderResourceBindings *srb)
{
    std::unique_ptr<QRhiGraphicsPipeline> ps(m_rhi->newGraphicsPipeline());
    if (blend != NoBlend) {
        QRhiGraphicsPipeline::TargetBlend b;
        b.enable = true;
        b.srcColor = b.srcAlpha = blend == Over ? QRhiGraphicsPipeline::One : QRhiGraphicsPipeline::Zero;
        b.dstColor = b.dstAlpha = QRhiGraphicsPipeline::OneMinusSrcAlpha;
        ps->setTargetBlends({b});
    }
    // Marker and chisel strokes keep, per pixel, only their densest
    // fragment (Mischief's self-overlap rule; the CPU reference takes the
    // maximum). Each stroke has its own depth band:
    //   1: depth-only pass, GREATER + write: depth ends up at the max density;
    //   2: colour pass, EQUAL: only the densest fragment draws, and the
    //      stencil (reference = stroke) stops equal ones drawing twice.
    if (depth == 1) {
        ps->setDepthTest(true);
        ps->setDepthWrite(true);
        ps->setDepthOp(QRhiGraphicsPipeline::Greater);
        QRhiGraphicsPipeline::TargetBlend b;
        b.colorWrite = {};
        ps->setTargetBlends({b});
    } else if (depth == 2) {
        ps->setDepthTest(true);
        ps->setDepthWrite(false);
        ps->setDepthOp(QRhiGraphicsPipeline::Equal);
        ps->setStencilTest(true);
        QRhiGraphicsPipeline::StencilOpState s;
        s.failOp = QRhiGraphicsPipeline::Keep;
        s.depthFailOp = QRhiGraphicsPipeline::Keep;
        s.passOp = QRhiGraphicsPipeline::Replace;
        s.compareOp = QRhiGraphicsPipeline::NotEqual;
        ps->setStencilFront(s);
        ps->setStencilBack(s);
    }
    ps->setShaderStages({{QRhiShaderStage::Vertex, loadShader(vert)}, {QRhiShaderStage::Fragment, loadShader(frag)}});
    ps->setVertexInputLayout(layout);
    ps->setShaderResourceBindings(srb);
    ps->setRenderPassDescriptor(rp);
    if (!ps->create())
        qFatal("failed to create pipeline %s/%s", vert, frag);
    return ps;
}

void SceneRenderer::createStaticResources()
{
    m_uboStride = quint32(m_rhi->ubufAligned(sizeof(Uniforms)));
    m_sampler.reset(m_rhi->newSampler(QRhiSampler::Nearest, QRhiSampler::Nearest, QRhiSampler::None,
                                      QRhiSampler::ClampToEdge, QRhiSampler::ClampToEdge));
    m_sampler->create();
    m_linearSampler.reset(m_rhi->newSampler(QRhiSampler::Linear, QRhiSampler::Linear, QRhiSampler::None,
                                            QRhiSampler::ClampToEdge, QRhiSampler::ClampToEdge));
    m_linearSampler->create();
    m_paperSampler.reset(m_rhi->newSampler(QRhiSampler::Linear, QRhiSampler::Linear, QRhiSampler::Linear,
                                           QRhiSampler::Repeat, QRhiSampler::Repeat));
    m_paperSampler->create();
}

void SceneRenderer::uploadImages(QRhiResourceUpdateBatch *u)
{
    m_images.clear();
    m_imageSrbs.clear();
    m_paperTexture.reset();
    m_paperSrb.reset();
    if (!m_doc)
        return;
    const wy::Scene &s = **m_doc;
    auto qimage = [&](size_t i) {
        const auto px = s.image_pixels(i);
        return QImage(px.data(), int(s.image_width(i)), int(s.image_height(i)), QImage::Format_RGBA8888_Premultiplied).copy();
    };
    for (size_t i = 0; i < s.image_count(); ++i) {
        const QSize size(int(s.image_width(i)), int(s.image_height(i)));
        if (size.isEmpty()) {
            m_images.emplace_back();
            continue;
        }
        std::unique_ptr<QRhiTexture> tex(m_rhi->newTexture(QRhiTexture::RGBA8, size));
        tex->create();
        u->uploadTexture(tex.get(), qimage(i));
        m_images.push_back(std::move(tex));
    }
    if (m_paperImage >= 0 && size_t(m_paperImage) < s.image_count()) {
        const QSize size(int(s.image_width(m_paperImage)), int(s.image_height(m_paperImage)));
        m_paperTexture.reset(m_rhi->newTexture(QRhiTexture::RGBA8, size, 1,
                                               QRhiTexture::MipMapped | QRhiTexture::UsedWithGenerateMips));
        m_paperTexture->create();
        u->uploadTexture(m_paperTexture.get(), qimage(size_t(m_paperImage)));
        u->generateMips(m_paperTexture.get());
    }
    makeImageSrbs();
}

void SceneRenderer::makeImageSrbs()
{
    m_imageSrbs.clear();
    m_paperSrb.reset();
    if (!m_ubuf)
        return;
    for (auto &tex : m_images)
        m_imageSrbs.push_back(tex ? textureSrb(tex.get(), m_linearSampler.get()) : nullptr);
    m_paperSrb = m_paperTexture ? textureSrb(m_paperTexture.get(), m_paperSampler.get()) : nullptr;
}

std::unique_ptr<QRhiShaderResourceBindings> SceneRenderer::textureSrb(QRhiTexture *tex, QRhiSampler *sampler)
{
    const auto stages = QRhiShaderResourceBinding::VertexStage | QRhiShaderResourceBinding::FragmentStage;
    std::unique_ptr<QRhiShaderResourceBindings> srb(m_rhi->newShaderResourceBindings());
    srb->setBindings({QRhiShaderResourceBinding::uniformBufferWithDynamicOffset(0, stages, m_ubuf.get(), sizeof(Uniforms)),
                      QRhiShaderResourceBinding::sampledTexture(1, QRhiShaderResourceBinding::FragmentStage, tex, sampler)});
    srb->create();
    return srb;
}

SceneRenderer::LayerTarget SceneRenderer::makeTarget()
{
    LayerTarget t;
    t.texture.reset(m_rhi->newTexture(QRhiTexture::RGBA8, m_targetSize, 1,
                                      QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
    t.texture->create();
    QRhiTextureRenderTargetDescription desc{QRhiColorAttachment(t.texture.get())};
    desc.setDepthStencilBuffer(m_depth.get());
    t.clearTarget.reset(m_rhi->newTextureRenderTarget(desc));
    t.loadTarget.reset(m_rhi->newTextureRenderTarget(desc, QRhiTextureRenderTarget::PreserveColorContents));
    if (!m_layerRp)
        m_layerRp.reset(t.clearTarget->newCompatibleRenderPassDescriptor());
    t.clearTarget->setRenderPassDescriptor(m_layerRp.get());
    t.loadTarget->setRenderPassDescriptor(m_layerRp.get());
    t.clearTarget->create();
    t.loadTarget->create();
    if (m_ubuf) {
        t.srb = textureSrb(t.texture.get(), m_sampler.get());
        t.smoothSrb = textureSrb(t.texture.get(), m_linearSampler.get());
    }
    return t;
}

void SceneRenderer::ensureTargets(QSize size)
{
    if (size != m_targetSize) {
        m_targets.clear();
        m_back.clear();
        m_building = false;
        m_checkpoint.clear();
        m_checkpointHas.clear();
        m_checkpointValid = false;
        m_targetSize = size;
        m_depth.reset(m_rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, size));
        m_depth->create();
        m_scratch = makeTarget();
        m_pasteTargets.clear();
        m_cacheValid = false;
    }
    // Layers are only ever added here; new ones are cleared before use.
    // Only layers that are shown or drawn on get textures.
    const size_t layerCount = std::max<size_t>(m_layers.size(), 1);
    m_targets.resize(std::max(m_targets.size(), layerCount));
    m_checkpoint.resize(m_targets.size());
    m_checkpointHas.resize(m_targets.size(), false);
    for (size_t l = 0; l < m_targets.size(); ++l) {
        if (!needed(l) && !(l == 0 && layerCount == 1))
            continue;
        if (!m_targets[l].texture)
            m_targets[l] = makeTarget();
        if (!m_checkpoint[l]) {
            m_checkpoint[l].reset(m_rhi->newTexture(QRhiTexture::RGBA8, m_targetSize, 1, QRhiTexture::UsedAsTransferSource));
            m_checkpoint[l]->create();
        }
    }
}

void SceneRenderer::ensureUbo(quint32 slotCount)
{
    if (m_ubuf && slotCount <= m_uboSlots)
        return;
    m_uboSlots = std::max({slotCount, m_uboSlots * 2, 256u});
    m_ubuf.reset(m_rhi->newBuffer(QRhiBuffer::Dynamic, QRhiBuffer::UniformBuffer, m_uboSlots * m_uboStride));
    m_ubuf->create();
    rebuildBindings();
}

// Everything that binds the uniform buffer, after it's replaced.
void SceneRenderer::rebuildBindings()
{
    const auto stages = QRhiShaderResourceBinding::VertexStage | QRhiShaderResourceBinding::FragmentStage;
    m_strokeSrb.reset(m_rhi->newShaderResourceBindings());
    m_strokeSrb->setBindings({QRhiShaderResourceBinding::uniformBufferWithDynamicOffset(0, stages, m_ubuf.get(), sizeof(Uniforms))});
    m_strokeSrb->create();
    for (auto *set : {&m_targets, &m_back}) {
        for (auto &t : *set) {
            if (!t.texture)
                continue; // a layer nothing draws on
            t.srb = textureSrb(t.texture.get(), m_sampler.get());
            t.smoothSrb = textureSrb(t.texture.get(), m_linearSampler.get());
        }
    }
    m_scratch.srb = textureSrb(m_scratch.texture.get(), m_sampler.get());
    for (auto &t : m_pasteTargets)
        t.srb = textureSrb(t.texture.get(), m_sampler.get());
    makeImageSrbs();

    for (auto &row : m_strokePipelines)
        for (auto &p : row)
            p.reset();
    for (auto &p : m_maxPipelines)
        p.reset();
    m_compositePipeline.reset();
    m_movedPipeline.reset();
    m_paperPipeline.reset();
    m_compositeRp = nullptr;

    const char *names[3][2] = {{"marker.vert", "marker.frag"}, {"pencil.vert", "pencil.frag"}, {"chisel.vert", "chisel.frag"}};
    const QRhiVertexInputLayout *layouts[3] = {&markerLayout, &pencilLayout, &chiselLayout};
    for (int brush = 0; brush < 3; ++brush)
        for (int eraser = 0; eraser < 2; ++eraser)
            m_strokePipelines[brush][eraser] = makePipeline(names[brush][0], names[brush][1], *layouts[brush],
                                                            eraser ? Erase : Over, brush != kPencil ? 2 : 0,
                                                            m_layerRp.get(), m_strokeSrb.get());
    for (int brush : {kMarker, kChisel})
        m_maxPipelines[brush] = makePipeline(names[brush][0], names[brush][1], *layouts[brush], NoBlend, 1,
                                             m_layerRp.get(), m_strokeSrb.get());
    m_fillPipeline = makePipeline("fill.vert", "fill.frag", pointLayout, NoBlend, 0, m_layerRp.get(), m_strokeSrb.get());
    m_mergePipeline = makePipeline("quad.vert", "copy.frag", pointLayout, Over, 0, m_layerRp.get(), m_scratch.srb.get());
    m_pastePipeline = makePipeline("fill.vert", "copy.frag", pointLayout, Over, 0, m_layerRp.get(), m_scratch.srb.get());
    m_imagePipeline = makePipeline("image.vert", "image.frag", pointLayout, Over, 0, m_layerRp.get(), m_scratch.srb.get());
    m_movedLayerPipeline = makePipeline("layer.vert", "layer.frag", pointLayout, NoBlend, 0, m_layerRp.get(),
                                        m_scratch.srb.get());
}

void SceneRenderer::ensureCompositePipeline(QRhiRenderPassDescriptor *rp)
{
    if (m_compositePipeline && m_compositeRp && m_compositeRp->isCompatible(rp))
        return;
    m_compositePipeline = makePipeline("quad.vert", "copy.frag", pointLayout, Over, 0, rp, m_scratch.srb.get());
    m_paperPipeline = makePipeline("quad.vert", "paper.frag", pointLayout, NoBlend, 0, rp, m_scratch.srb.get());
    m_movedPipeline = makePipeline("layer.vert", "layer.frag", pointLayout, Over, 0, rp, m_scratch.srb.get());
    m_compositeRp = rp;
}

size_t SceneRenderer::adaptFrameBudget(size_t budget, qint64 frameNs, size_t max)
{
    constexpr size_t kMin = 20'000; // a few strokes
    constexpr qint64 kSlow = 24'000'000, kFast = 18'000'000;
    if (frameNs > kSlow)
        budget = size_t(double(budget) * std::max(0.25, double(kSlow) / double(frameNs) * 0.8));
    else if (frameNs < kFast)
        budget = budget + budget / 8;
    return std::clamp(budget, kMin, max);
}

size_t SceneRenderer::collect(size_t from, const Affine2 &view, QSize size, size_t budget, std::vector<Item> &out) const
{
    const size_t layerCount = std::max<size_t>(m_layers.size(), 1);
    size_t cost = 0;
    size_t i = from;
    for (; i < shownOps() && (budget == 0 || cost < budget); ++i) {
        const wy::Op &op = m_ops[i];
        const uint32_t layer = std::min<uint32_t>(op.layer, uint32_t(layerCount - 1));
        const Affine2 layerXf = layer < m_layers.size() ? view * Affine2::from(m_layers[layer].matrix) : view;
        if (m_culling && !onScreen(op, layerXf * Affine2::from(op.geom_to_layer), size))
            continue;
        out.push_back({&op, i, 0});
        cost += opCost(op);
    }
    return i;
}

// ---- Frame --------------------------------------------------------------------

void SceneRenderer::render(QRhi *rhi, QRhiCommandBuffer *cb, QRhiRenderTarget *target, const Affine2 &canvasToOutput,
                           QRhiReadbackResult *readback, QRhiTexture *readTexture)
{
    attach(rhi);
    if (m_loadDocGeometry && m_doc) {
        // One-shot scene (export, benchmark): its ops and geometry.
        auto doc = std::move(*m_doc);
        m_doc.reset();
        setDocument(std::move(doc));
        const wy::Scene &s = **m_doc;
        syncOps(0, s.ops());
        syncGeometry(0, s.marker_vertices(), 0);
        syncGeometry(1, s.chisel_vertices(), 0);
        syncGeometry(2, s.pencil_vertices(), 0);
        syncGeometry(3, s.fill_vertices(), 0);
        m_loadDocGeometry = false;
    }
    const QSize size = target->pixelSize();
    QRhiResourceUpdateBatch *u = batch();
    m_pending = nullptr;
    if (!m_quad) {
        static const float quad[] = {-1, -1, 1, -1, 1, 1, -1, -1, 1, 1, -1, 1};
        m_quad.reset(rhi->newBuffer(QRhiBuffer::Immutable, QRhiBuffer::VertexBuffer, sizeof(quad)));
        m_quad->create();
        u->uploadStaticBuffer(m_quad.get(), quad);
        static const float unit[] = {0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1};
        m_unitQuad.reset(rhi->newBuffer(QRhiBuffer::Immutable, QRhiBuffer::VertexBuffer, sizeof(unit)));
        m_unitQuad->create();
        u->uploadStaticBuffer(m_unitQuad.get(), unit);
    }
    for (Geometry &g : m_geometry) {
        if (!g.buffer) { // nothing synced yet: a small placeholder to bind
            g.capacity = 1 << 10;
            g.buffer.reset(rhi->newBuffer(QRhiBuffer::Static, QRhiBuffer::VertexBuffer, quint32(g.capacity * sizeof(float))));
            g.buffer->create();
        }
    }
    if (m_imagesDirty) {
        uploadImages(u);
        m_imagesDirty = false;
    }
    if (m_liveDirty && m_live) {
        const wy::Scene &s = **m_live;
        m_liveMarker = staticBuffer(rhi, u, s.marker_vertices());
        m_liveChisel = staticBuffer(rhi, u, s.chisel_vertices());
        m_livePencil = staticBuffer(rhi, u, s.pencil_vertices());
        m_liveDirty = false;
    }
    ensureTargets(size);
    const size_t layerCount = m_targets.size();
    const size_t opCount = shownOps();

    // What to draw this frame, into which layers:
    //  - Incremental: the view is the cached one; ops added since the last
    //    frame (or since the checkpoint, after an undo), into m_targets.
    //  - Full: everything, into m_targets.
    //  - Build: a chunk of a redraw for m_buildView, into m_back, while
    //    m_targets (at m_cacheView) is shown moved to the new view.
    enum class Mode { Incremental, Full, Build };
    std::vector<Item> list;
    Mode mode = Mode::Full;
    bool freshBuild = false;
    size_t from = 0, stop = opCount;
    if (m_cacheValid && m_cacheView == canvasToOutput) {
        mode = Mode::Incremental;
        m_building = false;
    } else if (m_cacheValid && m_frameBudget) {
        if (!m_building) {
            // A new redraw. If it all fits in one frame, it's a full one.
            const size_t end = collect(0, canvasToOutput, size, m_frameBudget, list);
            if (end < opCount) {
                freshBuild = true;
                m_building = true;
                m_buildView = canvasToOutput;
                m_buildNext = 0;
                m_buildPasteDepth = 0;
                m_buildCheckpoint = false;
                m_checkpointValid = false;
                mode = Mode::Build;
                stop = end;
            } else {
                mode = Mode::Full;
                list.clear();
            }
        } else {
            mode = Mode::Build;
            from = m_buildNext;
            stop = collect(from, m_buildView, size, m_frameBudget, list);
        }
    }
    if (mode == Mode::Full) {
        m_building = false;
        m_checkpointValid = false;
        collect(0, canvasToOutput, size, 0, list);
    }
    const bool restore = mode == Mode::Incremental && m_restoreCheckpoint && m_checkpointValid;
    m_restoreCheckpoint = false;
    if (mode == Mode::Incremental) {
        from = restore ? m_checkpointOps : std::min(m_drawnOps, opCount);
        collect(from, canvasToOutput, size, 0, list);
        if (!m_back.empty())
            m_back.clear(); // the view has settled
    }
    // The live stroke is drawn at this frame's view, even while a redraw
    // is in progress: then on the shown image of its layer, moved to this
    // view (see below), so putting the pen down never waits for the redraw.
    for (const wy::Op &op : m_liveOps)
        list.push_back({&op, SIZE_MAX, 1});
    const Affine2 drawView = mode == Mode::Build ? m_buildView : canvasToOutput;
    std::vector<LayerTarget> &layers = mode == Mode::Build ? m_back : m_targets;
    if (mode == Mode::Build) {
        m_back.resize(m_targets.size());
        for (size_t l = 0; l < m_targets.size(); ++l)
            if (m_targets[l].texture && !m_back[l].texture)
                m_back[l] = makeTarget();
        if (freshBuild)
            for (LayerTarget &t : m_back)
                t.cleared = false;
    }

    // Where to take the next checkpoint: 64 ops before the end after a
    // redraw; otherwise once it's 128 ops behind.
    constexpr size_t kCheckpointLag = 64;
    size_t checkpointAt = SIZE_MAX;
    if (mode == Mode::Build ? !m_buildCheckpoint : !m_checkpointValid)
        checkpointAt = opCount > kCheckpointLag ? opCount - kCheckpointLag : 0;
    else if (mode != Mode::Build && opCount >= m_checkpointOps + 2 * kCheckpointLag)
        checkpointAt = opCount - kCheckpointLag;
    if (checkpointAt < opCount)
        checkpointAt = m_groupStart[checkpointAt]; // not inside a paste
    checkpointAt = std::max(checkpointAt, from);
    auto checkpointTaken = [&] {
        return mode == Mode::Build ? m_buildCheckpoint : m_checkpointValid && m_checkpointOps == checkpointAt;
    };

    ensureUbo(quint32(list.size() + layerCount + 2));
    ensureCompositePipeline(target->renderPassDescriptor());

    const QMatrix4x4 projection = [&] {
        QMatrix4x4 m = rhi->clipSpaceCorrMatrix();
        m.ortho(0, float(size.width()), 0, float(size.height()), -1, 1);
        return m;
    }();
    auto layerXf = [&](uint32_t layer, const Affine2 &view) {
        const uint32_t i = std::min<uint32_t>(layer, uint32_t(layerCount - 1));
        return i < m_layers.size() ? view * Affine2::from(m_layers[i].matrix) : view;
    };
    QRhiBuffer *markerBuf[2] = {m_geometry[0].buffer.get(), m_liveMarker.get()};
    QRhiBuffer *chiselBuf[2] = {m_geometry[1].buffer.get(), m_liveChisel.get()};
    QRhiBuffer *pencilBuf[2] = {m_geometry[2].buffer.get(), m_livePencil.get()};

    // The view the shown layers were drawn for: while a redraw is in
    // progress, the last complete one's, moved to this view.
    const Affine2 shownView = mode == Mode::Build && stop < opCount ? m_cacheView : drawView;
    const bool moved = !(shownView == canvasToOutput);
    const Affine2 move = canvasToOutput * shownView.inverse();

    // Uniform slots: one per op drawn this frame, assigning depth bands per
    // pass (a new pass starts on a layer change, a merge, the switch to the
    // live stroke, or every kMaxBands); then one per layer for compositing,
    // then the paper, then the live stroke's layer moved to this view
    // (while a redraw is in progress). The draw loop below starts a pass
    // wherever `passStart` says, and also wherever it has to end one (for a
    // checkpoint): bands only rise within a pass, so a later stroke is never
    // under an earlier one.
    const size_t slotCount = list.size() + layerCount + 2;
    std::vector<char> ubo(slotCount * m_uboStride, 0);
    std::vector<int> bands(list.size());
    std::vector<bool> passStart(list.size());
    {
        int64_t passKey = -1;
        int band = 0;
        int64_t depth = mode == Mode::Build ? int64_t(m_buildPasteDepth) : 0; // as the draw loop's
        for (size_t i = 0; i < list.size(); ++i) {
            const wy::Op &op = *list[i].op;
            depth += op.kind == 4 ? 1 : op.kind == 5 ? -1 : 0;
            const bool own = op.kind == 2 || op.kind == 4 || op.kind == 5; // own pass
            const int64_t key = own ? -1 : passKeyOf(op.layer, depth, list[i].source);
            Uniforms un{};
            if (own || key != passKey || band >= kMaxBands) {
                passKey = key;
                band = 0;
                passStart[i] = true;
            }
            bands[i] = band;
            const Affine2 toOut = layerXf(op.layer, list[i].source == 1 ? canvasToOutput : drawView)
                                  * Affine2::from(op.geom_to_layer);
            std::memcpy(un.mvp, (projection * toOut.toMatrix()).constData(), sizeof(un.mvp));
            std::memcpy(un.toOut, toOut.toMatrix().constData(), sizeof(un.toOut));
            const float c[4] = {op.color.r, op.color.g, op.color.b, op.color.a};
            std::memcpy(un.color, c, sizeof c);
            un.pen[0] = op.size;
            un.pen[1] = op.size_ratio;
            un.pen[2] = op.opacity_ratio;
            un.pen[3] = op.noise;
            un.misc[0] = float(toOut.uniformScale());
            un.misc[1] = float(band) * kBandStep;
            un.misc[2] = op.strong ? 1.0f : 0.0f;
            un.misc[3] = op.nib_scale;
            un.clip[0] = op.clip.r;
            un.clip[1] = op.clip.g;
            un.clip[2] = op.clip.b;
            un.clip[3] = op.clip.a;
            un.flags[0] = op.has_clip ? 1.0f : 0.0f;
            un.flags[1] = kAaPadPx;
            un.flags[2] = op.kind == 2 ? op.opacity_src : 1.0f;
            if (op.kind == 0 && op.brush != kPencil)
                ++band;
            std::memcpy(ubo.data() + i * m_uboStride, &un, sizeof un);
        }
        // Compositing; the mvp places a moved layer (unit square = texture).
        const Affine2 texToOut = move * Affine2{double(size.width()), 0, 0, double(size.height()), 0, 0};
        for (size_t l = 0; l < layerCount; ++l) {
            Uniforms un{};
            const Affine2 xf = int(l) == m_previewLayer ? m_previewXf * texToOut : texToOut;
            std::memcpy(un.mvp, (projection * xf.toMatrix()).constData(), sizeof(un.mvp));
            un.misc[2] = rhi->isYUpInFramebuffer() ? 1.0f : 0.0f;
            un.flags[2] = l < m_layers.size() ? m_layers[l].opacity : 1.0f;
            std::memcpy(ubo.data() + (list.size() + l) * m_uboStride, &un, sizeof un);
        }
        Uniforms paper{};
        paper.color[0] = m_paper.r;
        paper.color[1] = m_paper.g;
        paper.color[2] = m_paper.b;
        paper.color[3] = 1.0f;
        paper.misc[0] = float(size.width());
        paper.misc[1] = float(size.height());
        paper.misc[2] = rhi->isYUpInFramebuffer() ? 1.0f : 0.0f;
        const size_t passCount = std::min<size_t>(m_paperPasses.size() / 2, 8);
        std::copy_n(m_paperPasses.begin(), passCount * 2, paper.paper);
        paper.paperInfo[0] = float(passCount);
        paper.paperInfo[1] = m_paperStrength;
        if (m_paperTexture) {
            paper.paperInfo[2] = float(m_paperTexture->pixelSize().width());
            paper.paperInfo[3] = float(m_paperTexture->pixelSize().height());
        }
        std::memcpy(ubo.data() + (list.size() + layerCount) * m_uboStride, &paper, sizeof paper);
        Uniforms movedLayer{};
        std::memcpy(movedLayer.mvp, (projection * texToOut.toMatrix()).constData(), sizeof(movedLayer.mvp));
        movedLayer.misc[2] = rhi->isYUpInFramebuffer() ? 1.0f : 0.0f;
        movedLayer.flags[2] = 1.0f;
        std::memcpy(ubo.data() + (list.size() + layerCount + 1) * m_uboStride, &movedLayer, sizeof movedLayer);
    }
    u->updateDynamicBuffer(m_ubuf.get(), 0, quint32(ubo.size()), ubo.data());
    cb->resourceUpdate(u);

    const QRhiViewport viewport(0, 0, float(size.width()), float(size.height()));
    LayerTarget *passTarget = nullptr;
    int64_t passKey = -1;
    auto endPass = [&] {
        if (passTarget)
            cb->endPass();
        passTarget = nullptr;
        passKey = -1;
    };
    auto clearLayer = [&](LayerTarget &t) {
        if (!t.texture)
            return; // a layer nothing draws on
        cb->beginPass(t.clearTarget.get(), Qt::transparent, {0.0f, 0});
        cb->endPass();
        t.cleared = true;
    };
    auto beginPass = [&](LayerTarget &t, int64_t key) {
        cb->beginPass(t.loadTarget.get(), Qt::transparent, {0.0f, 0});
        cb->setViewport(viewport);
        passTarget = &t;
        passKey = key;
    };

    if (mode == Mode::Full) {
        for (LayerTarget &t : layers)
            clearLayer(t);
    } else if (restore) {
        // Undo: back to the checkpoint (layers added since were empty).
        QRhiResourceUpdateBatch *copy = rhi->nextResourceUpdateBatch();
        for (size_t l = 0; l < layers.size(); ++l)
            if (l < m_checkpointCount && m_checkpointHas[l] && layers[l].texture)
                copy->copyTexture(layers[l].texture.get(), m_checkpoint[l].get());
        cb->resourceUpdate(copy);
        for (size_t l = 0; l < layers.size(); ++l)
            if (l >= m_checkpointCount || !m_checkpointHas[l])
                clearLayer(layers[l]); // empty then
    } else {
        for (LayerTarget &t : layers)
            if (!t.cleared)
                clearLayer(t); // new, or a fresh build
    }
    if (mode == Mode::Build)
        for (LayerTarget &t : m_targets)
            if (!t.cleared)
                clearLayer(t); // added while showing these

    // The live stroke goes on a copy of its layer, so the cache keeps only
    // finished strokes.
    const uint32_t liveLayer = m_liveOps.empty() ? 0 : std::min<uint32_t>(m_liveOps[0].layer, uint32_t(layerCount - 1));
    bool liveCopied = false;
    // Pastes open at this point (a redraw spread over frames may stop
    // inside one; its scratch layers keep their contents until it resumes).
    size_t pasteDepth = mode == Mode::Build ? m_buildPasteDepth : 0;

    auto takeCheckpoint = [&](size_t opIndex) {
        endPass();
        QRhiResourceUpdateBatch *copy = rhi->nextResourceUpdateBatch();
        for (size_t l = 0; l < layers.size(); ++l) {
            m_checkpointHas[l] = layers[l].texture != nullptr;
            if (m_checkpointHas[l])
                copy->copyTexture(m_checkpoint[l].get(), layers[l].texture.get());
        }
        cb->resourceUpdate(copy);
        m_checkpointOps = opIndex;
        m_checkpointCount = layers.size();
        if (mode == Mode::Build)
            m_buildCheckpoint = true; // valid once the build completes
        else
            m_checkpointValid = true;
    };

    for (size_t i = 0; i < list.size(); ++i) {
        const wy::Op &op = *list[i].op;
        const int source = list[i].source;
        const uint32_t layer = std::min<uint32_t>(op.layer, uint32_t(layerCount - 1));
        const QRhiCommandBuffer::DynamicOffset ofs(0, quint32(i) * m_uboStride);
        // Checkpoint before the first op at or after checkpointAt (ops
        // that are off screen aren't in the list).
        // (In a redraw, only once every document op is drawn.)
        const bool docDrawn = mode != Mode::Build || stop == opCount;
        if (checkpointAt < stop && !checkpointTaken() && ((source == 1 && docDrawn) || list[i].index >= checkpointAt))
            takeCheckpoint(checkpointAt);
        if (source == 1 && docDrawn && checkpointAt == opCount && !checkpointTaken())
            takeCheckpoint(checkpointAt);
        if (source == 1 && !liveCopied) {
            endPass();
            if (mode == Mode::Build) {
                // Its layer as shown this frame (the last complete redraw,
                // or this one if it just completed), moved to this view.
                LayerTarget &shown = (stop < opCount ? m_targets : layers)[liveLayer];
                cb->beginPass(m_scratch.clearTarget.get(), Qt::transparent, {0.0f, 0});
                if (shown.texture) {
                    const QRhiCommandBuffer::DynamicOffset movedOfs(0, quint32(list.size() + layerCount + 1) * m_uboStride);
                    cb->setViewport(viewport);
                    cb->setGraphicsPipeline(m_movedLayerPipeline.get());
                    cb->setShaderResources(shown.smoothSrb.get(), 1, &movedOfs);
                    const QRhiCommandBuffer::VertexInput unit(m_unitQuad.get(), 0);
                    cb->setVertexInput(0, 1, &unit);
                    cb->draw(6);
                }
                cb->endPass();
            } else {
                QRhiResourceUpdateBatch *copy = rhi->nextResourceUpdateBatch();
                copy->copyTexture(m_scratch.texture.get(), layers[liveLayer].texture.get());
                cb->resourceUpdate(copy);
            }
            liveCopied = true;
        }
        if (op.kind == 4) { // a paste begins: draw into an empty scratch layer
            endPass();
            if (m_pasteTargets.size() <= pasteDepth)
                m_pasteTargets.push_back(makeTarget());
            clearLayer(m_pasteTargets[pasteDepth]);
            ++pasteDepth;
            continue;
        }
        // Where this op draws: the innermost paste's scratch, the live
        // stroke's copy of its layer, or the layer.
        auto targetAt = [&](size_t depth) -> LayerTarget & {
            return depth > 0 ? m_pasteTargets[depth - 1] : source == 1 ? m_scratch : layers[layer];
        };
        if (op.kind == 5) { // a paste ends: composite its scratch inside the quad
            endPass();
            if (pasteDepth == 0)
                continue; // unmatched (shouldn't happen)
            --pasteDepth;
            beginPass(targetAt(pasteDepth), -1);
            cb->setGraphicsPipeline(m_pastePipeline.get());
            cb->setShaderResources(m_pasteTargets[pasteDepth].srb.get(), 1, &ofs);
            const QRhiCommandBuffer::VertexInput vin(m_geometry[3].buffer.get(), 0);
            cb->setVertexInput(0, 1, &vin);
            cb->draw(op.count, 1, op.first, 0);
            endPass();
            continue;
        }
        LayerTarget &dest = targetAt(pasteDepth);
        if (!dest.texture)
            continue; // (only if an op's layer is out of range)
        if (op.kind == 2) { // merge `from` into `layer`, then empty `from`
            const uint32_t fromLayer = std::min<uint32_t>(op.from, uint32_t(layerCount - 1));
            endPass();
            if (fromLayer != layer && layers[fromLayer].texture) {
                beginPass(layers[layer], -1);
                cb->setGraphicsPipeline(m_mergePipeline.get());
                cb->setShaderResources(layers[fromLayer].srb.get(), 1, &ofs);
                const QRhiCommandBuffer::VertexInput vin(m_quad.get(), 0);
                cb->setVertexInput(0, 1, &vin);
                cb->draw(6);
                endPass();
                clearLayer(layers[fromLayer]);
            }
            continue;
        }
        const int64_t key = passKeyOf(layer, int64_t(pasteDepth), source);
        if (key != passKey || passStart[i]) {
            endPass();
            beginPass(dest, key);
        }
        if (op.kind == 3) { // placed image
            if (op.from < m_imageSrbs.size() && m_imageSrbs[op.from]) {
                cb->setGraphicsPipeline(m_imagePipeline.get());
                cb->setShaderResources(m_imageSrbs[op.from].get(), 1, &ofs);
                const QRhiCommandBuffer::VertexInput vin(m_unitQuad.get(), 0);
                cb->setVertexInput(0, 1, &vin);
                cb->draw(6);
            }
            continue;
        }
        if (op.kind == 1) { // clear (cut)
            cb->setGraphicsPipeline(m_fillPipeline.get());
            cb->setShaderResources(m_strokeSrb.get(), 1, &ofs);
            const QRhiCommandBuffer::VertexInput vin(m_geometry[3].buffer.get(), 0);
            cb->setVertexInput(0, 1, &vin);
            cb->draw(op.count, 1, op.first, 0);
            continue;
        }
        const int brush = std::clamp<int>(op.brush, 0, 2);
        QRhiBuffer *vbuf = brush == kMarker ? markerBuf[source] : brush == kPencil ? pencilBuf[source] : chiselBuf[source];
        if (op.count == 0)
            continue; // a pencil stroke with no stamps
        // Instance i reads point (or stamp) first + i; segments also read
        // the next point through the second binding.
        const quint32 stride = brush == kPencil ? 16 : 12;
        const QRhiCommandBuffer::VertexInput vin[2] = {{vbuf, op.first * stride}, {vbuf, (op.first + 1) * stride}};
        const int bindings = brush == kPencil ? 1 : 2;
        if (brush != kPencil) {
            cb->setGraphicsPipeline(m_maxPipelines[brush].get());
            cb->setShaderResources(m_strokeSrb.get(), 1, &ofs);
            cb->setVertexInput(0, bindings, vin);
            cb->draw(6, op.count);
            cb->setStencilRef(quint32(bands[i] + 1));
        }
        cb->setGraphicsPipeline(m_strokePipelines[brush][op.eraser ? 1 : 0].get());
        cb->setShaderResources(m_strokeSrb.get(), 1, &ofs);
        cb->setVertexInput(0, bindings, vin);
        cb->draw(6, op.count);
    }
    endPass();
    if (checkpointAt <= stop && stop == opCount && !checkpointTaken())
        takeCheckpoint(checkpointAt); // no op at or after it was on screen

    if (mode == Mode::Build) {
        m_buildNext = stop;
        m_buildPasteDepth = pasteDepth;
        if (stop == opCount) { // done: show it
            std::swap(m_targets, m_back);
            m_cacheView = m_buildView;
            m_drawnOps = opCount;
            m_cacheValid = true;
            m_checkpointValid = m_buildCheckpoint;
            m_building = false;
        }
    } else {
        m_drawnOps = opCount;
        m_cacheValid = true;
        m_cacheView = canvasToOutput;
    }
    m_redrawing = !(m_cacheView == canvasToOutput);

    // Composite: paper colour, then visible layers bottom to top.
    const QColor paper = QColor::fromRgbF(m_paper.r, m_paper.g, m_paper.b);
    cb->beginPass(target, paper, {1.0f, 0});
    cb->setViewport(viewport);
    const QRhiCommandBuffer::VertexInput vin(m_quad.get(), 0);
    if (m_paperSrb) {
        const QRhiCommandBuffer::DynamicOffset ofs(0, quint32(list.size() + layerCount) * m_uboStride);
        cb->setGraphicsPipeline(m_paperPipeline.get());
        cb->setShaderResources(m_paperSrb.get(), 1, &ofs);
        cb->setVertexInput(0, 1, &vin);
        cb->draw(6);
    }
    const QRhiCommandBuffer::VertexInput unitVin(m_unitQuad.get(), 0);
    for (uint32_t layer : m_order) {
        if (layer >= layerCount || (layer < m_layers.size() && !m_layers[layer].visible) || !m_targets[layer].texture)
            continue;
        const QRhiCommandBuffer::DynamicOffset ofs(0, quint32(list.size() + layer) * m_uboStride);
        const bool live = liveCopied && layer == liveLayer;
        LayerTarget &src = live ? m_scratch : m_targets[layer];
        // The live stroke's copy of its layer is already at this view.
        const bool shift = (moved && !live) || int(layer) == m_previewLayer;
        cb->setGraphicsPipeline(shift ? m_movedPipeline.get() : m_compositePipeline.get());
        cb->setShaderResources(shift ? src.smoothSrb.get() : src.srb.get(), 1, &ofs);
        cb->setVertexInput(0, 1, shift ? &unitVin : &vin);
        cb->draw(6);
    }
    QRhiResourceUpdateBatch *done = nullptr;
    if (readback && readTexture) {
        done = rhi->nextResourceUpdateBatch();
        done->readBackTexture(QRhiReadbackDescription(readTexture), readback);
    }
    cb->endPass(done);
}
