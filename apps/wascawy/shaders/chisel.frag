#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Chisel: marker edge profile around the swept nib quad.
layout(location = 0) in vec2 vPos;
layout(location = 1) in vec4 vQ01;
layout(location = 2) in vec4 vQ23;
layout(location = 3) in vec4 vSeg;
layout(location = 4) in vec2 vPress;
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
float segDist(vec2 q, vec2 a, vec2 b)
{
    vec2 ab = b - a;
    float l2 = dot(ab, ab);
    float t = l2 > 0.0 ? clamp(dot(q - a, ab) / l2, 0.0, 1.0) : 0.0;
    return length(q - a - ab * t);
}
void main()
{
    if (flags.x > 0.5 && (vPos.x < clip.x || vPos.y < clip.y || vPos.x >= clip.x + clip.z || vPos.y >= clip.y + clip.w))
        discard;
    vec2 c[4] = vec2[4](vQ01.xy, vQ01.zw, vQ23.xy, vQ23.zw);
    bool inside = false;
    for (int i = 0; i < 4; ++i) {
        vec2 a = c[i], b = c[(i + 1) % 4];
        if ((a.y > vPos.y) != (b.y > vPos.y) && vPos.x < a.x + (vPos.y - a.y) * (b.x - a.x) / (b.y - a.y))
            inside = !inside;
    }
    float d = 0.0;
    if (!inside)
        d = min(min(segDist(vPos, c[0], c[1]), segDist(vPos, c[1], c[2])), min(segDist(vPos, c[2], c[3]), segDist(vPos, c[3], c[0])));
    vec2 a = vSeg.xy, ab = vSeg.zw - vSeg.xy;
    float l2 = dot(ab, ab);
    float t = l2 > 0.0 ? clamp(dot(vPos - a, ab) / l2, 0.0, 1.0) : 0.0;
    float p = mix(vPress.x, vPress.y, t);
    float rad = pen.x * 0.5 * resp(pen.y, p) * misc.x;
    float profile = clamp((rad - d * misc.x + min(0.8, rad)) / 1.6, 0.0, 1.0);
    float density = resp(pen.z, p) * profile;
    if (density <= 0.0)
        discard;
    fragColor = color * density;
    gl_FragDepth = misc.y + density * (0.5 / 32768.0);
}
