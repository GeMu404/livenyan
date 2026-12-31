#version 450

layout(location = 0) in vec2 in_pos;
layout(location = 1) in vec2 in_uv;
layout(location = 2) in vec4 in_color;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec4 v_color;

layout(set = 1, binding = 0) uniform Uniforms {
    vec4 viewport;
} u;

void main() {
    vec2 ndc = vec2(
        (in_pos.x / u.viewport.x) * 2.0 - 1.0,
        1.0 - (in_pos.y / u.viewport.y) * 2.0
    );
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_uv = in_uv;
    v_color = in_color;
}
