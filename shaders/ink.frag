#version 320 es
precision highp float;

#include <flutter/runtime_effect.glsl>

// ink.frag
// GPU-powered ink stroke shader.
//
// Reuse the paper-fiber noise from notebook_paper.frag so ink grain lines up
// with the paper base. The shader is applied per-fragment over the stroke
// geometry issued by Canvas.drawVertices. Vertex alpha (left edge 0, center
// full, right edge 0, interpolated by the GPU) provides soft anti-aliased
// edges; this shader modulates the ink color with paper-fiber noise for a
// realistic absorbed-into-paper look.
//
// Uniform locations:
//   0  u_color     vec3   ink base color
//   1  u_opacity   float  uniform opacity (0..1)
//   2  u_viewport  vec2   viewport size in pixels (for noise scaling)
//
// Built-in: FlutterFragCoord() returns the fragment coordinate in screen pixels.

layout(location = 0) uniform vec3 u_color;
layout(location = 1) uniform float u_opacity;
layout(location = 2) uniform vec2 u_viewport;

layout(location = 0) out vec4 fragColor;

// ---------------------------------------------------------------------------
// Deterministic hash / noise (mirrors notebook_paper.frag so grain aligns).
// ---------------------------------------------------------------------------

float hash1(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float hash2(vec2 p) {
    return fract(cos(dot(p, vec2(263.1, 173.9))) * 98765.4321);
}

float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = mix(hash1(i), hash1(i + vec2(1.0, 0.0)), f.x);
    float b = mix(hash1(i + vec2(0.0, 1.0)), hash1(i + vec2(1.0, 1.0)), f.x);
    return mix(a, b, f.y);
}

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
// Main.
// ---------------------------------------------------------------------------

void main() {
    vec2 p = FlutterFragCoord();

    // Guard against a degenerate viewport.
    if (u_viewport.x <= 0.0 || u_viewport.y <= 0.0) {
        fragColor = vec4(0.0);
        return;
    }

    // Paper-fiber noise at this pixel, aligned with the paper shader.
    float grain = fbm(p * 0.04) * 0.018 + fiber(p * 0.02) * 0.010;

    // Ink color modulated by paper fiber (absorbed-into-paper look).
    vec3 ink = u_color * (1.0 + grain * 0.5);
    ink = clamp(ink, 0.0, 1.0);

    // Edge darkening: slightly darken toward the stroke edges for realism.
    // The soft-edge coverage comes from interpolated vertex alpha (edges 0,
    // center full), applied by the GPU across each triangle.
    fragColor = vec4(ink, u_opacity);
}
