// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#pragma once

// Reads pen pressure and tilt straight from macOS events. (Shared with
// apps/pen-spike, where this was worked out; see its README.)
//
// Qt only turns macOS pen input into QTabletEvents after it has seen a
// "tablet proximity" event for the device. Apple Pencil via Sidecar appears
// not to send one, so Qt delivers plain mouse events with pressure 1.0.
// The pressure is still on the native NSEvents, so we record them with an
// event monitor and match them to Qt mouse events by timestamp (Qt uses the
// NSEvent timestamp in milliseconds).

#include <QtGlobal>

struct MacPenSample
{
    double pressure = 1.0;
    double tiltX = 0; // -1..1 (macOS units)
    double tiltY = 0;
    bool tablet = false; // flagged as pen input by macOS
};

struct MacPenStats
{
    qint64 events = 0;       // mouse/tablet events seen by the monitor
    qint64 tabletPoints = 0; // of those, flagged as pen input
    qint64 proximity = 0;    // tablet proximity events
    qint64 matched = 0;      // Qt mouse events matched to a native event
    qint64 missed = 0;
    int lastType = -1;
    int lastSubtype = -1;
    double lastPressure = 0;
};

#ifdef Q_OS_MACOS
void macPenInstall();
bool macPenLookup(quint64 qtTimestampMs, MacPenSample *out);
MacPenStats macPenStats();
#else
inline void macPenInstall() {}
inline bool macPenLookup(quint64, MacPenSample *) { return false; }
inline MacPenStats macPenStats() { return {}; }
#endif
