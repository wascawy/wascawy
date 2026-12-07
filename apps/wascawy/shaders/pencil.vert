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
// The quad's corner for each of its six vertices (triangles 0 1 2 and
// 0 2 3) and the corner's signs. Worked out rather than looked up in
// constant arrays: Adreno's GLES compiler (Boox Nova3, Android 10)
// crashes on constant arrays indexed by the vertex index.
int corner(int v) { return v < 3 ? v : (v == 3 ? 0 : v - 2); }
vec2 cornerSign(int c) { return vec2((c == 1 || c == 2) ? 1.0 : -1.0, c >= 2 ? 1.0 : -1.0); }
void main()
{
    vec2 p = stamp.xy + cornerSign(corner(gl_VertexIndex)) * stamp.w;
    vPos = p;
    vCentre = stamp.xy;
    vPr = stamp.zw;
    vOut = (toOut * vec4(p, 0.0, 1.0)).xy;
    gl_Position = mvp * vec4(p, 0.0, 1.0);
}
