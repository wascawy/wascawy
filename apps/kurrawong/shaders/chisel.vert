#version 440
// Chisel: a quad covering the area swept by the 45° nib between two points.
layout(location = 0) in vec2 base;
layout(location = 1) in vec2 extGeom;
layout(location = 2) in vec2 extPx;
layout(location = 3) in vec4 q01;   // swept quad corners 0, 1
layout(location = 4) in vec4 q23;   // corners 2, 3
layout(location = 5) in vec4 seg;   // centreline a.xy, b.xy
layout(location = 6) in vec2 press;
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
    vec4 misc;     // px per geom unit, depth band, strong (pencil), unused
    vec4 clip;     // x, y, w, h in geom units
    vec4 flags;    // has clip, AA pad (px), opacity (composite), unused
    vec4 paper[4]; // paper texture passes: (scale, alpha) pairs
    vec4 paperInfo; // pass count, strength, texture width, height
};
void main()
{
    vec2 p = base + extGeom + extPx * (flags.y / misc.x);
    vPos = p;
    vQ01 = q01;
    vQ23 = q23;
    vSeg = seg;
    vPress = press;
    gl_Position = mvp * vec4(p, 0.0, 1.0);
}
