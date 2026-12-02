// Kurrawong: a Mischief-compatible drawing app.
//
//   kurrawong [file.art]
//   kurrawong --export file.art out.png WIDTHxHEIGHT
//   kurrawong --screenshot out.png [file.art]
//   kurrawong --benchmark file.art [WIDTHxHEIGHT] [FRAMES]
//   KURRAWONG_QML_DIR=apps/kurrawong kurrawong   (dev: live-reload panels)
//
// --export renders the document's saved view headlessly, for comparing the
// GPU renderer with Mischief's own exports. --screenshot saves an image of
// the window shortly after start-up, for checking the UI.

#include <QDir>
#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QImage>
#include <QOffscreenSurface>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickWindow>
#include <QTimer>
#include <QUrl>
#include <rhi/qrhi.h>

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <memory>

#include "brushpreview.h"
#include "devreload.h"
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

// Times the GPU side headlessly: uploading the scene, then full redraws
// while panning (each frame re-renders every stroke, as the canvas does).
int benchmark(const QString &artPath, QSize size, int frames)
{
    using Clock = std::chrono::steady_clock;
    auto ms = [](Clock::duration d) { return std::chrono::duration<double, std::milli>(d).count(); };
    auto t0 = Clock::now();
    rust::Box<kw::Scene> scene = [&] {
        try {
            return kw::open_scene(artPath.toStdString());
        } catch (const rust::Error &e) {
            std::fprintf(stderr, "%s\n", e.what());
            std::exit(1);
        }
    }();
    const double open = ms(Clock::now() - t0);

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
    std::unique_ptr<QRhiTexture> tex(rhi->newTexture(QRhiTexture::RGBA8, size, 1, QRhiTexture::RenderTarget));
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
    const Affine2 view = renderer.savedView();
    auto frame = [&](const Affine2 &v) {
        QRhiCommandBuffer *cb = nullptr;
        rhi->beginOffscreenFrame(&cb);
        renderer.render(rhi.get(), cb, rt.get(), v);
        rhi->endOffscreenFrame(); // waits for the GPU
    };
    t0 = Clock::now();
    frame(view);
    const double first = ms(Clock::now() - t0);
    std::vector<double> times;
    for (int i = 0; i < frames; ++i) {
        const auto t = Clock::now();
        frame(Affine2::translate(4.0 * i, 2.0 * i) * view);
        times.push_back(ms(Clock::now() - t));
    }
    std::sort(times.begin(), times.end());
    double sum = 0;
    for (double t : times)
        sum += t;
    renderer.releaseResources();
    std::printf("%s at %dx%d (%s)\n", qPrintable(artPath), size.width(), size.height(), rhi->backendName());
    std::printf("  open (Rust)                 %8.2f ms\n", open);
    std::printf("  first frame (upload+draw)   %8.2f ms\n", first);
    std::printf("  redraw: mean %.2f ms, median %.2f ms, worst %.2f ms over %d frames\n", sum / times.size(),
                times[times.size() / 2], times.back(), frames);
    return 0;
}

} // namespace

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    QCoreApplication::setOrganizationName(QStringLiteral("Kurrawong"));
    QCoreApplication::setApplicationName(QStringLiteral("Kurrawong"));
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

    QString screenshot;
    QStringList rest = args.mid(1);
    if (rest.size() >= 2 && rest[0] == QLatin1String("--screenshot")) {
        screenshot = rest[1];
        rest = rest.mid(2);
    }

    // Panels use Roboto, like Mischief.
    if (QFontDatabase::addApplicationFont(QStringLiteral(":/fonts/Roboto-Regular.ttf")) >= 0)
        QGuiApplication::setFont(QFont(QStringLiteral("Roboto")));

    if (args.size() >= 3 && args[1] == QLatin1String("--benchmark")) {
        const QStringList wh = args.value(3, QStringLiteral("2880x1800")).split(QLatin1Char('x'));
        return benchmark(args[2], QSize(wh.value(0).toInt(), wh.value(1).toInt()), args.value(4, QStringLiteral("30")).toInt());
    }

    // Deliver every tablet sample, and read native pen pressure on macOS.
    QCoreApplication::setAttribute(Qt::AA_CompressTabletEvents, false);
    macPenInstall();
    QQmlApplicationEngine engine;
    engine.addImageProvider(QStringLiteral("brush"), new BrushPreviewProvider);

    // Dev mode: KURRAWONG_QML_DIR=apps/kurrawong reloads the panels from
    // the source tree whenever a .qml or .js file there is saved.
    const QString devDir = qEnvironmentVariable("KURRAWONG_QML_DIR");
    const QString devPath = devDir.isEmpty() ? QString() : QDir(devDir).absolutePath();
    DevReload *devReload = devPath.isEmpty() ? nullptr : new DevReload(&engine, devPath);
    if (devReload)
        std::printf("dev mode: reloading panels from %s\n", qPrintable(devPath));
    engine.rootContext()->setContextProperty(QStringLiteral("devQmlDir"), devPath);
    engine.rootContext()->setContextProperty(QStringLiteral("devReload"), devReload);
    engine.rootContext()->setContextProperty(
        QStringLiteral("initialFile"),
        !rest.isEmpty() ? QUrl::fromLocalFile(rest[0]) : QUrl());
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.loadFromModule("Kurrawong", "Main");
    if (!screenshot.isEmpty()) {
        QTimer::singleShot(2500, &app, [&engine, screenshot] {
            auto *w = engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects()[0]);
            const bool ok = w && w->grabWindow().save(screenshot);
            QCoreApplication::exit(ok ? 0 : 1);
        });
    }
    return app.exec();
}
