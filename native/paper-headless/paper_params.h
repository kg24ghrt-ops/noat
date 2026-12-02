#ifndef NOAT_PAPER_PARAMS_H
#define NOAT_PAPER_PARAMS_H

// Single source of truth for the GLSL 'Params' uniform block (std140).
// Field order, types, and offsets MUST match shaders/paper_content.frag
// (and shaders/paper_wear.frag, which uses the identical 272-byte layout).
// Any change here must be mirrored in the GLSL block and vice versa.
// See DECISIONS.md "Regression gates" for the offset contract.

#include <cstddef>
#include <cstdint>

namespace noat {

struct alignas(16) Params {
    float paper_size_mm[2];   // 0-1
    float warmth;             // 2
    float fiber;              // 3
    float formation;          // 4
    float speckle;            // 5
    float tooth;              // 6
    float aniso;              // 7
    float rule_style;         // 8
    float rule_gap_mm;        // 9
    float rule_top_mm;        // 10
    float rule_weight_mm;     // 11
    float rule_ink_r;         // 12
    float rule_ink_g;         // 13
    float rule_ink_b;         // 14
    float margin_enabled;     // 15
    float margin_x_mm;        // 16
    float margin_ink_r;       // 17
    float margin_ink_g;       // 18
    float margin_ink_b;       // 19
    float print_fade;         // 20
    float light_az_deg;       // 21
    float light_el_deg;       // 22
    float light_intensity;    // 23
    float light_temp_k;       // 24
    float fill_intensity;     // 25
    float sheen;              // 26
    float exposure;           // 27
    float grain;              // 28
    float vignette;           // 29
    float content_seed;       // 30
    float graphite_amount;    // 31
    float graphite_darkness;  // 32
    float graphite_smudge;    // 33
    float graphite_eraser;    // 34
    float pen_amount;         // 35
    float pen_color_r;        // 36
    float pen_color_g;        // 37
    float pen_color_b;        // 38
    float pen_feather;        // 39
    float teacher_amount;     // 40
    float teacher_color_r;    // 41
    float teacher_color_g;    // 42
    float teacher_color_b;    // 43
    float teacher_marks;      // 44
    float smudge_amount;      // 45
    float eraser_amount;      // 46
    float quality;            // 47
    // ---- wear / sheet shape ----
    float curl_amount;        // 48
    float curl_freq;          // 49
    float corner_lift_amount; // 50
    float crease_amount;      // 51
    float crease_x;           // 52
    float crease_y;           // 53
    float crease_angle;       // 54
    float hole_style;         // 55
    float edge_style;         // 56
    float coffee_amount;      // 57
    float water_amount;       // 58
    float foxing_amount;      // 59
    float fingerprint_amount; // 60
    float pencil_smudge_amount; // 61
    float eraser_abrasion_amount; // 62
    float edge_aging_amount;  // 63
    float translucency_amount;// 64
};

static_assert(sizeof(Params) == 272, "Params must be 272 bytes (alignas(16) pads 260 to 272)");
static_assert(offsetof(Params, rule_ink_r) == 48, "rule_ink_r offset");
static_assert(offsetof(Params, margin_enabled) == 60, "margin_enabled offset");
static_assert(offsetof(Params, margin_ink_r) == 68, "margin_ink_r offset");
static_assert(offsetof(Params, print_fade) == 80, "print_fade offset");
static_assert(offsetof(Params, light_intensity) == 92, "light_intensity offset");
static_assert(offsetof(Params, pen_color_r) == 144, "pen_color_r offset");
static_assert(offsetof(Params, pen_feather) == 156, "pen_feather offset");
static_assert(offsetof(Params, teacher_color_r) == 164, "teacher_color_r offset");
static_assert(offsetof(Params, teacher_marks) == 176, "teacher_marks offset");

inline Params default_params() {
    Params p{};
    p.paper_size_mm[0] = 215.9f;
    p.paper_size_mm[1] = 279.4f;
    p.warmth = 0.45f;
    p.fiber = 0.90f;
    p.formation = 0.75f;
    p.speckle = 0.35f;
    p.tooth = 0.85f;
    p.aniso = 0.62f;
    p.rule_style = 0.0f;
    p.rule_gap_mm = 7.1f;
    p.rule_top_mm = 25.4f;
    p.rule_weight_mm = 0.22f;
    p.rule_ink_r = 0.62f;
    p.rule_ink_g = 0.76f;
    p.rule_ink_b = 0.85f;
    p.margin_enabled = 1.0f;
    p.margin_x_mm = 31.75f;
    p.margin_ink_r = 0.85f;
    p.margin_ink_g = 0.45f;
    p.margin_ink_b = 0.49f;
    p.print_fade = 0.38f;
    p.light_az_deg = 142.0f;
    p.light_el_deg = 27.0f;
    p.light_intensity = 1.05f;
    p.light_temp_k = 3450.0f;
    p.fill_intensity = 0.45f;
    p.sheen = 0.40f;
    p.exposure = 1.02f;
    p.grain = 0.22f;
    p.vignette = 0.38f;
    p.content_seed = 4321.0f;
    p.graphite_amount = 0.70f;
    p.graphite_darkness = 0.85f;
    p.graphite_smudge = 0.0f;
    p.graphite_eraser = 0.0f;
    p.pen_amount = 0.55f;
    p.pen_color_r = 0.10f;
    p.pen_color_g = 0.16f;
    p.pen_color_b = 0.24f;
    p.pen_feather = 0.50f;
    p.teacher_amount = 0.45f;
    p.teacher_color_r = 0.80f;
    p.teacher_color_g = 0.30f;
    p.teacher_color_b = 0.34f;
    p.teacher_marks = 1.0f;
    p.smudge_amount = 0.25f;
    p.eraser_amount = 0.15f;
    p.quality = 1.0f;
    // ---- wear / sheet shape defaults ----
    p.curl_amount = 0.0f;
    p.curl_freq = 0.02f;
    p.corner_lift_amount = 0.0f;
    p.crease_amount = 0.0f;
    p.crease_x = 107.95f;
    p.crease_y = 139.7f;
    p.crease_angle = 0.0f;
    p.hole_style = 0.0f;
    p.edge_style = 0.0f;
    p.coffee_amount = 0.0f;
    p.water_amount = 0.0f;
    p.foxing_amount = 0.0f;
    p.fingerprint_amount = 0.0f;
    p.pencil_smudge_amount = 0.0f;
    p.eraser_abrasion_amount = 0.0f;
    p.edge_aging_amount = 0.0f;
    p.translucency_amount = 0.0f;
    return p;
}

} // namespace noat

#endif // NOAT_PAPER_PARAMS_H
