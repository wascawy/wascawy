// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import QtQuick

// Stand-in for the C++ PenPad (penpad.h): the same interface, no input.
Item {
    property real pressure: 0
    property real peak: 0
    property bool down: false
    property int source: 0
    property int samples: 0
    signal sample(real x, real y, real pressure, int phase)
    function resetPeak() {}
}
