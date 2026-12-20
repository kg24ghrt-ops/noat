// notebook_paper.frag
// Reference fragment shader for a hyper-realistic ruled notebook paper surface.
//
// NOTE: This GLSL is a reference asset shipped with the app. The stable Flutter
// engine on this channel does not expose runtime fragment shaders
// (FragmentShader.fromAsset is unavailable), so the Dart layer mirrors the same
// visual in CustomPaint (see lib/main.dart, PaperPainter). The shader source is
// kept so it travels with the app and can be loaded by a future engine that
// exposes runtime fragment shaders. It is NOT loaded at runtime.
//
// Uniforms:
//   u_resolution   viewport size (pixels)
//   u_line_spacing distance between ruled lines (pixels)
//   u_margin_x     x position of the red margin line (pixels)
//   u_hole_radius  radius of the punched binder holes (pixels)
//   u_crease       crease intensity (0..1)
//   u_edge         edge darkening intensity (0..1)
//   u_time         animation time (unused, reserved)

// Precision: mediump is sufficient for screen-space paper shading and is accepted
// by both OpenGL ES (Impeller OpenGLES backend) and Vulkan (Impeller Vulkan
// backend, where precision qualifiers are accepted but ignored).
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

// Ruled lines. Guards against spacing <= 0 (division/modulo by zero).
float ruled(in vec2 uv, float spacing) {
    if (spacing <= 0.0) {
        return 0.0;
    }
    float y = mod(uv.y * u_resolution.y, spacing);
    float line = smoothstep(0.0, 1.0, 1.2 - abs(y - spacing * 0.5) * 6.0);
    return line;
}

// Red margin line. mx is in pixels; x = uv.x * resolution.x is in pixels.
float marginLine(in vec2 uv, float mx) {
    float x = uv.x * u_resolution.x;
    return smoothstep(mx - 1.0, mx + 1.0, x) * (1.0 - smoothstep(mx + 1.0, mx + 3.0, x));
}

// Punched binder holes. Each hole is full strength at center (1.0) fading to
// 0.0 one pixel past the radius. smoothstep(edge0, edge1, x) requires edge0 <
// edge1; results are undefined otherwise, so edge0 = radius, edge1 = radius+1.
float holes(in vec2 uv) {
    vec2 p = uv * u_resolution;
    float d = 0.0;
    d += 1.0 - smoothstep(u_hole_radius, u_hole_radius + 1.0,
        length(p - vec2(0.18 * u_resolution.x, 0.10 * u_resolution.y)));
    d += 1.0 - smoothstep(u_hole_radius, u_hole_radius + 1.0,
        length(p - vec2(0.18 * u_resolution.x, 0.50 * u_resolution.y)));
    d += 1.0 - smoothstep(u_hole_radius, u_hole_radius + 1.0,
        length(p - vec2(0.18 * u_resolution.x, 0.90 * u_resolution.y)));
    return clamp(d, 0.0, 1.0);
}

// Crease band around x in [0.62, 0.94] of the page width.
float crease(in vec2 uv, float amount) {
    float x = uv.x;
    float c = 1.0 - smoothstep(0.62, 0.78, x) * amount;
    c *= 1.0 - smoothstep(0.78, 0.94, x) * amount * 0.5;
    return clamp(c, 0.0, 1.0);
}

// Edge vignette. r in [0, 1] from center to the corner radius scale.
float vignette(in vec2 uv, float amount) {
    vec2 d = uv - 0.5;
    float r = length(d) / 0.8;
    r = clamp(r, 0.0, 1.0);
    return 1.0 - smoothstep(0.0, 1.0, r) * amount;
}

void main() {
    vec2 uv = v_texCoord;
    // Guard against a zero viewport so no division/modulo by zero can occur.
    if (u_resolution.x <= 0.0 || u_resolution.y <= 0.0) {
        gl_FragColor = vec4(PAPER, 1.0);
        return;
    }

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

    // subtle grain / fiber noise (deterministic, clamped range)
    float noise = fract(sin(dot(uv, vec2(12.9898, 78.233))) * 43758.5453);
    color += noise * 0.015;
    color = clamp(color, 0.0, 1.0);

    gl_FragColor = vec4(color, 1.0);
}
