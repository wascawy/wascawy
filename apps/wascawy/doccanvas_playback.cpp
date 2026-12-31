// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// DocCanvas: playback, the drawing shown as it was at a point in its
// history. The renderer draws a prefix of the document's scene with the
// layers as they were then (see DocCanvasRenderer::synchronize); the
// document itself isn't touched.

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
    ++m_playbackSerial;
    emit playbackChanged();
    update();
}

void DocCanvas::stopPlayback()
{
    if (!m_playback)
        return;
    m_playback.reset();
    m_playbackBeat = 0;
    ++m_playbackSerial;
    emit playbackChanged();
    update();
}

void DocCanvas::setPlaybackBeat(int beat)
{
    if (!m_playback)
        return;
    beat = std::clamp(beat, 0, playbackBeats());
    if (beat == m_playbackBeat)
        return;
    m_playbackBeat = beat;
    ++m_playbackSerial;
    emit playbackChanged();
    update();
}
