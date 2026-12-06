.pragma library
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Default brush and eraser slots and the preset strokes offered in the
// brush panel. kind: 0 marker, 1 pencil, 2 chisel. size in screen pixels;
// sizeMin/opacityMin: pressure sensitivity (0 none .. 1 full).
function b(kind, size, sizeMin, opacity, opacityMin, noise) {
    return { kind: kind, size: size, sizeMin: sizeMin, opacity: opacity, opacityMin: opacityMin, noise: noise || 0 }
}

var brushes = [
    b(1, 5, 1, 0.3, 0, 0.2),
    b(0, 16, 0.6, 1, 0),
    b(1, 34, 0.5, 0.25, 0, 0.6),
    b(0, 10, 1, 0.8, 1),
    b(0, 28, 0.3, 0.45, 0),
    b(2, 22, 0.5, 1, 0)
]

var erasers = [
    b(0, 30, 0, 1, 0),
    b(1, 30, 0.5, 0.4, 0, 0.3),
    b(0, 20, 0.5, 0.6, 0),
    b(2, 24, 0.3, 1, 0),
    b(0, 60, 0, 1, 0),
    b(1, 12, 1, 1, 0, 0.2)
]

var presets = [
    b(1, 4, 1, 0.5, 0, 0.2), b(1, 12, 0.6, 0.6, 0, 0.6), b(1, 22, 0.5, 0.6, 0, 1),
    b(1, 6, 1, 0.25, 0, 0.2), b(1, 16, 0.6, 0.3, 0, 0.6), b(1, 26, 0.5, 0.3, 0, 1),
    b(0, 5, 1, 1, 0), b(0, 16, 0.5, 1, 0), b(0, 24, 0.3, 1, 0),
    b(0, 20, 0.2, 0.3, 0), b(0, 20, 0.2, 0.5, 0), b(0, 20, 0.5, 1, 1),
    b(2, 10, 0.8, 0.7, 0.8), b(2, 18, 0.5, 1, 0), b(2, 24, 0.2, 1, 0)
]
