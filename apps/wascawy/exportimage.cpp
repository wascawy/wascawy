// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "exportimage.h"

#include <QCoreApplication>
#include <QOffscreenSurface>
#include <rhi/qrhi.h>

#include <memory>

std::unique_ptr<QRhi> createOffscreenRhi(std::unique_ptr<QOffscreenSurface> *surface)
{
#if defined(Q_OS_MACOS) || defined(Q_OS_IOS)
    Q_UNUSED(surface);
    QRhiMetalInitParams params;
    return std::unique_ptr<QRhi>(QRhi::create(QRhi::Metal, &params));
#elif defined(Q_OS_WIN)
    Q_UNUSED(surface);
    QRhiD3D11InitParams params;
    return std::unique_ptr<QRhi>(QRhi::create(QRhi::D3D11, &params));
#else
    QRhiGles2InitParams params;
    surface->reset(QRhiGles2InitParams::newFallbackSurface());
    params.fallbackSurface = surface->get();
    return std::unique_ptr<QRhi>(QRhi::create(QRhi::OpenGLES2, &params));
#endif
}

QImage renderSceneImage(rust::Box<wy::Scene> scene, const Affine2 *canvasToOutput, QSize size, QString *error)
{
    // The surface must outlive the QRhi: the OpenGL backend makes it
    // current while tearing down, so it's declared first.
    std::unique_ptr<QOffscreenSurface> surface;
    std::unique_ptr<QRhi> rhi;
    rhi = createOffscreenRhi(&surface);
    if (!rhi) {
        *error = QCoreApplication::translate("ExportImage", "Couldn't create a GPU context");
        return {};
    }
    const int maxSize = rhi->resourceLimit(QRhi::TextureSizeMax);
    if (size.isEmpty() || size.width() > maxSize || size.height() > maxSize) {
        *error = QCoreApplication::translate("ExportImage", "The image can be at most %1 × %1 pixels").arg(maxSize);
        return {};
    }

    std::unique_ptr<QRhiTexture> tex(rhi->newTexture(QRhiTexture::RGBA8, size, 1,
                                                     QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
    std::unique_ptr<QRhiRenderBuffer> ds(rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, size));
    if (!tex->create() || !ds->create()) {
        *error = QCoreApplication::translate("ExportImage", "Not enough GPU memory for a %1 × %2 image").arg(size.width()).arg(size.height());
        return {};
    }
    QRhiTextureRenderTargetDescription desc{QRhiColorAttachment(tex.get())};
    desc.setDepthStencilBuffer(ds.get());
    std::unique_ptr<QRhiTextureRenderTarget> rt(rhi->newTextureRenderTarget(desc));
    std::unique_ptr<QRhiRenderPassDescriptor> rp(rt->newCompatibleRenderPassDescriptor());
    rt->setRenderPassDescriptor(rp.get());
    rt->create();

    SceneRenderer renderer;
    renderer.setScene(std::move(scene));
    const Affine2 view = canvasToOutput ? *canvasToOutput : renderer.savedView();
    QRhiReadbackResult result;
    QRhiCommandBuffer *cb = nullptr;
    rhi->beginOffscreenFrame(&cb);
    renderer.render(rhi.get(), cb, rt.get(), view, &result, tex.get());
    rhi->endOffscreenFrame();
    renderer.releaseResources();

    QImage img(reinterpret_cast<const uchar *>(result.data.constData()), result.pixelSize.width(),
               result.pixelSize.height(), QImage::Format_RGBA8888_Premultiplied);
    img = img.copy();
    if (rhi->isYUpInFramebuffer())
        img.flip(Qt::Vertical);
    return img;
}
