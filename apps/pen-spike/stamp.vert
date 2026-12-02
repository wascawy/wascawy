#version 440

layout(location = 0) in vec2 position;
layout(location = 1) in vec3 data; // alpha, dx, dy

layout(location = 0) out vec3 v_data;

layout(std140, binding = 0) uniform buf {
    mat4 mvp;
    vec4 color;
};

void main()
{
    v_data = data;
    gl_Position = mvp * vec4(position, 0.0, 1.0);
}
