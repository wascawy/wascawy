.pragma library
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Keeping panels from running into each other. Mischief only keeps each
// panel inside the window (GUIPanel::setPos); Wascawy also shrinks two
// panels docked to opposite edges (top and bottom, or left and right)
// together, just enough that they don't overlap, when the window is too
// small for both (never below `minScale`).

var gap = 8
var minScale = 0.5

// Where a panel sits at its full size: { x, y, w, h } from its docking
// (`right`, `bottom`), margins (`mx`, `my`) and size (`w`, `h`).
function placed(p, width, height) {
    return {
        x: p.right ? width - p.w - p.mx : p.mx,
        y: p.bottom ? height - p.h - p.my : p.my,
        w: p.w,
        h: p.h
    }
}

function overlaps(a0, a1, b0, b1) {
    return a0 < b1 && b0 < a1
}

// The scale (minScale..1) for panel `i` of `panels` in a width × height
// window.
function squeeze(panels, i, width, height) {
    var p = panels[i]
    if (!p || !p.visible)
        return 1
    var a = placed(p, width, height)
    var k = 1
    for (var j = 0; j < panels.length; ++j) {
        var q = panels[j]
        if (j === i || !q.visible)
            continue
        var b = placed(q, width, height)
        // One above the other in the same column: share the height.
        if (p.bottom !== q.bottom && overlaps(a.x, a.x + a.w, b.x, b.x + b.w))
            k = Math.min(k, (height - p.my - q.my - gap) / (a.h + b.h))
        // Side by side in the same row: share the width.
        if (p.right !== q.right && overlaps(a.y, a.y + a.h, b.y, b.y + b.h))
            k = Math.min(k, (width - p.mx - q.mx - gap) / (a.w + b.w))
    }
    return Math.max(minScale, Math.min(1, k))
}
