#version 440
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// One round stamp: (dx, dy) runs from -1 to 1 across the quad. Coverage is
// anti-aliased over one screen pixel at the disc edge. Output is
// premultiplied, blended with (ONE, ONE_MINUS_SRC_ALPHA).

layout(location = 0) in vec3 v_data;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 mvp;
    vec4 color;
};

void main()
{
    float d = length(v_data.yz);
    float aa = max(fwidth(d), 1e-4);
    float coverage = 1.0 - smoothstep(1.0 - aa, 1.0, d);
    float alpha = v_data.x * coverage;
    fragColor = vec4(color.rgb * alpha, alpha);
}
