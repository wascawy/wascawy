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
    // It ends on the drawing as it opens: its saved view, centred on the
    // point it puts in the middle of the window now (before full screen).
    const QPointF size = toOutput({width(), 0});
    (*m_playback)->set_end_view(toXf(m_docView), size.x(), size.y());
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
        update(); // the camera's path is another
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
    if (m_playbackFollow)
        update(); // the camera moves with time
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
        if (m_playbackFollow)
            update(); // the camera moves with time
        emit playbackTimeChanged();
    }
    if (t >= m_playbackDuration)
        setPlaying(false);
}

// The camera's view now (see wascawy_engine::playback::camera): worked
// out each frame, so it refits as the window changes.
Affine2 DocCanvas::playbackView()
{
    const QPointF size = toOutput({width(), 0}); // output pixels
    if (m_playbackBounds.isNull() || !(size.x() > 0) || !(size.y() > 0))
        return view();
    return Affine2::from(
        (*m_playback)->camera_at(m_playbackTime, m_playbackDuration, size.x(), size.y(), m_playbackFollow));
}

void DocCanvas::setPlaybackFollow(bool on)
{
    if (on == m_playbackFollow)
        return;
    m_playbackFollow = on;
    emit playbackChanged();
    update();
}
