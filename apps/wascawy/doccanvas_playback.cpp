// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: playback, the drawing shown as it was at a point in its
// history. The renderer draws a prefix of the document's scene with the
// layers as they were then (see DocCanvasRenderer::synchronize); the
// document itself isn't touched. Time maps to beats in the engine
// (wascawy_engine::playback: lead-in, drawing by weight, hold). It's drawn
// in a view of its own, the camera, which presses don't move.

#include "doccanvas.h"
#include "doccanvas_p.h"

#include <algorithm>
#include <cmath>

int DocCanvas::playbackBeats() const
{
    return m_playback ? int((*m_playback)->beat_count()) : 0;
}

bool DocCanvas::startPlayback()
{
    rust::Box<wy::Playback> p = m_editor->playback();
    if (p->beat_count() == 0) {
        flashStatus(tr("Nothing to play back yet"));
        return false;
    }
    if (m_drag != Drag::None)
        abandonDrag();
    resetTouch(); // touches go to the controls now
    if (!m_polyPoints.empty())
        finishPolyline(true);
    finishSelection();
    stopGlide();
    m_playback = std::move(p);
    // The bounds of the visible layers' content, as finished. (Content
    // erased or moved away earlier can fall outside them.)
    const wy::Rgba b = m_editor->content_bounds(toXf(Affine2{}));
    m_playbackBounds = QRectF(QPointF(b.r, b.g), QPointF(b.b, b.a)).normalized();
    m_playbackBeat = 0;
    m_playbackTime = 0;
    ++m_playbackSerial;
    emit playbackChanged();
    emit playbackTimeChanged();
    update();
    return true;
}

void DocCanvas::stopPlayback()
{
    if (!m_playback)
        return;
    if (m_playTimer)
        m_playTimer->stop();
    m_playback.reset();
    m_playbackBeat = 0;
    m_playbackTime = 0;
    ++m_playbackSerial;
    emit playbackChanged();
    emit playbackTimeChanged();
    update();
}

void DocCanvas::setPlaybackBeat(int beat)
{
    if (m_playback)
        setPlaybackTime((*m_playback)->time_of(size_t(std::clamp(beat, 0, playbackBeats())), m_playbackDuration));
}

void DocCanvas::setPlaybackDuration(qreal seconds)
{
    seconds = std::clamp(seconds, kMinPlaybackDuration, kMaxPlaybackDuration);
    if (seconds == m_playbackDuration)
        return;
    // The same beat stays shown, at its time in the new length.
    m_playbackDuration = seconds;
    if (m_playback) {
        m_playbackTime = (*m_playback)->time_of(size_t(m_playbackBeat), seconds);
        m_playFrom = m_playbackTime;
        m_playClock.restart();
        emit playbackTimeChanged();
    }
    emit playbackChanged();
}

void DocCanvas::setPlaybackTime(qreal seconds)
{
    if (!m_playback)
        return;
    seconds = std::clamp(seconds, 0.0, m_playbackDuration);
    m_playFrom = seconds; // playing goes on from here
    m_playClock.restart();
    if (seconds == m_playbackTime)
        return;
    m_playbackTime = seconds;
    showPlaybackTime();
    emit playbackTimeChanged();
}

void DocCanvas::showPlaybackTime()
{
    const int beat = int((*m_playback)->beat_at(m_playbackTime, m_playbackDuration));
    if (beat == m_playbackBeat)
        return;
    m_playbackBeat = beat;
    ++m_playbackSerial;
    update();
}

void DocCanvas::setPlaying(bool on)
{
    if (on == playing() || (on && !m_playback))
        return;
    if (on) {
        if (!m_playTimer) {
            m_playTimer = new QTimer(this);
            m_playTimer->setTimerType(Qt::PreciseTimer);
            m_playTimer->setInterval(16);
            connect(m_playTimer, &QTimer::timeout, this, &DocCanvas::playbackTick);
        }
        if (m_playbackTime >= m_playbackDuration)
            setPlaybackTime(0);
        m_playFrom = m_playbackTime;
        m_playClock.restart();
        m_playTimer->start();
    } else {
        m_playTimer->stop();
    }
    emit playbackChanged();
}

void DocCanvas::playbackTick()
{
    if (!m_playback)
        return;
    const qreal t = std::min(m_playFrom + double(m_playClock.nsecsElapsed()) * 1e-9, m_playbackDuration);
    if (t != m_playbackTime) {
        m_playbackTime = t;
        showPlaybackTime();
        emit playbackTimeChanged();
    }
    if (t >= m_playbackDuration)
        setPlaying(false);
}

// The whole finished drawing, upright and centred, filling the window but
// for a margin (the same at any window size: it's worked out each frame).
Affine2 DocCanvas::playbackView() const
{
    const QPointF size = toOutput({width(), 0}); // output pixels
    const QRectF &r = m_playbackBounds;
    if (r.isNull() || !(size.x() > 0) || !(size.y() > 0))
        return view();
    constexpr double margin = 0.06; // of the window, each side
    const double kx = r.width() > 0 ? size.x() * (1 - 2 * margin) / r.width() : HUGE_VAL;
    const double ky = r.height() > 0 ? size.y() * (1 - 2 * margin) / r.height() : HUGE_VAL;
    // A dot or a line along an axis has no size to fit: it keeps the zoom.
    double k = std::min(kx, ky);
    if (!std::isfinite(k))
        k = view().uniformScale();
    k = std::clamp(k, kMinZoom, kMaxZoom);
    const QPointF c = outputCentre();
    return Affine2::translate(c.x(), c.y()) * Affine2::scale(k) * Affine2::translate(-r.center().x(), -r.center().y());
}
