#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Pencil stamp, one instance per stamp: an axis-aligned square cell (in
// geom units) around the stamp centre.
layout(location = 0) in vec4 stamp; // centre x, y, pressure, radius (geom units)
layout(location = 0) out vec2 vPos;
layout(location = 1) out vec2 vCentre;
layout(location = 2) out vec2 vPr;
layout(location = 3) out vec2 vOut; // output pixel position, y up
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
// Quad corner for each of the six vertices (two triangles 0 1 2, 0 2 3).
const int kCorner[6] = int[6](0, 1, 2, 0, 2, 3);
const vec2 kSign[4] = vec2[4](vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0));
void main()
{
    vec2 p = stamp.xy + kSign[kCorner[gl_VertexIndex]] * stamp.w;
    vPos = p;
    vCentre = stamp.xy;
    vPr = stamp.zw;
    vOut = (toOut * vec4(p, 0.0, 1.0)).xy;
    gl_Position = mvp * vec4(p, 0.0, 1.0);
}
