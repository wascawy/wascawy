// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "macpen.h"

#import <AppKit/AppKit.h>

#include <array>

namespace {

struct Entry
{
    quint64 ms = 0;
    MacPenSample sample;
};

std::array<Entry, 512> g_ring; // recent native events, by Qt-style timestamp
size_t g_next = 0;
MacPenStats g_stats;
id g_monitor = nil;

bool isMouseType(NSEventType t)
{
    return t == NSEventTypeLeftMouseDown || t == NSEventTypeLeftMouseDragged
        || t == NSEventTypeLeftMouseUp || t == NSEventTypeMouseMoved;
}

} // namespace

void macPenInstall()
{
    if (g_monitor)
        return;
    const NSEventMask mask = NSEventMaskLeftMouseDown | NSEventMaskLeftMouseDragged
        | NSEventMaskLeftMouseUp | NSEventMaskMouseMoved | NSEventMaskTabletPoint
        | NSEventMaskTabletProximity;

    // Runs on the main thread before the event reaches Qt.
    g_monitor = [NSEvent addLocalMonitorForEventsMatchingMask:mask
                                                      handler:^NSEvent *(NSEvent *e) {
        const NSEventType type = e.type;
        if (type == NSEventTypeTabletProximity) {
            ++g_stats.proximity;
            return e;
        }
        ++g_stats.events;
        g_stats.lastType = int(type);

        MacPenSample s;
        s.pressure = e.pressure;
        // subtype is only defined for mouse events; tilt only for pen input.
        if (isMouseType(type)) {
            g_stats.lastSubtype = int(e.subtype);
            s.tablet = e.subtype == NSEventSubtypeTabletPoint;
        } else {
            g_stats.lastSubtype = -1;
            s.tablet = type == NSEventTypeTabletPoint;
        }
        if (s.tablet) {
            ++g_stats.tabletPoints;
            s.tiltX = e.tilt.x;
            s.tiltY = e.tilt.y;
        }
        g_stats.lastPressure = s.pressure;

        g_ring[g_next] = {quint64(e.timestamp * 1000), s}; // same rounding as Qt
        g_next = (g_next + 1) % g_ring.size();
        return e;
    }];
}

bool macPenLookup(quint64 qtTimestampMs, MacPenSample *out)
{
    // Search newest first; allow 1 ms for rounding differences.
    for (size_t i = 0; i < g_ring.size(); ++i) {
        const Entry &entry = g_ring[(g_next + g_ring.size() - 1 - i) % g_ring.size()];
        if (entry.ms == 0)
            break;
        const qint64 diff = qint64(entry.ms) - qint64(qtTimestampMs);
        if (diff >= -1 && diff <= 1) {
            *out = entry.sample;
            ++g_stats.matched;
            return true;
        }
    }
    ++g_stats.missed;
    return false;
}

MacPenStats macPenStats()
{
    return g_stats;
}
