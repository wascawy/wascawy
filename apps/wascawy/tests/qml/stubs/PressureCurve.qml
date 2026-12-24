// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

pragma Singleton
import QtQuick

// Stand-in for the C++ PressureCurve singleton (pressurecurve.h), so the
// dialog's QML can be tested without the engine (tst_canvas covers the
// real one): points as given (the straight line when empty), and a
// straight-line curve.
QtObject {
    function normalized(p) { return p && p.length >= 4 ? Array.from(p) : [0, 0, 1, 1] }
    function samples(p, n) {
        const out = []
        for (let i = 0; i < n; ++i)
            out.push(i / (n - 1))
        return out
    }
}
