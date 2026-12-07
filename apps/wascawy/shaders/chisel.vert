#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Chisel, one instance per segment: the bounding box of the area swept by
// the 45° nib from point a to b, extended by the brush radius (geom units)
// plus anti-aliasing room (pixels, converted with the current zoom).
layout(location = 0) in vec3 a;     // x, y, pressure
layout(location = 1) in vec3 b;
layout(location = 0) out vec2 vPos;
layout(location = 1) out vec4 vQ01;
layout(location = 2) out vec4 vQ23;
layout(location = 3) out vec4 vSeg;
layout(location = 4) out vec2 vPress;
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
float resp(float ratio, float p) { return ratio * (1.0 - p) + p; }
float radius(float p) { return pen.x * 0.5 * resp(pen.y, p); }
// Nib half-length for radius r in output pixels: 3 r, shortened below
// 0.8 px, a dot at 0.32 px (as geometry.rs chisel_half_length).
float halfLength(float r)
{
    if (r >= 0.8)
        return 3.0 * r;
    if (r * 2.5 <= 0.8)
        return 0.0;
    return 3.0 * r + 2.0 * (r - 0.8);
}
// Offset of the nib's ends along each axis, in geom units.
float nib(float p) { return halfLength(radius(p) * misc.w) / misc.w * 0.70710678118654752; }
void main()
{
    int c = corner(gl_VertexIndex);
    vec2 s = cornerSign(c);
    float la = nib(a.z), lb = nib(b.z);
    vec2 q0 = a.xy + la, q1 = b.xy + lb, q2 = b.xy - lb, q3 = a.xy - la;
    vec2 lo = min(min(q0, q1), min(q2, q3)), hi = max(max(q0, q1), max(q2, q3));
    float r = max(radius(a.z), radius(b.z));
    vec2 base = vec2(s.x < 0.0 ? lo.x : hi.x, s.y < 0.0 ? lo.y : hi.y);
    vec2 p = base + s * r + s * (flags.y / misc.x);
    vPos = p;
    vQ01 = vec4(q0, q1);
    vQ23 = vec4(q2, q3);
    vSeg = vec4(a.xy, b.xy);
    vPress = vec2(a.z, b.z);
    gl_Position = mvp * vec4(p, 0.0, 1.0);
}
