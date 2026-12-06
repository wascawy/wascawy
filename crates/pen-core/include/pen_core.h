// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// C interface to the pen-core Rust crate (crates/pen-core/src/lib.rs).
#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Opaque handle to the Rust `Canvas`.
typedef struct PenCoreCanvas PenCanvasHandle;

// Each vertex is 5 floats: x, y, alpha, dx, dy. Six vertices per stamp.
enum { PEN_FLOATS_PER_VERTEX = 5 };

PenCanvasHandle *pen_canvas_new(void);
void pen_canvas_free(PenCanvasHandle *c);
void pen_canvas_set_brush(PenCanvasHandle *c, float size, float size_min, float opacity,
                          float opacity_min);
// Smoothing passes for strokes (Mischief's curve-fit level), default 3.
void pen_canvas_set_smoothing(PenCanvasHandle *c, uint32_t passes);
// Vertex floats before this index belong to finished strokes and won't
// change until pen_canvas_clear (which bumps the generation).
size_t pen_canvas_stable_len(PenCanvasHandle *c);
void pen_stroke_begin(PenCanvasHandle *c, float x, float y, float pressure);
void pen_stroke_add(PenCanvasHandle *c, float x, float y, float pressure);
void pen_stroke_end(PenCanvasHandle *c);
void pen_canvas_clear(PenCanvasHandle *c);
// Valid until the next call that changes the canvas.
const float *pen_canvas_vertices(PenCanvasHandle *c, size_t *len);
size_t pen_canvas_stamp_count(PenCanvasHandle *c);
uint64_t pen_canvas_generation(PenCanvasHandle *c);

#ifdef __cplusplus
}
#endif
