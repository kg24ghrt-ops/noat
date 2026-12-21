#version 320 es
precision highp float;

#include <flutter/runtime_effect.glsl>

// notebook_paper.frag
// GPU-powered realistic notebook paper surface.
//
// Loaded at runtime via FragmentProgram.fromAsset('shaders/notebook_paper.frag').
// All uniforms use explicit layout locations; the Dart layer sets them by name
// (see lib/src/rendering/paper_shader.dart).
//
// Uniform locations:
//   0  u_viewport        vec2   viewport size in pixels
//   1  u_line_spacing    float  distance between ruled/grid lines (px, >0)
//   2  u_margin_x        float  x position of the red margin line (px)
//   3  u_style           float  0 = blank, 1 = ruled, 2 = grid
//   4  u_grain           float  paper fiber/grain intensity (0..1)
//   5  u_crease          float  center crease intensity (0..1)
//   6  u_edge            float  edge vignette intensity (0..1)
//   7  u_paper_color     vec3   base paper color (warm off-white)
//   8  u_rule_color      vec3   ruled/grid line color
//   9  u_margin_color    vec3   margin line color
//
// Built-in: FlutterFragCoord() returns the fragment coordinate in screen pixels.

layout(location = 0) uniform vec2 u_viewport;
layout(location = 1) uniform float u_line_spacing;
layout(location = 2) uniform float u_margin_x;
layout(location = 3) uniform float u_style;
layout(location = 4) uniform float u_grain;
layout(location = 5) uniform float u_crease;
layout(location = 6) uniform float u_edge;
layout(location = 7) uniform vec3 u_paper_color;
layout(location = 8) uniform vec3 u_rule_color;
layout(location = 9) uniform vec3 u_margin_color;

layout(location = 0) out vec4 fragColor;

// ---------------------------------------------------------------------------
// Deterministic hash / noise (no texture samples, no external dependencies).
// ---------------------------------------------------------------------------

float hash1(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float hash2(vec2 p) {
    return fract(cos(dot(p, vec2(263.1, 173.9))) * 98765.4321);
}

// Bilinear value noise.
float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = mix(hash1(i), hash1(i + vec2(1.0, 0.0)), f.x);
    float b = mix(hash1(i + vec2(0.0, 1.0)), hash1(i + vec2(1.0, 1.0)), f.x);
    return mix(a, b, f.y);
}

// Fractal brownian motion - layered noise for paper fiber.
float fbm(vec2 p) {
    float v = 0.0;
    float amp = 0.5;
    float freq = 1.0;
    for (int i = 0; i < 4; i++) {
        v += amp * noise(p * freq);
        freq *= 2.0;
        amp *= 0.5;
    }
    return v;
}

// Directional fiber noise - shifts one octave per channel to look like paper
// fibers rather than monochrome television static.
float fiber(vec2 p) {
    vec2 offset = vec2(0.0, 0.0);
    float r = 0.0;
    float amp = 0.6;
    float freq = 1.0;
    for (int i = 0; i < 3; i++) {
        r += amp * noise(p * freq + offset);
        offset += vec2(0.7, 0.3);
        freq *= 2.1;
        amp *= 0.5;
    }
    return r;
}

// ---------------------------------------------------------------------------
// Ruling.
// ---------------------------------------------------------------------------

// Thin line intensity centered on multiples of [spacing]. Width is ~1 pixel.
float lineBand(float coord, float spacing) {
    if (spacing <= 0.0) {
        return 0.0;
    }
    float d = abs(mod(coord + spacing * 0.5, spacing) - spacing * 0.5);
    return 1.0 - smoothstep(0.0, 1.2, d);
}

// Ruled lines: horizontal bands across the page.
float ruled(float y, float spacing) {
    return lineBand(y, spacing);
}

// Grid lines: horizontal and vertical bands.
float grid(float x, float y, float spacing) {
    return max(lineBand(x, spacing), lineBand(y, spacing));
}

// ---------------------------------------------------------------------------
// Surface features.
// ---------------------------------------------------------------------------

// Punched binder holes (subtle, three holes down the left side).
float binderHoles(vec2 p) {
    float d = 0.0;
    d += 1.0 - smoothstep(10.0, 11.0, length(p - vec2(0.18 * u_viewport.x, 0.10 * u_viewport.y)));
    d += 1.0 - smoothstep(10.0, 11.0, length(p - vec2(0.18 * u_viewport.x, 0.50 * u_viewport.y)));
    d += 1.0 - smoothstep(10.0, 11.0, length(p - vec2(0.18 * u_viewport.x, 0.90 * u_viewport.y)));
    return clamp(d, 0.0, 1.0);
}

// Center crease band.
float creaseBand(float x, float amount) {
    if (amount <= 0.0) {
        return 1.0;
    }
    float cx = u_viewport.x * 0.5;
    float w = u_viewport.x * 0.06;
    float d = abs(x - cx) / w;
    return 1.0 - amount * 0.06 * (1.0 - smoothstep(0.0, 1.0, d));
}

// Edge vignette.
float edgeVignette(vec2 p, float amount) {
    if (amount <= 0.0) {
        return 1.0;
    }
    vec2 d = p - u_viewport * 0.5;
    float r = length(d) / (length(u_viewport) * 0.55);
    r = clamp(r, 0.0, 1.0);
    return 1.0 - amount * 0.14 * smoothstep(0.0, 1.0, r);
}

// ---------------------------------------------------------------------------
// Main.
// ---------------------------------------------------------------------------

void main() {
    vec2 p = FlutterFragCoord();

    // Guard against a degenerate viewport.
    if (u_viewport.x <= 0.0 || u_viewport.y <= 0.0) {
        fragColor = vec4(u_paper_color, 1.0);
        return;
    }

    // Base paper color with subtle non-uniform tint variation.
    vec3 color = u_paper_color;
    float tint = 0.985 + 0.025 * hash2(p * 0.01);
    color *= tint;

    // Fine grain + directional paper fibers.
    float grain = fbm(p * 0.04) * 0.018 + fiber(p * 0.02) * 0.010;
    color += grain * u_grain;

    // Ruling.
    float rule = 0.0;
    if (u_style >= 1.0) {
        if (u_style >= 2.0) {
            rule = grid(p.x, p.y, u_line_spacing);
        } else {
            rule = ruled(p.y, u_line_spacing);
        }
    }
    color = mix(color, u_rule_color, rule * 0.5);

    // Red margin line (single vertical line at u_margin_x).
    float mDist = abs(p.x - u_margin_x);
    float mar = 1.0 - smoothstep(0.0, 1.4, mDist);
    color = mix(color, u_margin_color, mar * 0.9);

    // Binder holes (subtle).
    color = mix(color, vec3(0.0), binderHoles(p) * 0.5);

    // Depth: crease and edge vignette.
    color *= creaseBand(p.x, u_crease);
    color *= edgeVignette(p, u_edge);

    color = clamp(color, 0.0, 1.0);

    fragColor = vec4(color, 1.0);
}
