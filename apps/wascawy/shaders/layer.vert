#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// A cached layer drawn under a transform (while a redraw for a new view
// is in progress): the unit square is the layer texture, `mvp` maps it to
// clip space. misc.z is 1 if framebuffer rows run bottom to top.
layout(location = 0) in vec2 uv;
layout(location = 0) out vec2 vUv;
layout(std140, binding = 0) uniform U {
    mat4 mvp;      // geom -> clip space
    mat4 toOut;    // geom -> output pixels (y up)
    vec4 color;    // premultiplied pen colour
    vec4 pen;      // size, size ratio, opacity ratio, noise
    vec4 misc;     // px per geom unit, depth band, strong (pencil), nib scale (chisel)
    vec4 clip;     // x, y, w, h in geom units
    vec4 flags;    // has clip, AA pad (px), opacity (composite), unused
    vec4 paper[4]; // paper texture passes: (scale, alpha) pairs
    vec4 paperInfo; // pass count, strength, texture width, height
};
void main()
{
    vUv = misc.z > 0.5 ? uv : vec2(uv.x, 1.0 - uv.y);
    gl_Position = mvp * vec4(uv, 0.0, 1.0);
}
