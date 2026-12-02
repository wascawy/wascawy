#version 440
// Pencil stamp: an axis-aligned square cell (in geom units) per stamp.
layout(location = 0) in vec2 base;
layout(location = 1) in vec2 extGeom;
layout(location = 2) in vec2 centre;
layout(location = 3) in vec2 pr;    // pressure, radius (geom units)
layout(location = 0) out vec2 vPos;
layout(location = 1) out vec2 vCentre;
layout(location = 2) out vec2 vPr;
layout(location = 3) out vec2 vOut; // output pixel position, y up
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
    vec2 p = base + extGeom;
    vPos = p;
    vCentre = centre;
    vPr = pr;
    vOut = (toOut * vec4(p, 0.0, 1.0)).xy;
    gl_Position = mvp * vec4(p, 0.0, 1.0);
}
