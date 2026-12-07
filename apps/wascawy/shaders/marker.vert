#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Marker segment quad, one instance per segment: from point a to b,
// extended by the brush radius (geom units) along and across the segment,
// plus anti-aliasing room (pixels, converted with the current zoom).
layout(location = 0) in vec3 a;     // x, y, pressure
layout(location = 1) in vec3 b;
layout(location = 0) out vec2 vPos;
layout(location = 1) out vec4 vSeg;
layout(location = 2) out vec2 vPress;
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
void main()
{
    int c = corner(gl_VertexIndex);
    vec2 s = cornerSign(c);
    vec2 ab = b.xy - a.xy;
    float len = length(ab);
    vec2 d = len > 0.0 ? ab / len : vec2(1.0, 0.0);
    vec2 n = vec2(-d.y, d.x);
    vec2 dir = d * s.x + n * s.y;
    float r = max(radius(a.z), radius(b.z));
    vec2 base = (c == 1 || c == 2) ? b.xy : a.xy;
    vec2 p = base + dir * r + dir * (flags.y / misc.x);
    vPos = p;
    vSeg = vec4(a.xy, b.xy);
    vPress = vec2(a.z, b.z);
    gl_Position = mvp * vec4(p, 0.0, 1.0);
}
