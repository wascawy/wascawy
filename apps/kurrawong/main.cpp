// Kurrawong: a Mischief-compatible drawing app.
//
//   kurrawong [file.art]
//   kurrawong --export file.art out.png WIDTHxHEIGHT
//
// --export renders the document's saved view headlessly, for comparing the
// GPU renderer with Mischief's own exports.

#include <QGuiApplication>
#include <QImage>
#include <QOffscreenSurface>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QUrl>
#include <rhi/qrhi.h>

#include <cstdio>
#include <memory>

#include "macpen.h"
#include "scenerenderer.h"

namespace {

int exportImage(const QString &artPath, const QString &pngPath, QSize size)
{
    rust::Box<kw::Scene> scene = [&] {
        try {
            return kw::open_scene(artPath.toStdString());
        } catch (const rust::Error &e) {
            std::fprintf(stderr, "%s\n", e.what());
            std::exit(1);
        }
    }();
    for (const auto &w : scene->warnings())
        std::fprintf(stderr, "note: %s\n", std::string(w).c_str());

    std::unique_ptr<QRhi> rhi;
#if defined(Q_OS_MACOS) || defined(Q_OS_IOS)
    QRhiMetalInitParams params;
    rhi.reset(QRhi::create(QRhi::Metal, &params));
#else
    QRhiGles2InitParams params;
    std::unique_ptr<QOffscreenSurface> surface(QRhiGles2InitParams::newFallbackSurface());
    params.fallbackSurface = surface.get();
    rhi.reset(QRhi::create(QRhi::OpenGLES2, &params));
#endif
    if (!rhi) {
        std::fprintf(stderr, "couldn't create a GPU context\n");
        return 1;
    }

    std::unique_ptr<QRhiTexture> tex(rhi->newTexture(QRhiTexture::RGBA8, size, 1,
                                                     QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
    tex->create();
    std::unique_ptr<QRhiRenderBuffer> ds(rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, size));
    ds->create();
    QRhiTextureRenderTargetDescription desc{QRhiColorAttachment(tex.get())};
    desc.setDepthStencilBuffer(ds.get());
    std::unique_ptr<QRhiTextureRenderTarget> rt(rhi->newTextureRenderTarget(desc));
    std::unique_ptr<QRhiRenderPassDescriptor> rp(rt->newCompatibleRenderPassDescriptor());
    rt->setRenderPassDescriptor(rp.get());
    rt->create();

    SceneRenderer renderer;
    renderer.setScene(std::move(scene));
    QRhiReadbackResult result;
    QRhiCommandBuffer *cb = nullptr;
    rhi->beginOffscreenFrame(&cb);
    renderer.render(rhi.get(), cb, rt.get(), renderer.savedView(), &result, tex.get());
    rhi->endOffscreenFrame();
    renderer.releaseResources();

    QImage img(reinterpret_cast<const uchar *>(result.data.constData()), result.pixelSize.width(),
               result.pixelSize.height(), QImage::Format_RGBA8888_Premultiplied);
    img = img.copy();
    if (rhi->isYUpInFramebuffer())
        img.flip(Qt::Vertical);
    if (!img.save(pngPath)) {
        std::fprintf(stderr, "couldn't write %s\n", qPrintable(pngPath));
        return 1;
    }
    std::printf("wrote %s (%dx%d, %s)\n", qPrintable(pngPath), size.width(), size.height(), rhi->backendName());
    return 0;
}

} // namespace

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    const QStringList args = app.arguments();

    if (args.size() >= 5 && args[1] == QLatin1String("--export")) {
        const QStringList wh = args[4].split(QLatin1Char('x'));
        const QSize size(wh.value(0).toInt(), wh.value(1).toInt());
        if (size.isEmpty()) {
            std::fprintf(stderr, "size must be WIDTHxHEIGHT\n");
            return 2;
        }
        return exportImage(args[2], args[3], size);
    }

    // Deliver every tablet sample, and read native pen pressure on macOS.
    QCoreApplication::setAttribute(Qt::AA_CompressTabletEvents, false);
    macPenInstall();
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(
        QStringLiteral("initialFile"),
        args.size() >= 2 ? QUrl::fromLocalFile(args[1]) : QUrl());
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.loadFromModule("Kurrawong", "Main");
    return app.exec();
}
