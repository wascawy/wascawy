// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

#include <QPointer>
#include <QQuickItem>

class QTabletEvent;

// An area that reads raw pen pressure the way the canvas does, for the
// pressure curve's test pad in Preferences (docs/pressure-curves.md).
// QML pointer handlers can't do this: Apple Pencil via Sidecar arrives as
// mouse events with pressure 1, its real pressure only on the native
// macOS events (macpen.h). So: tablet events, taken at window level as
// DocCanvas does, and mouse events matched to native pen samples.
class PenPad : public QQuickItem
{
    Q_OBJECT
    QML_ELEMENT
    // Raw pressure 0..1 while the pen is down, else 0.
    Q_PROPERTY(qreal pressure READ pressure NOTIFY changed)
    // The highest raw pressure since resetPeak().
    Q_PROPERTY(qreal peak READ peak NOTIFY changed)
    Q_PROPERTY(bool down READ down NOTIFY changed)
    // Where the last input came from: 0 none yet, 1 tablet events, 2 mouse
    // events with native macOS pen pressure, 3 mouse or touch (pressure 1).
    Q_PROPERTY(int source READ source NOTIFY changed)
    // Samples since resetPeak().
    Q_PROPERTY(int samples READ samples NOTIFY changed)

public:
    PenPad();
    ~PenPad() override;

    qreal pressure() const { return m_down ? m_pressure : 0; }
    qreal peak() const { return m_peak; }
    bool down() const { return m_down; }
    int source() const { return m_source; }
    int samples() const { return m_samples; }
    Q_INVOKABLE void resetPeak();

signals:
    void changed();
    // A sample in item coordinates with raw pressure; phase 0 press,
    // 1 move, 2 release.
    void sample(qreal x, qreal y, qreal pressure, int phase);

protected:
    bool eventFilter(QObject *watched, QEvent *e) override;
    void itemChange(ItemChange change, const ItemChangeData &value) override;
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;

private:
    bool handleWindowTablet(QTabletEvent *e);
    void mouse(QMouseEvent *e, int phase);
    void input(QPointF pos, qreal pressure, int phase, int source);

    QPointer<QQuickWindow> m_window;
    bool m_tabletStroke = false;
    bool m_down = false;
    qreal m_pressure = 0;
    qreal m_peak = 0;
    int m_source = 0;
    int m_samples = 0;
};
