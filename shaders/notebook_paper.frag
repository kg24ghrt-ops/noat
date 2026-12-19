// notebook_paper.frag
// Reference fragment shader for a hyper-realistic ruled notebook paper surface.
// This GLSL is the reference implementation of the notebook paper surface. The
// Flutter build mirrors the same visual in Dart (CustomPaint) because the stable
// Flutter fragment-shader API does not expose FragmentShader.fromAsset on this
// channel. The file is shipped as an asset so the shader source travels with the
// app and can be loaded by a future engine that exposes runtime fragment shaders.
//
// Uniforms:
//   u_resolution   viewport size
//   u_line_spacing distance between ruled lines
//   u_margin_x     x position of the red margin line
//   u_hole_radius  radius of the punched binder holes
//   u_crease       crease intensity (0..1)
//   u_edge         edge darkening intensity (0..1)
//   u_time         animation time

#extension GL_OES_EGL_image_external : require
precision mediump float;

uniform vec2  u_resolution;
uniform float u_line_spacing;
uniform float u_margin_x;
uniform float u_hole_radius;
uniform float u_crease;
uniform float u_edge;
uniform float u_time;

varying vec2 v_texCoord;

const vec3 PAPER   = vec3(0.992, 0.984, 0.940); // warm off-white paper
const vec3 RULE    = vec3(0.72, 0.78, 0.92);   // ruled line blue
const vec3 MARGIN  = vec3(0.80, 0.20, 0.24);   // red margin line
const vec3 SHADOW  = vec3(0.0, 0.0, 0.0);

float ruled(in vec2 uv, float spacing) {
    float y = mod(uv.y * u_resolution.y, spacing);
    float line = smoothstep(0.0, 1.0, 1.2 - abs(y - spacing * 0.5) * 6.0);
    return line;
}

float marginLine(in vec2 uv, float mx) {
    float x = uv.x * u_resolution.x;
    return smoothstep(mx - 1.0, mx + 1.0, x) * (1.0 - smoothstep(mx + 1.0, mx + 3.0, x));
}

float holes(in vec2 uv) {
    vec2 p = uv * u_resolution;
    float d = 0.0;
    d += smoothstep(u_hole_radius + 1.0, u_hole_radius - 1.0, length(p - vec2(0.18 * u_resolution.x, 0.10 * u_resolution.y)));
    d += smoothstep(u_hole_radius + 1.0, u_hole_radius - 1.0, length(p - vec2(0.18 * u_resolution.x, 0.50 * u_resolution.y)));
    d += smoothstep(u_hole_radius + 1.0, u_hole_radius - 1.0, length(p - vec2(0.18 * u_resolution.x, 0.90 * u_resolution.y)));
    return d;
}

float crease(in vec2 uv, float amount) {
    float x = uv.x;
    float c = 1.0 - smoothstep(0.62, 0.78, x) * amount;
    c *= 1.0 - smoothstep(0.78, 0.94, x) * amount * 0.5;
    return c;
}

float vignette(in vec2 uv, float amount) {
    vec2 d = uv - 0.5;
    float r = length(d) / 0.8;
    return 1.0 - smoothstep(0.0, 1.0, r) * amount;
}

void main() {
    vec2 uv = v_texCoord;
    vec3 color = PAPER;

    // ruled lines
    float rule = ruled(uv, u_line_spacing);
    color = mix(color, RULE, rule * 0.55);

    // red margin line
    float mar = marginLine(uv, u_margin_x);
    color = mix(color, MARGIN, mar * 0.9);

    // punched binder holes (dst-out style)
    float h = holes(uv);
    color = mix(color, SHADOW, h * 0.95);

    // crease + edge lighting
    color *= crease(uv, u_crease);
    color *= vignette(uv, u_edge);

    // subtle grain / fiber noise
    float noise = fract(sin(dot(uv, vec2(12.9898, 78.233))) * 43758.5453);
    color += noise * 0.015;

    gl_FragColor = vec4(color, 1.0);
}
