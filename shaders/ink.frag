#version 320 es
precision highp float;

#include <flutter/runtime_effect.glsl>

// ink.frag
// GPU-powered ink stroke shader.
//
// Reuse the paper-fiber noise from notebook_paper.frag so ink grain lines up
// with the paper base. The shader is applied per-fragment over the stroke
// geometry issued by Canvas.drawVertices.
//
// NOTE: Flutter's runtime-effect vertex shader only passes the fragment
// coordinate (_fragCoord) to custom fragment shaders; per-vertex alpha/color
// from StrokeBuilder is NOT available here. So the soft anti-aliased edge is
// reconstructed in the fragment shader from per-stroke-segment uniforms:
//   u_center  : segment midpoint in viewport pixels
//   u_dir     : unit vector along the segment
//   u_halfwidth: stroke half width in pixels
// Coverage is the perpendicular distance to the segment's centerline, so the
// edge is soft and continuous across segment joins — live, finishing and baked
// ink are all drawn through the same shader and look the same.
//
// Finished ink is baked through this same shader (see InkCache) so the baked
// image matches the live/finishing strokes exactly.
//
// Uniform locations:
//   0  u_color      vec3   ink base color
//   1  u_opacity    float  uniform opacity (0..1)
//   2  u_viewport   vec2   viewport size in pixels (for noise scaling)
//   3  u_center     vec2   segment midpoint in pixels
//   4  u_dir        vec2   unit vector along the segment
//   5  u_halfwidth  float  stroke half width in pixels
//
// Built-in: FlutterFragCoord() returns the fragment coordinate in screen pixels.

layout(location = 0) uniform vec3 u_color;
layout(location = 1) uniform float u_opacity;
layout(location = 2) uniform vec2 u_viewport;
layout(location = 3) uniform vec2 u_center;
layout(location = 4) uniform vec2 u_dir;
layout(location = 5) uniform float u_halfwidth;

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

    // Guard against a degenerate viewport or stroke.
    if (u_viewport.x <= 0.0 || u_viewport.y <= 0.0 || u_halfwidth <= 0.0) {
        fragColor = vec4(0.0);
        return;
    }

    // Paper-fiber noise at this pixel, aligned with the paper shader. Stronger
    // than before so the shader's effect is clearly visible.
    float grain = fbm(p * 0.04) * 0.06 + fiber(p * 0.02) * 0.03;

    // Ink color modulated by paper fiber (absorbed-into-paper look).
    vec3 ink = u_color * (1.0 + grain * 0.8);
    ink = clamp(ink, 0.0, 1.0);

    // Soft edge + edge darkening from perpendicular distance to the segment
    // centerline: coverage is 1 on the centerline and falls to 0 at the stroke
    // edges, continuous across segment joins.
    vec2 offset = p - u_center;
    float along = dot(offset, u_dir);
    vec2 perpVec = offset - along * u_dir;
    float perp = length(perpVec);
    float coverage = 1.0 - smoothstep(u_halfwidth * 0.55, u_halfwidth, perp);
    coverage = clamp(coverage, 0.0, 1.0);

    // Darken toward the edges for a realistic soaked-into-paper look.
    ink = mix(ink, ink * 0.30, 1.0 - coverage);

    fragColor = vec4(ink, u_opacity * coverage);
}
