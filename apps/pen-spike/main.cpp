// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include <QGuiApplication>
#include <QImage>
#include <QQmlApplicationEngine>
#include <QQuickWindow>
#include <QScreen>
#include <QTimer>

#include "macpen.h"
#include "pencanvas.h"

int main(int argc, char *argv[])
{
    // Deliver every tablet sample; we want to measure the raw rate.
    QCoreApplication::setAttribute(Qt::AA_CompressTabletEvents, false);
    QGuiApplication app(argc, argv);
    macPenInstall(); // native pressure for pen input Qt delivers as mouse (macOS)

    QQmlApplicationEngine engine;
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.loadFromModule("PenSpike", "Main");

    // PEN_SPIKE_SCREEN=<number or part of the name> opens on that display,
    // e.g. the Sidecar iPad. Run with PEN_SPIKE_SCREEN=list to print them.
    const QString wanted = qEnvironmentVariable("PEN_SPIKE_SCREEN");
    if (!wanted.isEmpty() && !engine.rootObjects().isEmpty()) {
        const QList<QScreen *> screens = QGuiApplication::screens();
        QScreen *target = nullptr;
        for (int i = 0; i < screens.size(); ++i) {
            qInfo("screen %d: \"%s\" %dx%d", i, qPrintable(screens[i]->name()),
                  screens[i]->size().width(), screens[i]->size().height());
            bool isNumber = false;
            const int index = wanted.toInt(&isNumber);
            if (!target && ((isNumber && index == i)
                            || screens[i]->name().contains(wanted, Qt::CaseInsensitive)))
                target = screens[i];
        }
        if (auto *window = qobject_cast<QWindow *>(engine.rootObjects().first()); window && target) {
            window->setScreen(target);
            const QRect area = target->availableGeometry();
            window->resize(window->size().boundedTo(area.size()));
            window->setPosition(area.center() - QPoint(window->width() / 2, window->height() / 2));
        }
    }

    // PEN_SPIKE_SELFTEST=out.png: draw a test stroke, save a screenshot, quit.
    const QString selftest = qEnvironmentVariable("PEN_SPIKE_SELFTEST");
    if (!selftest.isEmpty() && !engine.rootObjects().isEmpty()) {
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        auto *canvas = window ? window->findChild<PenCanvas *>() : nullptr;
        if (!canvas)
            qFatal("selftest: canvas not found");
        // PEN_SPIKE_REPLAY=log.csv replays a recorded log instead.
        const QString replay = qEnvironmentVariable("PEN_SPIKE_REPLAY");
        QTimer::singleShot(800, canvas, [canvas, replay] {
            if (replay.isEmpty())
                canvas->drawTestStroke();
            else if (!canvas->replayLog(replay))
                qFatal("selftest: can't read %s", qPrintable(replay));
        });
        QTimer::singleShot(1600, window, [window, selftest] {
            const bool ok = window->grabWindow().save(selftest);
            qInfo("selftest: %s %s", ok ? "saved" : "FAILED to save", qPrintable(selftest));
            QCoreApplication::exit(ok ? 0 : 1);
        });
    }
    return app.exec();
}
