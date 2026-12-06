// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// Pen-input test canvas: draws pressure strokes via the Rust pen-core crate
// and measures what tablet input actually arrives, at three levels:
//   window  - every tablet event the window receives (event filter)
//   item    - tablet events Qt Quick delivers to this item
//   qml     - samples seen by a QML PointHandler (reported via noteQmlSample)

#include <QElapsedTimer>
#include <QFile>
#include <QQuickRhiItem>
#include <QTimer>

#include <atomic>
#include <deque>
#include <memory>

#include "pen_core.h"

class QTabletEvent;

class PenCanvas : public QQuickRhiItem
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString stats READ stats NOTIFY statsChanged)
    Q_PROPERTY(qreal brushSize READ brushSize WRITE setBrushSize NOTIFY brushSizeChanged)
    // Input smoothing passes (Mischief's curve-fit level).
    Q_PROPERTY(int smoothing READ smoothing WRITE setSmoothing NOTIFY smoothingChanged)
    // Controls drawn over the canvas; pen presses there go to the controls.
    Q_PROPERTY(QQuickItem *overlay READ overlay WRITE setOverlay NOTIFY overlayChanged)

public:
    PenCanvas();
    ~PenCanvas() override;

    QString stats() const { return m_stats; }
    qreal brushSize() const { return m_brushSize; }
    void setBrushSize(qreal size);
    int smoothing() const { return m_smoothing; }
    void setSmoothing(int passes);
    QQuickItem *overlay() const { return m_overlay; }
    void setOverlay(QQuickItem *overlay);

    Q_INVOKABLE void clear();
    Q_INVOKABLE void noteQmlSample(qreal pressure, int deviceType);
    // Self-test: draws a sine wave with a pressure ramp, no input needed.
    Q_INVOKABLE void drawTestStroke();
    // Replays a PEN_SPIKE_LOG file through the normal sample path.
    Q_INVOKABLE bool replayLog(const QString &path);

    // Shared with the render thread.
    struct Shared {
        std::atomic<qint64> lastInputNs{0};
        std::atomic<qint64> renderLatencyNs{0};
        QElapsedTimer clock;
    };

    PenCanvasHandle *core() const { return m_core; }
    const std::shared_ptr<Shared> &shared() const { return m_shared; }

signals:
    void statsChanged();
    void brushSizeChanged();
    void overlayChanged();
    void smoothingChanged();

protected:
    QQuickRhiItemRenderer *createRenderer() override;
    bool event(QEvent *e) override;
    bool eventFilter(QObject *watched, QEvent *e) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;

private:
    enum class Phase { Press, Move, Release };
    void handleSample(Phase phase, QPointF pos, qreal pressure, const char *source);
    void handleTablet(QTabletEvent *e);
    bool handleWindowTablet(QTabletEvent *e);
    void handleMouse(Phase phase, QMouseEvent *e);
    void updateStats();
    void applyBrush();

    PenCanvasHandle *m_core;
    std::shared_ptr<Shared> m_shared;
    qreal m_brushSize = 12.0;
    int m_smoothing = 3;
    bool m_drawing = false;
    bool m_tabletStroke = false; // current stroke comes from window tablet events
    QPointer<QQuickItem> m_overlay;

    // Counters
    struct Rate {
        std::deque<qint64> times; // ms, last second
        qint64 total = 0;
        void hit(qint64 nowMs);
        int perSecond(qint64 nowMs);
    };
    Rate m_window, m_item, m_mouse, m_qml;
    qreal m_minPressure = 2, m_maxPressure = -1, m_lastPressure = 0, m_qmlPressure = 0;
    qreal m_xTilt = 0, m_yTilt = 0;
    int m_distinctPressures = 0;
    QSet<int> m_pressureBuckets;
    QString m_device, m_qmlDevice, m_stats;
    QTimer m_statsTimer;
    QPointer<QObject> m_filteredWindow;
    QFile m_log;
};
