#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Mischief's pencil: opacity ramp to 5% inside the edge, noise strongest in
// the middle, correction against visible stamp circles. No depth.
layout(location = 0) in vec2 vPos;
layout(location = 1) in vec2 vCentre;
layout(location = 2) in vec2 vPr;
layout(location = 3) in vec2 vOut;
layout(location = 0) out vec4 fragColor;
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
float resp(float ratio, float p) { return ratio * (1.0 - p) + p; }
void main()
{
    if (flags.x > 0.5 && (vPos.x < clip.x || vPos.y < clip.y || vPos.x >= clip.x + clip.z || vPos.y >= clip.y + clip.w))
        discard;
    float d = length(vPos - vCentre) / vPr.y;
    vec2 posVec = vOut * d;
    float randNum = fract(sin(dot(posVec, vec2(12.9898, 78.233))) * 43758.5453);
    float noise = pen.w * (randNum - 0.5) * clamp(4.0 * (1.0 - d), 0.0, 1.0);
    float o = resp(pen.z, vPr.x) * clamp(0.95 - d + noise, 0.0, 1.0);
    if (misc.z > 0.5) {
        if (o <= 0.5)
            o = o * o * 2.0;
    } else if (o <= 0.35) {
        o = o * o * 2.85714;
    }
    if (o <= 0.0)
        discard;
    fragColor = color * o;
}
