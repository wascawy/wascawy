// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "penpad.h"

#include "macpen.h"

#include <QQuickWindow>
#include <QTabletEvent>

#include <algorithm>

PenPad::PenPad()
{
    setAcceptedMouseButtons(Qt::LeftButton);
}

PenPad::~PenPad()
{
    if (m_window)
        m_window->removeEventFilter(this);
}

void PenPad::resetPeak()
{
    m_peak = 0;
    m_samples = 0;
    emit changed();
}

void PenPad::itemChange(ItemChange change, const ItemChangeData &value)
{
    if (change == ItemSceneChange) {
        if (m_window)
            m_window->removeEventFilter(this);
        m_window = value.window;
        if (m_window)
            m_window->installEventFilter(this);
    }
    QQuickItem::itemChange(change, value);
}

bool PenPad::eventFilter(QObject *watched, QEvent *e)
{
    switch (e->type()) {
    case QEvent::TabletPress:
    case QEvent::TabletMove:
    case QEvent::TabletRelease:
        if (handleWindowTablet(static_cast<QTabletEvent *>(e)))
            return true;
        break;
    default:
        break;
    }
    return QQuickItem::eventFilter(watched, e);
}

// Takes a pen stroke that starts on the pad (if it's showing), and the
// rest of it wherever it goes, so no mouse events are made from it.
bool PenPad::handleWindowTablet(QTabletEvent *e)
{
    const QPointF local = mapFromScene(e->position());
    if (e->type() == QEvent::TabletPress) {
        if (!isVisible() || !window() || !contains(local))
            return false;
        // Only if the pad is what's under the pen.
        const QPointF p = window()->contentItem()->mapFromScene(e->position());
        QQuickItem *top = window()->contentItem();
        for (QQuickItem *next = top->childAt(p.x(), p.y()); next;) {
            top = next;
            const QPointF q = next->mapFromScene(e->position());
            next = next->childAt(q.x(), q.y());
        }
        if (top != this && !isAncestorOf(top))
            return false;
        m_tabletStroke = true;
        input(local, e->pressure(), 0, 1);
    } else if (!m_tabletStroke) {
        return false;
    } else if (e->type() == QEvent::TabletRelease) {
        m_tabletStroke = false;
        input(local, e->pressure(), 2, 1);
    } else {
        input(local, e->pressure(), 1, 1);
    }
    e->accept();
    return true;
}

void PenPad::mousePressEvent(QMouseEvent *e)
{
    mouse(e, 0);
}

void PenPad::mouseMoveEvent(QMouseEvent *e)
{
    mouse(e, 1);
}

void PenPad::mouseReleaseEvent(QMouseEvent *e)
{
    mouse(e, 2);
}

void PenPad::mouse(QMouseEvent *e, int phase)
{
    e->accept();
    if (m_tabletStroke)
        return;
    // The canvas's rule (DocCanvas::mousePressure): native pressure when
    // macOS has a sample, the pen's only when it's flagged as pen input.
    MacPenSample native;
    const bool found = macPenLookup(e->timestamp(), &native);
    input(e->position(), found ? native.pressure : 1.0, phase, found && native.tablet ? 2 : 3);
}

void PenPad::input(QPointF pos, qreal pressure, int phase, int source)
{
    pressure = std::clamp(pressure, 0.0, 1.0);
    m_down = phase != 2;
    m_pressure = pressure;
    // A release often reports pressure 0; it's not a sample of the stroke.
    if (phase != 2) {
        m_peak = std::max(m_peak, pressure);
        ++m_samples;
    }
    m_source = source;
    emit changed();
    emit sample(pos.x(), pos.y(), pressure, phase);
}
