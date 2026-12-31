// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: playback, the drawing shown as it was at a point in its
// history. The renderer draws a prefix of the document's scene with the
// layers as they were then (see DocCanvasRenderer::synchronize); the
// document itself isn't touched. Time maps to beats in the engine
// (wascawy_engine::playback: lead-in, drawing by weight, hold).

#include "doccanvas.h"
#include "doccanvas_p.h"

#include <algorithm>

int DocCanvas::playbackBeats() const
{
    return m_playback ? int((*m_playback)->beat_count()) : 0;
}

void DocCanvas::startPlayback()
{
    if (m_drag != Drag::None)
        abandonDrag();
    if (!m_polyPoints.empty())
        finishPolyline(true);
    finishSelection();
    stopGlide();
    m_playback = m_editor->playback();
    m_playbackBeat = 0;
    m_playbackTime = 0;
    ++m_playbackSerial;
    emit playbackChanged();
    emit playbackTimeChanged();
    update();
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
