#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Paper texture (gfxRenderPaper): passes at several scales, mipmapped,
// tinted by the paper colour, then mixed with a flat pass by 1 − strength.
// Texture coordinates are output pixels (y up) over the texture size, with
// rows flipped: v = 1 − t.
layout(location = 0) out vec4 fragColor;
layout(binding = 1) uniform sampler2D paperTex;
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
    // misc: output width, height, framebuffer is y-up (1) or not (0).
    vec2 g = vec2(gl_FragCoord.x, misc.z > 0.5 ? gl_FragCoord.y : misc.y - gl_FragCoord.y);
    vec2 texSize = paperInfo.zw;
    vec3 c = vec3(0.0);
    int count = int(paperInfo.x);
    for (int i = 0; i < count; ++i) {
        vec2 pass = (i % 2 == 0) ? paper[i / 2].xy : paper[i / 2].zw;
        float k = pass.x;
        vec2 st = g / texSize * k;
        vec3 texel = textureLod(paperTex, vec2(st.x, 1.0 - st.y), log2(max(k, 1.0))).rgb * color.rgb;
        c = i == 0 ? texel : mix(c, texel, pass.y);
    }
    vec3 flatPass = textureLod(paperTex, vec2(0.0, 1.0), 0.0).rgb * color.rgb;
    c = mix(c, flatPass, 1.0 - paperInfo.y);
    fragColor = vec4(c, 1.0);
}
