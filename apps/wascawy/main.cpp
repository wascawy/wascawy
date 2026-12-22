// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Wascawy: a Mischief-compatible drawing app.
//
//   wascawy [file.art]
//   wascawy --export file.art out.png WIDTHxHEIGHT
//   wascawy --screenshot out.png [file.art]
//   wascawy --benchmark file.art [WIDTHxHEIGHT] [FRAMES] [MAX_DIFF]
//   WASCAWY_QML_DIR=apps/wascawy wascawy   (dev: live-reload panels)
//
// --export renders the document's saved view headlessly, for comparing the
// GPU renderer with Mischief's own exports. --screenshot saves an image of
// the window shortly after start-up, for checking the UI.

#include <QDir>
#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QIcon>
#include <QImage>
#include <QOffscreenSurface>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickWindow>
#include <QSettings>
#include <QTimer>
#include <QUrl>
#include <rhi/qrhi.h>

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <memory>

#include "androidback.h"
#include "brushpreview.h"
#include "exportimage.h"
#include "thumbnails.h"
#include "devreload.h"
#include "fileopener.h"
#include "macmenu.h"
#include "macpen.h"
#include "scenerenderer.h"
#include "translations.h"

namespace {

int exportImage(const QString &artPath, const QString &pngPath, QSize size)
{
    rust::Box<wy::Scene> scene = [&] {
        try {
            return wy::open_scene(artPath.toStdString());
        } catch (const rust::Error &e) {
            std::fprintf(stderr, "%s\n", e.what());
            std::exit(1);
        }
    }();
    for (const auto &w : scene->warnings())
        std::fprintf(stderr, "note: %s\n", std::string(w).c_str());
    QString error;
    const QImage img = renderSceneImage(std::move(scene), nullptr, size, &error);
    if (img.isNull()) {
        std::fprintf(stderr, "%s\n", qPrintable(error));
        return 1;
    }
    if (!img.save(pngPath)) {
        std::fprintf(stderr, "couldn't write %s\n", qPrintable(pngPath));
        return 1;
    }
    std::printf("wrote %s (%dx%d)\n", qPrintable(pngPath), size.width(), size.height());
    return 0;
}

// Times the canvas's GPU work headlessly, through the same editor sync the
// canvas uses: opening, redraws with nothing changed, drawing a stroke
// (live frames and the frame after it ends), and panning (full redraws).
// Also checks that the incrementally updated image matches a full redraw.
int benchmark(const QString &artPath, QSize size, int frames, int maxAllowed)
{
    using Clock = std::chrono::steady_clock;
    auto ms = [](Clock::duration d) { return std::chrono::duration<double, std::milli>(d).count(); };
    auto t0 = Clock::now();
    rust::Box<wy::Editor> editor = [&] {
        try {
            return wy::open_editor(artPath.toStdString());
        } catch (const rust::Error &e) {
            std::fprintf(stderr, "%s\n", e.what());
            std::exit(1);
        }
    }();
    const double open = ms(Clock::now() - t0);

    // The surface must outlive the QRhi: the OpenGL backend makes it
    // current while tearing down, so it's declared first.
    std::unique_ptr<QOffscreenSurface> surface;
    std::unique_ptr<QRhi> rhi;
    rhi = createOffscreenRhi(&surface);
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
    renderer.attach(rhi.get());
    auto frame = [&](SceneRenderer &r, const Affine2 &v, QRhiReadbackResult *rb = nullptr) {
        QRhiCommandBuffer *cb = nullptr;
        rhi->beginOffscreenFrame(&cb);
        r.render(rhi.get(), cb, rt.get(), v, rb, rb ? tex.get() : nullptr);
        rhi->endOffscreenFrame(); // waits for the GPU
    };
    struct Stats { double mean = 0, worst = 0; };
    auto timed = [&](int n, auto &&body) {
        Stats st;
        for (int i = 0; i < n; ++i) {
            const auto t = Clock::now();
            body(i);
            const double d = ms(Clock::now() - t);
            st.mean += d / n;
            st.worst = std::max(st.worst, d);
        }
        return st;
    };

    t0 = Clock::now();
    renderer.syncEditor(*editor, true);
    const Affine2 view = Affine2::from(editor->saved_view());
    frame(renderer, view);
    const double first = ms(Clock::now() - t0);

    const Stats idle = timed(frames, [&](int) {
        renderer.syncEditor(*editor, false);
        frame(renderer, view);
    });

    // A 200-sample stroke across the middle of the view.
    const wy::Xf xf{float(view.a), float(view.b), float(view.c), float(view.d), float(view.tx), float(view.ty)};
    auto sample = [&](int i) {
        const double t = i / 199.0;
        return std::array<float, 3>{float(size.width() * (0.2 + 0.6 * t)),
                                    float(size.height() * (0.5 + 0.2 * std::sin(t * 12))), 0.8f};
    };
    auto p0 = sample(0);
    editor->begin_stroke(xf, p0[0], p0[1], p0[2]);
    const Stats live = timed(199, [&](int i) {
        const auto p = sample(i + 1);
        editor->add_sample(p[0], p[1], p[2]);
        renderer.syncEditor(*editor, false);
        frame(renderer, view);
    });
    t0 = Clock::now();
    editor->end_stroke();
    renderer.syncEditor(*editor, false);
    frame(renderer, view);
    const double endStroke = ms(Clock::now() - t0);

    // A second stroke, then undo it: back to the checkpoint, redrawing the
    // ops since.
    p0 = sample(199);
    editor->begin_stroke(xf, p0[0], p0[1] * 0.5f, p0[2]);
    for (int i = 198; i >= 0; i -= 3) {
        const auto p = sample(i);
        editor->add_sample(p[0], p[1] * 0.5f, p[2]);
    }
    editor->end_stroke();
    renderer.syncEditor(*editor, false);
    frame(renderer, view);
    t0 = Clock::now();
    editor->undo();
    renderer.syncEditor(*editor, false);
    frame(renderer, view);
    const double undo = ms(Clock::now() - t0);

    // The cached result (appends, live strokes, undo) must match a full
    // redraw of the same document.
    QRhiReadbackResult cached, fresh;
    frame(renderer, view, &cached);
    {
        SceneRenderer check; // draws everything, the simple way
        check.setCulling(false);
        check.attach(rhi.get());
        check.syncEditor(*editor, true);
        frame(check, view, &fresh);
        check.releaseResources();
    }
    int maxDiff = 0;
    for (qsizetype i = 0; i < std::min(cached.data.size(), fresh.data.size()); ++i)
        maxDiff = std::max(maxDiff, std::abs(int(uchar(cached.data[i])) - int(uchar(fresh.data[i]))));

    const Stats pan = timed(frames, [&](int i) {
        renderer.syncEditor(*editor, false);
        frame(renderer, Affine2::translate(4.0 * (i + 1), 2.0 * (i + 1)) * view);
    });

    // Zoomed in 4x on the middle: strokes off screen aren't drawn.
    const Affine2 zoomed = Affine2::translate(size.width() / 2.0, size.height() / 2.0) * Affine2::scale(4)
                           * Affine2::translate(-size.width() / 2.0, -size.height() / 2.0) * view;
    const Stats panZoomed = timed(frames, [&](int i) {
        frame(renderer, Affine2::translate(4.0 * (i + 1), 2.0 * (i + 1)) * zoomed);
    });
    QRhiReadbackResult zoomedCulled, zoomedAll;
    frame(renderer, zoomed, &zoomedCulled);
    {
        SceneRenderer check; // draws everything, the simple way
        check.setCulling(false);
        check.attach(rhi.get());
        check.syncEditor(*editor, true);
        frame(check, zoomed, &zoomedAll);
        check.releaseResources();
    }
    int zoomedDiff = 0;
    for (qsizetype i = 0; i < std::min(zoomedCulled.data.size(), zoomedAll.data.size()); ++i)
        zoomedDiff = std::max(zoomedDiff, std::abs(int(uchar(zoomedCulled.data[i])) - int(uchar(zoomedAll.data[i]))));

    // Panning as the canvas does it: redraws spread over frames, showing
    // the last complete one moved meanwhile. Then the settled image must
    // match a full redraw at the final view.
    constexpr size_t kBudget = 3'000'000;
    renderer.setFrameBudget(kBudget);
    frame(renderer, view);
    int finished = 0;
    const Stats panBudget = timed(frames, [&](int i) {
        frame(renderer, Affine2::translate(4.0 * (i + 1), 2.0 * (i + 1)) * view);
        finished += renderer.redrawing() ? 0 : 1;
    });
    const Affine2 last = Affine2::translate(4.0 * frames, 2.0 * frames) * view;
    int settleFrames = 0;
    t0 = Clock::now();
    while (renderer.redrawing() && settleFrames < 10000) {
        frame(renderer, last);
        ++settleFrames;
    }
    const double settle = ms(Clock::now() - t0);
    QRhiReadbackResult settled, settledFresh;
    frame(renderer, last, &settled);
    {
        SceneRenderer check; // draws everything, the simple way
        check.setCulling(false);
        check.attach(rhi.get());
        check.syncEditor(*editor, true);
        frame(check, last, &settledFresh);
        check.releaseResources();
    }
    int settledDiff = 0;
    for (qsizetype i = 0; i < std::min(settled.data.size(), settledFresh.data.size()); ++i)
        settledDiff = std::max(settledDiff, std::abs(int(uchar(settled.data[i])) - int(uchar(settledFresh.data[i]))));
    // The preview shown meanwhile is the old image moved: away from the
    // newly exposed edges it matches the finished redraw, except for
    // pencil grain (Mischief ties it to screen pixels), so this is only
    // reported.
    int previewDiff = -1;
    {
        const Affine2 next = Affine2::translate(8, 4) * last;
        QRhiReadbackResult preview, done;
        frame(renderer, next, &preview);
        if (renderer.redrawing()) {
            while (renderer.redrawing())
                frame(renderer, next);
            frame(renderer, next, &done);
            previewDiff = 0;
            const int w = size.width(), h = size.height();
            for (int y = 16; y < h - 16; ++y)
                for (int x = 16 * 4; x < (w - 16) * 4; ++x) {
                    const qsizetype i = qsizetype(y) * w * 4 + x;
                    previewDiff = std::max(previewDiff, std::abs(int(uchar(preview.data[i])) - int(uchar(done.data[i]))));
                }
        }
    }

    // Putting the pen down while a redraw is spread over frames: the frame
    // must not wait for the rest of the redraw.
    double penDown = -1;
    {
        const Affine2 moved = Affine2::translate(-40, 25) * last;
        frame(renderer, moved);
        if (renderer.redrawing()) {
            const Affine2 m = moved;
            const wy::Xf mxf{float(m.a), float(m.b), float(m.c), float(m.d), float(m.tx), float(m.ty)};
            t0 = Clock::now();
            const auto p = sample(100);
            editor->begin_stroke(mxf, p[0], p[1], p[2]);
            editor->add_sample(p[0] + 20, p[1] + 5, p[2]);
            renderer.syncEditor(*editor, false);
            frame(renderer, moved);
            penDown = ms(Clock::now() - t0);
            editor->end_stroke();
            renderer.syncEditor(*editor, false);
            while (renderer.redrawing())
                frame(renderer, moved);
        }
    }
    renderer.releaseResources();

    std::printf("%s at %dx%d (%s, %s)\n", qPrintable(artPath), size.width(), size.height(), rhi->backendName(),
                rhi->driverInfo().deviceName.constData());
    std::printf("  open (Rust)                       %8.2f ms\n", open);
    std::printf("  first frame (upload + draw)       %8.2f ms\n", first);
    std::printf("  frame, nothing changed            %8.2f ms (worst %.2f)\n", idle.mean, idle.worst);
    std::printf("  frame while drawing a stroke      %8.2f ms (worst %.2f)\n", live.mean, live.worst);
    std::printf("  end stroke + frame                %8.2f ms\n", endStroke);
    std::printf("  undo + frame                      %8.2f ms\n", undo);
    std::printf("  frame while panning (full redraw) %8.2f ms (worst %.2f)\n", pan.mean, pan.worst);
    std::printf("    zoomed in 4x                    %8.2f ms (worst %.2f)\n", panZoomed.mean, panZoomed.worst);
    std::printf("    spread over frames              %8.2f ms (worst %.2f), %d of %d frames up to date\n",
                panBudget.mean, panBudget.worst, finished, frames);
    std::printf("    then up to date after           %8.2f ms (%d frames)\n", settle, settleFrames);
    if (penDown >= 0)
        std::printf("    pen down during it + frame      %8.2f ms\n", penDown);
    if (previewDiff >= 0)
        std::printf("    preview vs finished, inside:    max channel difference %d (pencil grain differs)\n", previewDiff);
    std::printf("  vs drawing everything: max channel difference %d (zoomed in %d, after panning %d)\n", maxDiff,
                zoomedDiff, settledDiff);
    return std::max({maxDiff, zoomedDiff, settledDiff}) <= maxAllowed ? 0 : 3;
}

// macOS kept settings in com.wascawy.Wascawy.plist until the app ID
// changed (December 2026; on Linux the file is the same): when there are
// no settings yet, copy those across.
void migrateSettings()
{
    // Without fallbacks, macOS would include the system-wide defaults.
    QSettings settings;
    settings.setFallbacksEnabled(false);
    if (!settings.allKeys().isEmpty())
        return;
    QSettings old(QStringLiteral("Wascawy"), QStringLiteral("Wascawy"));
    old.setFallbacksEnabled(false);
    for (const QString &key : old.allKeys())
        settings.setValue(key, old.value(key));
}

} // namespace

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    // The app ID is io.github.wascawy.Wascawy. On macOS, Qt reverses the
    // organisation domain, so settings live in io.github.wascawy.Wascawy.plist;
    // elsewhere it uses the organisation name (~/.config/Wascawy/Wascawy.conf).
    QCoreApplication::setOrganizationName(QStringLiteral("Wascawy"));
    QCoreApplication::setOrganizationDomain(QStringLiteral("wascawy.github.io"));
    // WASCAWY_SETTINGS=<name> keeps settings under another name (for
    // checks that shouldn't touch the real preferences or recent files).
    const QString settingsName = qEnvironmentVariable("WASCAWY_SETTINGS");
    QCoreApplication::setApplicationName(settingsName.isEmpty() ? QStringLiteral("Wascawy") : settingsName);
    QGuiApplication::setDesktopFileName(QStringLiteral("io.github.wascawy.Wascawy"));
    if (settingsName.isEmpty())
        migrateSettings();
    macMenuInstall();
#ifndef Q_OS_MACOS // macOS uses the bundle's wascawy.icns
    QIcon icon;
    for (int size : {16, 32, 48, 64, 128, 256, 512})
        icon.addFile(QStringLiteral(":/icons/png/wascawy-%1.png").arg(size), QSize(size, size));
    QGuiApplication::setWindowIcon(icon);
#endif
    QCoreApplication::setApplicationVersion(QStringLiteral(WASCAWY_VERSION));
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
        // MAX_DIFF: allowed channel difference from a full redraw (default 1).
        return benchmark(args[2], QSize(wh.value(0).toInt(), wh.value(1).toInt()), args.value(4, QStringLiteral("30")).toInt(),
                         args.value(5, QStringLiteral("1")).toInt());
    }

    // Deliver every tablet sample, and read native pen pressure on macOS.
    QCoreApplication::setAttribute(Qt::AA_CompressTabletEvents, false);
    macPenInstall();
    // Before the engine, so QML starts in the right language.
    Translations translations;
    QQmlApplicationEngine engine;
    engine.addImageProvider(QStringLiteral("brush"), new BrushPreviewProvider);
    engine.addImageProvider(QStringLiteral("thumb"), new ThumbnailProvider);

    // Dev mode: WASCAWY_QML_DIR=apps/wascawy reloads the panels from
    // the source tree whenever a .qml or .js file there is saved.
    const QString devDir = qEnvironmentVariable("WASCAWY_QML_DIR");
    const QString devPath = devDir.isEmpty() ? QString() : QDir(devDir).absolutePath();
    DevReload *devReload = devPath.isEmpty() ? nullptr : new DevReload(&engine, devPath);
    if (devReload)
        std::printf("dev mode: reloading panels from %s\n", qPrintable(devPath));
    engine.rootContext()->setContextProperty(QStringLiteral("devQmlDir"), devPath);
    engine.rootContext()->setContextProperty(QStringLiteral("devReload"), devReload);
    // The build number, for About (CMakeLists.txt, "The build number").
    engine.rootContext()->setContextProperty(QStringLiteral("appBuild"), WASCAWY_BUILD);
    engine.rootContext()->setContextProperty(QStringLiteral("translations"), &translations);
    // WASCAWY_MENU_BUTTON=1: the menu button instead of macOS's menu bar,
    // to try the Linux/Windows menus on a Mac.
    engine.rootContext()->setContextProperty(QStringLiteral("forceMenuButton"),
                                             qEnvironmentVariableIntValue("WASCAWY_MENU_BUTTON") != 0);
    // Files Finder asks to open (macOS); QML opens them once it's ready.
    FileOpener fileOpener;
    app.installEventFilter(&fileOpener);
    engine.rootContext()->setContextProperty(QStringLiteral("fileOpener"), &fileOpener);
    engine.rootContext()->setContextProperty(
        QStringLiteral("initialFile"),
        !rest.isEmpty() ? QUrl::fromLocalFile(rest[0]) : QUrl());
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    androidBackInstall();
    engine.loadFromModule("Wascawy", "Main");
    if (!screenshot.isEmpty()) {
        QTimer::singleShot(2500, &app, [&engine, screenshot] {
            auto *w = engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects()[0]);
            const bool ok = w && w->grabWindow().save(screenshot);
            QCoreApplication::exit(ok ? 0 : 1);
        });
    }
    return app.exec();
}
