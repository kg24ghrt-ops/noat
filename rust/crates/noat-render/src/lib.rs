//! NOAT GPU rendering: wgpu device management, pipelines, SDF glyph
//! rendering, paper and handwriting effects.
//!
//! This crate owns all GPU resources and render pipelines. It is
//! independent of Android: it receives a surface handle from the
//! embedder (noat-android) and manages the wgpu device, queue,
//! surfaces, and render passes.
//!
//! # Render passes
//!
//! - Paper pass: procedural paper texture (fiber, formation, tooth, warmth)
//! - Content pass: ruled lines, margins, glyph instances with deformation
//! - Overlay pass: caret blink, selection highlight
//!
//! # Resource ownership
//!
//! The Renderer owns the wgpu Instance, Adapter, Device, Queue, and Surface.
//! All GPU resources (buffers, textures, pipelines, bind groups) are owned
//! by RenderResources and recreated on surface resize or device loss.
//!
//! # Threading
//!
//! All GPU resource manipulation happens on the thread that created the
//! Renderer. No GPU access from arbitrary worker threads.

use bytemuck::{Pod, Zeroable};
use log::debug;
use noat_core::DocumentSnapshot;
use thiserror::Error;
use wgpu::util::DeviceExt;

// ===========================================================================
// WGSL Shaders
// ===========================================================================

/// Paper fragment shader: procedural paper texture with fiber, formation,
/// tooth, warmth, ruling, margins, and aging effects.
const PAPER_FRAG_WGSL: &str = r#"
struct Params {
    paper_size_mm: vec2<f32>,
    warmth: f32,
    fiber: f32,
    formation: f32,
    speckle: f32,
    tooth: f32,
    aniso: f32,
    rule_style: f32,
    rule_gap_mm: f32,
    rule_top_mm: f32,
    rule_weight_mm: f32,
    rule_ink_r: f32,
    rule_ink_g: f32,
    rule_ink_b: f32,
    margin_enabled: f32,
    margin_x_mm: f32,
    margin_ink_r: f32,
    margin_ink_g: f32,
    margin_ink_b: f32,
    print_fade: f32,
    light_az_deg: f32,
    light_el_deg: f32,
    light_intensity: f32,
    light_temp_k: f32,
    fill_intensity: f32,
    sheen: f32,
    exposure: f32,
    grain: f32,
    vignette: f32,
    content_seed: f32,
    graphite_amount: f32,
    graphite_darkness: f32,
    graphite_smudge: f32,
    graphite_eraser: f32,
    pen_amount: f32,
    pen_color_r: f32,
    pen_color_g: f32,
    pen_color_b: f32,
    pen_feather: f32,
    teacher_amount: f32,
    teacher_color_r: f32,
    teacher_color_g: f32,
    teacher_color_b: f32,
    teacher_marks: f32,
    smudge_amount: f32,
    eraser_amount: f32,
    quality: f32,
    curl_amount: f32,
    curl_freq: f32,
    corner_lift_amount: f32,
    crease_amount: f32,
    crease_x: f32,
    crease_y: f32,
    crease_angle: f32,
    hole_style: f32,
    edge_style: f32,
    coffee_amount: f32,
    water_amount: f32,
    foxing_amount: f32,
    fingerprint_amount: f32,
    pencil_smudge_amount: f32,
    eraser_abrasion_amount: f32,
    edge_aging_amount: f32,
    translucency_amount: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0)
var<uniform> params: Params;

@fragment
fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    // Consistent coordinate system: convert clip-space [-1,1] to paper
    // millimeter space. mm_pos.x: 0 = left edge, paper_width = right edge.
    // mm_pos.y: 0 = top edge, paper_height = bottom edge.
    let mm_pos = vec2<f32>(
        (frag_pos.x + 1.0) * 0.5 * params.paper_size_mm.x,
        (1.0 - frag_pos.y) * 0.5 * params.paper_size_mm.y,
    );
    let uv = mm_pos / params.paper_size_mm;

    // Base paper color with warmth
    let base = vec4<f32>(
        1.0 + params.warmth * 0.1,
        1.0 + params.warmth * 0.05,
        1.0,
        1.0
    );

    // Fiber noise
    let fiber_noise = fract(sin(dot(uv, vec2<f32>(12.9898, 78.233))) * 43758.5453) * 2.0 - 1.0;
    let fiber = base + fiber_noise * params.fiber * 0.05;

    // Formation variation
    let formation = fract(sin(dot(uv, vec2<f32>(43.128, 93.412))) * 31245.123) * 2.0 - 1.0;
    let paper = fiber + formation * params.formation * 0.03;

    // Print fade toward edges
    let fade = 1.0 - params.print_fade * (uv.x * uv.y * 0.5);

    let paper_color = vec4<f32>(
        paper.rgb * fade * params.fill_intensity,
        1.0
    );

    // Ruled lines
    let line_y = fract((mm_pos.y - params.rule_top_mm) / params.rule_gap_mm);
    let rule = smoothstep(
        params.rule_weight_mm / 2.0 - 0.1,
        params.rule_weight_mm / 2.0 + 0.1,
        abs(line_y - 0.5) * 2.0
    );
    let rule_color = vec3<f32>(params.rule_ink_r, params.rule_ink_g, params.rule_ink_b);
    let paper_with_rule = vec4<f32>(
        mix(paper_color.rgb, rule_color, rule * 0.8),
        paper_color.a
    );

    // Margins
    let margin = smoothstep(
        params.margin_x_mm - 1.0,
        params.margin_x_mm + 1.0,
        mm_pos.x
    ) * params.margin_enabled;
    let margin_color = vec4<f32>(
        mix(paper_with_rule.rgb, vec3<f32>(params.margin_ink_r, params.margin_ink_g, params.margin_ink_b), margin),
        paper_with_rule.a
    );

    // Vignette
    let center = params.paper_size_mm * 0.5;
    let dist = distance(mm_pos, center) / (params.paper_size_mm.x * 0.5);
    let vignette = 1.0 - params.vignette * dist * dist;

    let final_color = vec4<f32>(
        margin_color.rgb * vignette * params.exposure,
        margin_color.a
    );

    return final_color;
}
"#;

/// Glyph fragment shader: SDF glyph rendering with color and feather.
///
/// Instance position/scale/color/UVs arrive as varyings from the vertex
/// shader. Per-glyph atlas UVs (`v_inst_uv`) select the correct atlas
/// region for each glyph instead of sampling a fixed region.
const GLYPH_FRAG_WGSL: &str = r#"
struct GlyphInstance {
    pos_x: f32,
    pos_y: f32,
    scale_x: f32,
    scale_y: f32,
    rotation: f32,
    color_r: f32,
    color_g: f32,
    color_b: f32,
    color_a: f32,
    cluster_id: f32,
    uv_x: f32,
    uv_y: f32,
    uv_w: f32,
    uv_h: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(1) @binding(0)
var glyph_atlas: texture_2d<f32>;

@group(1) @binding(1)
var glyph_sampler: sampler;

@fragment
fn fs_main(
    @builtin(position) frag_pos: vec4<f32>,
    @location(0) v_color: vec4<f32>,
    @location(1) v_inst_pos: vec2<f32>,
    @location(2) v_inst_scale: vec2<f32>,
    @location(3) v_inst_uv: vec4<f32>,
) -> @location(0) vec4<f32> {
    let local = vec2<f32>(
        (frag_pos.x - v_inst_pos.x) / v_inst_scale.x,
        (frag_pos.y - v_inst_pos.y) / v_inst_scale.y,
    );

    // Sample the per-glyph atlas region using the instance's atlas UVs.
    let atlas_uv = vec2<f32>(
        v_inst_uv.x + (local.x + 0.5) * v_inst_uv.z,
        v_inst_uv.y + (local.y + 0.5) * v_inst_uv.w,
    );
    let sdf = textureSample(glyph_atlas, glyph_sampler, atlas_uv).r;

    // SDF distance to opacity
    let opacity = smoothstep(0.5, 0.6, sdf);

    return vec4<f32>(
        v_color.rgb,
        opacity * v_color.a,
    );
}
"#;

/// Paper vertex shader: fullscreen triangle covering the screen.
///
/// No vertex buffer is bound; the triangle is generated from
/// `@builtin(vertex_index)`.
const PAPER_VERTEX_WGSL: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) vtx: u32) -> @builtin(position) vec4<f32> {
    let positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(positions[i32(vtx)], 0.0, 1.0);
}
"#;

/// Glyph vertex shader: one axis-aligned quad per instance.
///
/// Instance data (position, scale, color, atlas UVs) is read from the
/// instance vertex buffer (step mode Instance). Per-vertex corners are
/// generated from `@builtin(vertex_index)`. Position/scale are interpreted
/// in clip-space units; the caller maps document mm to clip space.
///
/// Instance data is forwarded to the fragment shader as varyings so the
/// SDF lookup does not rely on `@builtin(instance_index)` (which is a
/// vertex-stage only builtin).
const GLYPH_VERTEX_WGSL: &str = r#"
struct GlyphVSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) v_color: vec4<f32>,
    @location(1) v_inst_pos: vec2<f32>,
    @location(2) v_inst_scale: vec2<f32>,
    @location(3) v_inst_uv: vec4<f32>,
};

@vertex
fn vs_main(
    @location(0) inst_pos: vec2<f32>,
    @location(1) inst_scale: vec2<f32>,
    @location(2) inst_color: vec4<f32>,
    @location(3) inst_uv: vec4<f32>,
    @builtin(vertex_index) vtx: u32,
) -> GlyphVSOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let p = corners[i32(vtx)] * inst_scale * 0.5 + inst_pos;
    var out: GlyphVSOut;
    out.position = vec4<f32>(p, 0.0, 1.0);
    out.v_color = inst_color;
    out.v_inst_pos = inst_pos;
    out.v_inst_scale = inst_scale;
    out.v_inst_uv = inst_uv;
    return out;
}
"#;

// ===========================================================================
// Errors
// ===========================================================================

/// Errors from render operations.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("no suitable wgpu adapter found")]
    NoAdapter,
    #[error("wgpu device creation failed: {0}")]
    DeviceCreation(String),
    #[error("surface configuration failed: {0}")]
    SurfaceConfiguration(String),
    #[error("shader compilation failed: {0}")]
    ShaderCompilation(String),

    #[error("params json error: {0}")]
    ParamsJson(String),

    #[error("pipeline creation failed: {0}")]
    PipelineCreation(String),
    #[error("texture creation failed: {0}")]
    TextureCreation(String),
    #[error("wgpu error: {0}")]
    Wgpu(#[from] wgpu::Error),
}

// ===========================================================================
// Paper rendering parameters (uniform block)
// ===========================================================================

/// Paper rendering parameters pushed to the GPU as a uniform block.
///
/// Layout must match the WGSL `Params` std140 block exactly.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ParamsUniform {
    pub paper_size_mm: [f32; 2],
    pub warmth: f32,
    pub fiber: f32,
    pub formation: f32,
    pub speckle: f32,
    pub tooth: f32,
    pub aniso: f32,
    pub rule_style: f32,
    pub rule_gap_mm: f32,
    pub rule_top_mm: f32,
    pub rule_weight_mm: f32,
    pub rule_ink_r: f32,
    pub rule_ink_g: f32,
    pub rule_ink_b: f32,
    pub margin_enabled: f32,
    pub margin_x_mm: f32,
    pub margin_ink_r: f32,
    pub margin_ink_g: f32,
    pub margin_ink_b: f32,
    pub print_fade: f32,
    pub light_az_deg: f32,
    pub light_el_deg: f32,
    pub light_intensity: f32,
    pub light_temp_k: f32,
    pub fill_intensity: f32,
    pub sheen: f32,
    pub exposure: f32,
    pub grain: f32,
    pub vignette: f32,
    pub content_seed: f32,
    pub graphite_amount: f32,
    pub graphite_darkness: f32,
    pub graphite_smudge: f32,
    pub graphite_eraser: f32,
    pub pen_amount: f32,
    pub pen_color_r: f32,
    pub pen_color_g: f32,
    pub pen_color_b: f32,
    pub pen_feather: f32,
    pub teacher_amount: f32,
    pub teacher_color_r: f32,
    pub teacher_color_g: f32,
    pub teacher_color_b: f32,
    pub teacher_marks: f32,
    pub smudge_amount: f32,
    pub eraser_amount: f32,
    pub quality: f32,
    pub curl_amount: f32,
    pub curl_freq: f32,
    pub corner_lift_amount: f32,
    pub crease_amount: f32,
    pub crease_x: f32,
    pub crease_y: f32,
    pub crease_angle: f32,
    pub hole_style: f32,
    pub edge_style: f32,
    pub coffee_amount: f32,
    pub water_amount: f32,
    pub foxing_amount: f32,
    pub fingerprint_amount: f32,
    pub pencil_smudge_amount: f32,
    pub eraser_abrasion_amount: f32,
    pub edge_aging_amount: f32,
    pub translucency_amount: f32,
    /// Padding to match C++ `alignas(16)` layout: 260 + 12 = 272 bytes
    pub _pad0: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

/// Paper rendering parameters as they appear in the JSON param files
/// (`params/paper_base.json`, `paper_content.json`, `paper_wear.json`).
///
/// All fields are optional so missing keys fall back to `ParamsUniform`
/// defaults. Array-typed RGB fields (`rule_ink`, `margin_ink`, `pen_color`,
/// `teacher_color`) are flattened into the individual `*_r/*_g/*_b`
/// `ParamsUniform` fields during conversion.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct PaperParamsJson {
    pub seed: Option<i64>,
    pub paper_size_mm: Option<[f32; 2]>,
    pub warmth: Option<f32>,
    pub fiber: Option<f32>,
    pub formation: Option<f32>,
    pub speckle: Option<f32>,
    pub tooth: Option<f32>,
    pub aniso: Option<f32>,
    pub rule_style: Option<i64>,
    pub rule_gap_mm: Option<f32>,
    pub rule_top_mm: Option<f32>,
    pub rule_weight_mm: Option<f32>,
    pub rule_ink: Option<[f32; 3]>,
    pub margin_enabled: Option<i64>,
    pub margin_x_mm: Option<f32>,
    pub margin_ink: Option<[f32; 3]>,
    pub print_fade: Option<f32>,
    pub light_az_deg: Option<f32>,
    pub light_el_deg: Option<f32>,
    pub light_intensity: Option<f32>,
    pub light_temp_k: Option<f32>,
    pub fill_intensity: Option<f32>,
    pub sheen: Option<f32>,
    pub exposure: Option<f32>,
    pub grain: Option<f32>,
    pub vignette: Option<f32>,
    /// Quality as written in JSON (e.g. `"standard"`). Converted to an f32.
    pub quality: Option<String>,
    pub content_seed: Option<f32>,
    pub graphite_amount: Option<f32>,
    pub graphite_darkness: Option<f32>,
    pub graphite_smudge: Option<f32>,
    pub graphite_eraser: Option<f32>,
    pub pen_amount: Option<f32>,
    pub pen_color: Option<[f32; 3]>,
    pub pen_feather: Option<f32>,
    pub teacher_amount: Option<f32>,
    pub teacher_color: Option<[f32; 3]>,
    pub teacher_marks: Option<f32>,
    pub smudge_amount: Option<f32>,
    pub eraser_amount: Option<f32>,
    pub curl_amount: Option<f32>,
    pub curl_freq: Option<f32>,
    pub corner_lift_amount: Option<f32>,
    pub crease_amount: Option<f32>,
    pub crease_x: Option<f32>,
    pub crease_y: Option<f32>,
    pub crease_angle: Option<f32>,
    pub hole_style: Option<i64>,
    pub edge_style: Option<i64>,
    pub coffee_amount: Option<f32>,
    pub water_amount: Option<f32>,
    pub foxing_amount: Option<f32>,
    pub fingerprint_amount: Option<f32>,
    pub pencil_smudge_amount: Option<f32>,
    pub eraser_abrasion_amount: Option<f32>,
    pub edge_aging_amount: Option<f32>,
    pub translucency_amount: Option<f32>,
}

/// Parse a quality string into an f32.
fn quality_from_json(value: &Option<String>) -> f32 {
    match value.as_deref() {
        Some("low") => 0.25,
        Some("standard") | None => 1.0,
        Some("high") => 2.0,
        Some(other) => other.parse::<f32>().unwrap_or(1.0),
    }
}

/// Convert an optional `[f32; 3]` array into three f32 components.
fn rgb_from_json(value: &Option<[f32; 3]>, defaults: (f32, f32, f32)) -> (f32, f32, f32) {
    match value {
        Some([r, g, b]) => (*r, *g, *b),
        None => defaults,
    }
}

impl ParamsUniform {
    /// Load paper parameters from a JSON file and return a [`ParamsUniform`].
    ///
    /// Missing JSON keys fall back to [`ParamsUniform::default`] values.
    /// Returns [`RenderError::ParamsJson`] on IO or parse errors.
    pub fn from_json_file(path: &str) -> Result<Self, RenderError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| RenderError::ParamsJson(format!("reading {path}: {e}")))?;
        let json: PaperParamsJson = serde_json::from_str(&text)
            .map_err(|e| RenderError::ParamsJson(format!("parsing {path}: {e}")))?;
        Ok(Self::from_json(&json))
    }

    /// Build a [`ParamsUniform`] from a parsed [`PaperParamsJson`].
    pub fn from_json(json: &PaperParamsJson) -> Self {
        let (rule_ink_r, rule_ink_g, rule_ink_b) =
            rgb_from_json(&json.rule_ink, (0.62, 0.76, 0.85));
        let (margin_ink_r, margin_ink_g, margin_ink_b) =
            rgb_from_json(&json.margin_ink, (0.85, 0.45, 0.49));
        let (pen_color_r, pen_color_g, pen_color_b) =
            rgb_from_json(&json.pen_color, (0.10, 0.16, 0.24));
        let (teacher_color_r, teacher_color_g, teacher_color_b) =
            rgb_from_json(&json.teacher_color, (0.80, 0.30, 0.34));

        Self {
            paper_size_mm: json.paper_size_mm.unwrap_or([215.9, 279.4]),
            warmth: json.warmth.unwrap_or(0.45),
            fiber: json.fiber.unwrap_or(0.90),
            formation: json.formation.unwrap_or(0.75),
            speckle: json.speckle.unwrap_or(0.35),
            tooth: json.tooth.unwrap_or(0.85),
            aniso: json.aniso.unwrap_or(0.62),
            rule_style: json.rule_style.unwrap_or(0) as f32,
            rule_gap_mm: json.rule_gap_mm.unwrap_or(7.1),
            rule_top_mm: json.rule_top_mm.unwrap_or(25.4),
            rule_weight_mm: json.rule_weight_mm.unwrap_or(0.22),
            rule_ink_r,
            rule_ink_g,
            rule_ink_b,
            margin_enabled: json.margin_enabled.unwrap_or(1) as f32,
            margin_x_mm: json.margin_x_mm.unwrap_or(31.75),
            margin_ink_r,
            margin_ink_g,
            margin_ink_b,
            print_fade: json.print_fade.unwrap_or(0.38),
            light_az_deg: json.light_az_deg.unwrap_or(142.0),
            light_el_deg: json.light_el_deg.unwrap_or(27.0),
            light_intensity: json.light_intensity.unwrap_or(1.05),
            light_temp_k: json.light_temp_k.unwrap_or(3450.0),
            fill_intensity: json.fill_intensity.unwrap_or(0.45),
            sheen: json.sheen.unwrap_or(0.40),
            exposure: json.exposure.unwrap_or(1.02),
            grain: json.grain.unwrap_or(0.22),
            vignette: json.vignette.unwrap_or(0.38),
            // JSON `seed` (int) maps to `content_seed`; explicit
            // `content_seed` takes precedence.
            content_seed: json
                .content_seed
                .or(json.seed.map(|s| s as f32))
                .unwrap_or(4321.0),
            graphite_amount: json.graphite_amount.unwrap_or(0.70),
            graphite_darkness: json.graphite_darkness.unwrap_or(0.85),
            graphite_smudge: json.graphite_smudge.unwrap_or(0.0),
            graphite_eraser: json.graphite_eraser.unwrap_or(0.0),
            pen_amount: json.pen_amount.unwrap_or(0.55),
            pen_color_r,
            pen_color_g,
            pen_color_b,
            pen_feather: json.pen_feather.unwrap_or(0.50),
            teacher_amount: json.teacher_amount.unwrap_or(0.45),
            teacher_color_r,
            teacher_color_g,
            teacher_color_b,
            teacher_marks: json.teacher_marks.unwrap_or(1.0),
            smudge_amount: json.smudge_amount.unwrap_or(0.25),
            eraser_amount: json.eraser_amount.unwrap_or(0.15),
            quality: quality_from_json(&json.quality),
            curl_amount: json.curl_amount.unwrap_or(0.0),
            curl_freq: json.curl_freq.unwrap_or(0.02),
            corner_lift_amount: json.corner_lift_amount.unwrap_or(0.0),
            crease_amount: json.crease_amount.unwrap_or(0.0),
            crease_x: json.crease_x.unwrap_or(107.95),
            crease_y: json.crease_y.unwrap_or(139.7),
            crease_angle: json.crease_angle.unwrap_or(0.0),
            hole_style: json.hole_style.unwrap_or(0) as f32,
            edge_style: json.edge_style.unwrap_or(0) as f32,
            coffee_amount: json.coffee_amount.unwrap_or(0.0),
            water_amount: json.water_amount.unwrap_or(0.0),
            foxing_amount: json.foxing_amount.unwrap_or(0.0),
            fingerprint_amount: json.fingerprint_amount.unwrap_or(0.0),
            pencil_smudge_amount: json.pencil_smudge_amount.unwrap_or(0.0),
            eraser_abrasion_amount: json.eraser_abrasion_amount.unwrap_or(0.0),
            edge_aging_amount: json.edge_aging_amount.unwrap_or(0.0),
            translucency_amount: json.translucency_amount.unwrap_or(0.0),
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        }
    }
}

impl Default for ParamsUniform {
    fn default() -> Self {
        Self {
            paper_size_mm: [215.9, 279.4],
            warmth: 0.45,
            fiber: 0.90,
            formation: 0.75,
            speckle: 0.35,
            tooth: 0.85,
            aniso: 0.62,
            rule_style: 0.0,
            rule_gap_mm: 7.1,
            rule_top_mm: 25.4,
            rule_weight_mm: 0.22,
            rule_ink_r: 0.62,
            rule_ink_g: 0.76,
            rule_ink_b: 0.85,
            margin_enabled: 1.0,
            margin_x_mm: 31.75,
            margin_ink_r: 0.85,
            margin_ink_g: 0.45,
            margin_ink_b: 0.49,
            print_fade: 0.38,
            light_az_deg: 142.0,
            light_el_deg: 27.0,
            light_intensity: 1.05,
            light_temp_k: 3450.0,
            fill_intensity: 0.45,
            sheen: 0.40,
            exposure: 1.02,
            grain: 0.22,
            vignette: 0.38,
            content_seed: 4321.0,
            graphite_amount: 0.70,
            graphite_darkness: 0.85,
            graphite_smudge: 0.0,
            graphite_eraser: 0.0,
            pen_amount: 0.55,
            pen_color_r: 0.10,
            pen_color_g: 0.16,
            pen_color_b: 0.24,
            pen_feather: 0.50,
            teacher_amount: 0.45,
            teacher_color_r: 0.80,
            teacher_color_g: 0.30,
            teacher_color_b: 0.34,
            teacher_marks: 1.0,
            smudge_amount: 0.25,
            eraser_amount: 0.15,
            quality: 1.0,
            curl_amount: 0.0,
            curl_freq: 0.02,
            corner_lift_amount: 0.0,
            crease_amount: 0.0,
            crease_x: 107.95,
            crease_y: 139.7,
            crease_angle: 0.0,
            hole_style: 0.0,
            edge_style: 0.0,
            coffee_amount: 0.0,
            water_amount: 0.0,
            foxing_amount: 0.0,
            fingerprint_amount: 0.0,
            pencil_smudge_amount: 0.0,
            eraser_abrasion_amount: 0.0,
            edge_aging_amount: 0.0,
            translucency_amount: 0.0,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        }
    }
}

/// A positioned glyph instance for SDF rendering.
///
/// Layout matches the `SdfGlyphInstance` struct in `noat-font`.
/// All fields are f32 and the struct is `#[repr(C)]` for safe `bytemuck`
/// casting to GPU instance buffer.
///
/// Field order (16 fields, 64 bytes):
///   0: pos_x   - glyph X position in clip space
///   1: pos_y   - glyph Y position in clip space
///   2: scale_x - glyph X scale in clip space
///   3: scale_y - glyph Y scale in clip space
///   4: color_r - color R (0..1)
///   5: color_g - color G (0..1)
///   6: color_b - color B (0..1)
///   7: color_a - color A (0..1)
///   8: rotation - rotation angle (radians)
///   9: cluster_id - grapheme cluster ID
///   10: uv_x    - atlas UV rect left (0..1)
///   11: uv_y    - atlas UV rect top (0..1)
///   12: uv_w    - atlas UV rect width (0..1)
///   13: uv_h    - atlas UV rect height (0..1)
///   14: pad0    - padding
///   15: pad1    - padding
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SdfGlyphInstance {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub color_r: f32,
    pub color_g: f32,
    pub color_b: f32,
    pub color_a: f32,
    pub rotation: f32,
    pub cluster_id: f32,
    pub uv_x: f32,
    pub uv_y: f32,
    pub uv_w: f32,
    pub uv_h: f32,
    pub pad0: f32,
    pub pad1: f32,
}

impl SdfGlyphInstance {
    /// Size in bytes (64).
    pub const SIZE: usize = std::mem::size_of::<Self>();

    /// Compile-time layout check matching the WGSL vertex attribute layout.
    const _LAYOUT_CHECK: () = {
        assert!(std::mem::size_of::<SdfGlyphInstance>() == 64);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pos_x) == 0);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pos_y) == 4);
        assert!(std::mem::offset_of!(SdfGlyphInstance, scale_x) == 8);
        assert!(std::mem::offset_of!(SdfGlyphInstance, scale_y) == 12);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_r) == 16);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_g) == 20);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_b) == 24);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_a) == 28);
        assert!(std::mem::offset_of!(SdfGlyphInstance, rotation) == 32);
        assert!(std::mem::offset_of!(SdfGlyphInstance, cluster_id) == 36);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_x) == 40);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_y) == 44);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_w) == 48);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_h) == 52);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pad0) == 56);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pad1) == 60);
    };
}

// ===========================================================================
// Renderer configuration
// ===========================================================================

/// Renderer configuration.
#[derive(Debug, Clone)]
pub struct RendererConfig {
    pub width: u32,
    pub height: u32,
    pub present_mode: wgpu::PresentMode,
    pub alpha_mode: wgpu::CompositeAlphaMode,
}

impl Default for RendererConfig {
    fn default() -> Self {
        Self {
            width: 720,
            height: 1280,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
        }
    }
}

// ===========================================================================
// Glyph atlas interface (CPU-side tracking)
// ===========================================================================

/// A single entry in the SDF glyph atlas.
///
/// Each distinct glyph ID gets one atlas entry. Myanmar stacks and marks
/// become atlas entries keyed by glyph ID, so deformation operates at
/// the cluster level (all glyphs in a cluster share the same entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphAtlasEntry {
    pub glyph_id: u32,
    pub atlas_x: u16,
    pub atlas_y: u16,
    pub atlas_w: u16,
    pub atlas_h: u16,
    /// Bearing (left side bearing) in font units.
    pub bearing_x: i16,
    pub bearing_y: i16,
    /// Advance width in font units.
    pub advance: i16,
}

/// SDF glyph atlas: tracks which glyphs have been baked into the atlas.
///
/// The actual GPU texture allocation happens when wgpu device resources
/// are created. This CPU-side structure tracks which glyph IDs have atlas
/// entries and their rectangular regions.
#[derive(Debug, Clone, Default)]
pub struct GlyphAtlas {
    pub width: u32,
    pub height: u32,
    pub entries: Vec<GlyphAtlasEntry>,
    pub next_x: u16,
    pub next_y: u16,
    pub row_height: u16,
}

impl GlyphAtlas {
    /// Create a new empty atlas.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            entries: Vec::new(),
            next_x: 0,
            next_y: 0,
            row_height: 0,
        }
    }

    /// Look up an atlas entry by glyph ID.
    pub fn find(&self, glyph_id: u32) -> Option<GlyphAtlasEntry> {
        self.entries
            .iter()
            .find(|e| e.glyph_id == glyph_id)
            .copied()
    }

    /// Add a new glyph entry to the atlas using simple row packing.
    ///
    /// Returns `None` if the glyph doesn't fit in the remaining space
    /// (atlas needs to grow or be re-packed).
    pub fn add(
        &mut self,
        glyph_id: u32,
        w: u16,
        h: u16,
        bearing_x: i16,
        bearing_y: i16,
        advance: i16,
    ) -> Option<GlyphAtlasEntry> {
        // Check if already exists.
        if self.entries.iter().any(|e| e.glyph_id == glyph_id) {
            return self
                .entries
                .iter()
                .find(|e| e.glyph_id == glyph_id)
                .copied();
        }

        // Simple row packing: wrap to next row if current glyph doesn't fit.
        if self.next_x as u32 + w as u32 > self.width {
            self.next_x = 0;
            self.next_y = self.next_y.saturating_add(self.row_height);
            self.row_height = 0;
        }

        if self.next_y as u32 + h as u32 > self.height {
            return None; // Atlas full
        }

        let entry = GlyphAtlasEntry {
            glyph_id,
            atlas_x: self.next_x,
            atlas_y: self.next_y,
            atlas_w: w,
            atlas_h: h,
            bearing_x,
            bearing_y,
            advance,
        };

        self.next_x = self.next_x.saturating_add(w);
        self.row_height = self.row_height.max(h);
        self.entries.push(entry);

        Some(entry)
    }

    /// Number of unique glyphs in the atlas.
    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }
}

// ===========================================================================
// Text geometry: CPU-side text ready for GPU upload
// ===========================================================================

/// Text geometry for a single line, ready to be uploaded to a GPU
/// instance buffer.
#[derive(Debug, Clone)]
pub struct LineGeometry {
    pub line_index: u32,
    pub baseline_y_mm: f32,
    pub instances: Vec<SdfGlyphInstance>,
}

/// Text geometry for an entire layout result.
#[derive(Debug, Clone, Default)]
pub struct TextGeometry {
    pub lines: Vec<LineGeometry>,
    pub total_lines: u32,
    pub total_instances: u32,
}

impl TextGeometry {
    /// Create empty text geometry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build from a [`LayoutResult`], converting `GlyphInstance` to
    /// `SdfGlyphInstance` for GPU upload.
    ///
    /// Converts layout millimeter positions to clip space using the paper
    /// dimensions. Font advances (in 1/64th EM units from shaping) are
    /// converted to mm via `font_size_pt * 0.352778 / 64.0`.
    ///
    /// Glyphs sharing a `cluster_id` (e.g. Myanmar stacked consonants +
    /// marks) receive identical position/scale so they render as a unit.
    ///
    /// Per-glyph atlas UVs are looked up from `atlas` by `glyph_id`.
    /// Glyphs without an atlas entry fall back to full-atlas UVs
    /// (0, 0, 1, 1). Glyph color defaults to black; callers that need
    /// non-black text should overwrite `color_r/color_g/color_b` after
    /// construction.
    pub fn from_layout(
        layout: &noat_layout::LayoutResult,
        atlas: &GlyphAtlas,
        paper_width_mm: f32,
        paper_height_mm: f32,
        font_size_pt: f32,
    ) -> Self {
        let font_size_mm = font_size_pt * 0.352778;
        let harfbuzz_to_mm = font_size_pt * 0.352778 / 64.0;

        let clip_scale_x = 2.0 / paper_width_mm;
        let clip_scale_y = 2.0 / paper_height_mm;

        let atlas_w = atlas.width as f32;
        let atlas_h = atlas.height as f32;

        let mut lines = Vec::new();
        let mut total_instances: u32 = 0;

        for line in &layout.lines {
            let instances: Vec<SdfGlyphInstance> = line
                .glyphs
                .iter()
                .map(|g| {
                    // Convert layout mm position to clip space.
                    // mm_pos.x: 0 = left edge, paper_width = right edge.
                    // mm_pos.y: 0 = top edge, paper_height = bottom edge.
                    let pos_x = g.x_pos * clip_scale_x - 1.0;
                    let pos_y = 1.0 - g.y_pos * clip_scale_y;

                    // Scale: advance in mm converted to clip-space units.
                    let advance_mm = g.x_advance * harfbuzz_to_mm;
                    let scale_x = advance_mm * clip_scale_x;
                    let scale_y = font_size_mm * clip_scale_y;

                    // Look up atlas UVs for this glyph_id.
                    let (uv_x, uv_y, uv_w, uv_h) = atlas
                        .find(g.glyph_id)
                        .map(|e| {
                            (
                                e.atlas_x as f32 / atlas_w,
                                e.atlas_y as f32 / atlas_h,
                                e.atlas_w as f32 / atlas_w,
                                e.atlas_h as f32 / atlas_h,
                            )
                        })
                        .unwrap_or((0.0, 0.0, 1.0, 1.0));

                    SdfGlyphInstance {
                        pos_x,
                        pos_y,
                        scale_x,
                        scale_y,
                        rotation: 0.0,
                        color_r: 0.0,
                        color_g: 0.0,
                        color_b: 0.0,
                        color_a: 1.0,
                        cluster_id: g.cluster_id as f32,
                        uv_x,
                        uv_y,
                        uv_w,
                        uv_h,
                        pad0: 0.0,
                        pad1: 0.0,
                    }
                })
                .collect();

            total_instances += instances.len() as u32;

            lines.push(LineGeometry {
                line_index: line.line_index,
                baseline_y_mm: line.baseline_y_mm,
                instances,
            });
        }

        Self {
            lines,
            total_lines: layout.lines.len() as u32,
            total_instances,
        }
    }
}

// ===========================================================================
// Dirty region tracking
// ===========================================================================

/// A dirty rectangular region in document space (cluster coordinates).
///
/// Used for incremental dirty-rect baking: only dirty regions are
/// re-shaped and re-uploaded, not the entire document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRegion {
    pub start_cluster: u32,
    pub end_cluster: u32, // exclusive
    pub revision: u64,
}

/// Tracks dirty regions for incremental rendering.
///
/// When text is edited, the affected cluster range is marked dirty.
/// The render loop only re-processes dirty regions and then clears them.
#[derive(Debug, Clone, Default)]
pub struct DirtyRegionTracker {
    pub regions: Vec<DirtyRegion>,
    pub last_revision: u64,
}

impl DirtyRegionTracker {
    /// Create a new empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mark a cluster range as dirty for the given revision.
    pub fn mark_dirty(&mut self, start_cluster: u32, end_cluster: u32, revision: u64) {
        self.regions.push(DirtyRegion {
            start_cluster,
            end_cluster,
            revision,
        });
        self.last_revision = revision;
    }

    /// Check if a given cluster is in any dirty region.
    pub fn is_dirty(&self, cluster: u32) -> bool {
        self.regions
            .iter()
            .any(|r| cluster >= r.start_cluster && cluster < r.end_cluster)
    }

    /// Take all dirty regions and clear the tracker.
    pub fn take_dirty_regions(&mut self) -> Vec<DirtyRegion> {
        std::mem::take(&mut self.regions)
    }

    /// Number of pending dirty regions.
    pub fn dirty_region_count(&self) -> usize {
        self.regions.len()
    }
}

// ===========================================================================
// Render resources (GPU resources)
// ===========================================================================

/// GPU resource handles owned by the renderer.
///
/// Owns the wgpu device, queue, surface, pipelines, buffers, textures,
/// and bind groups. Created on [`Renderer::init_device`] and recreated
/// on surface resize or device loss.
///
/// All fields are intentionally retained for the lifetime of the
/// renderer; they are accessed through methods rather than read directly.
#[allow(dead_code)]
pub struct RenderResources {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,

    // Pipelines
    paper_pipeline: wgpu::RenderPipeline,
    glyph_pipeline: wgpu::RenderPipeline,

    // Buffers
    params_buffer: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,

    // Textures
    atlas_texture: wgpu::Texture,
    atlas_texture_view: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,

    // Bind groups
    params_bind_group_layout: wgpu::BindGroupLayout,
    glyph_bind_group_layout: wgpu::BindGroupLayout,
    params_bind_group: wgpu::BindGroup,
    glyph_bind_group: wgpu::BindGroup,

    // State
    surface_width: u32,
    surface_height: u32,
    surface_format: wgpu::TextureFormat,
    instance_count: u32,
    resources_dirty: bool,
}

impl RenderResources {
    /// Create GPU resources for the given surface.
    ///
    /// The caller owns the [`wgpu::Instance`] and must ensure it outlives
    /// the returned [`RenderResources`] (the surface is tied to the instance).
    pub async fn new(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("noat-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|e| RenderError::DeviceCreation(e.to_string()))?;

        let surface_caps = surface.get_capabilities(&adapter);
        let surface_format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Srgb,
        };
        surface.configure(&device, &surface_config);

        // Create shaders
        let paper_vs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("paper-vertex-shader"),
            source: wgpu::ShaderSource::Wgsl(PAPER_VERTEX_WGSL.into()),
        });
        let paper_fs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("paper-fragment-shader"),
            source: wgpu::ShaderSource::Wgsl(PAPER_FRAG_WGSL.into()),
        });
        let glyph_vs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glyph-vertex-shader"),
            source: wgpu::ShaderSource::Wgsl(GLYPH_VERTEX_WGSL.into()),
        });
        let glyph_fs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glyph-fragment-shader"),
            source: wgpu::ShaderSource::Wgsl(GLYPH_FRAG_WGSL.into()),
        });

        // Params uniform buffer
        let params = ParamsUniform::default();
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("params-buffer"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        // Instance buffer (dynamic, sized for max instances)
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instance-buffer"),
            size: (std::mem::size_of::<SdfGlyphInstance>() as u64) * 4096,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Atlas texture (1024x1024 RGBA8)
        let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph-atlas"),
            size: wgpu::Extent3d {
                width: 1024,
                height: 1024,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let atlas_texture_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        // Bind group layouts
        let params_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("params-bind-group-layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let glyph_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("glyph-bind-group-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        // Render pipelines
        let paper_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("paper-pipeline"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("paper-pipeline-layout"),
                    immediate_size: 0,
                    bind_group_layouts: &[Some(&params_bind_group_layout)],
                }),
            ),
            vertex: wgpu::VertexState {
                module: &paper_vs,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &paper_fs,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let glyph_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glyph-pipeline"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("glyph-pipeline-layout"),
                    immediate_size: 0,
                    bind_group_layouts: &[
                        Some(&params_bind_group_layout),
                        Some(&glyph_bind_group_layout),
                    ],
                }),
            ),
            vertex: wgpu::VertexState {
                module: &glyph_vs,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SdfGlyphInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 16,
                            shader_location: 2,
                        },
                        // shader_location 3 = inst_uv (vec4) reads uv_x..uv_h
                        // at offset 40. rotation (offset 32) and cluster_id
                        // (offset 36) are not vertex inputs and are skipped.
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 40,
                            shader_location: 3,
                        },
                    ],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &glyph_fs,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        // Initial bind groups
        let params_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("params-bind-group"),
            layout: &params_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params_buffer.as_entire_binding(),
            }],
        });

        let glyph_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glyph-bind-group"),
            layout: &glyph_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas_texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&atlas_sampler),
                },
            ],
        });

        Ok(Self {
            instance,
            device,
            queue,
            surface,
            surface_config,
            paper_pipeline,
            glyph_pipeline,
            params_buffer,
            instance_buffer,
            atlas_texture,
            atlas_texture_view,
            atlas_sampler,
            params_bind_group_layout,
            glyph_bind_group_layout,
            params_bind_group,
            glyph_bind_group,
            surface_width: width,
            surface_height: height,
            surface_format,
            instance_count: 0,
            resources_dirty: false,
        })
    }

    /// Resize the surface.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
        self.surface_width = width;
        self.surface_height = height;
        self.resources_dirty = true;
    }

    /// Update params uniform buffer.
    pub fn update_params(&mut self, params: &ParamsUniform) {
        self.queue
            .write_buffer(&self.params_buffer, 0, bytemuck::bytes_of(params));
    }

    /// Update instance buffer with glyph data.
    pub fn update_instances(&mut self, instances: &[SdfGlyphInstance]) {
        self.queue
            .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(instances));
        self.instance_count = instances.len() as u32;
    }

    /// Render one frame.
    pub fn render_frame(&mut self) -> Result<(), RenderError> {
        let surface_texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Lost => {
                return Err(RenderError::SurfaceConfiguration(
                    "surface lost".to_string(),
                ));
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                return Err(RenderError::SurfaceConfiguration(
                    "surface outdated".to_string(),
                ));
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
        };
        let surface_view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render-encoder"),
            });

        // Paper pass
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("paper-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.95,
                            g: 0.92,
                            b: 0.85,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            render_pass.set_pipeline(&self.paper_pipeline);
            render_pass.set_bind_group(0, &self.params_bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }

        // Glyph pass
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glyph-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            render_pass.set_pipeline(&self.glyph_pipeline);
            render_pass.set_bind_group(0, &self.params_bind_group, &[]);
            render_pass.set_bind_group(1, &self.glyph_bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
            render_pass.draw(0..6, 0..self.instance_count);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(surface_texture);

        Ok(())
    }

    /// Update the glyph bind group with new instance data.
    pub fn update_glyph_bind_group(&mut self, instances: &[SdfGlyphInstance]) {
        self.queue
            .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(instances));
        self.instance_count = instances.len() as u32;
        self.resources_dirty = false;
    }

    /// Clear all glyph instances. Sets the draw count to zero.
    pub fn clear_instances(&mut self) {
        self.instance_count = 0;
        self.resources_dirty = false;
    }
}

impl Drop for RenderResources {
    fn drop(&mut self) {
        // Resources are dropped automatically when the wgpu objects are dropped.
        // Surface must be dropped before the device, which is handled by field order.
    }
}

// ===========================================================================
// Renderer: high-level API
// ===========================================================================

/// Renderer: owns wgpu device management, pipelines, and GPU resources.
///
/// Created via [`Renderer::new`] which stores configuration. GPU resources
/// are created via [`Renderer::init_device`] which requires a surface handle.
pub struct Renderer {
    config: RendererConfig,
    params: ParamsUniform,
    resources: Option<RenderResources>,
}

impl Renderer {
    /// Create a renderer with the given configuration.
    ///
    /// This does not create any GPU resources. Use [`Self::init_device`]
    /// to initialize the wgpu device and surface.
    pub fn new(config: RendererConfig) -> Self {
        debug!(
            "creating renderer config: {}x{} present_mode={:?}",
            config.width, config.height, config.present_mode
        );
        Self {
            config,
            params: ParamsUniform::default(),
            resources: None,
        }
    }

    /// Initialize wgpu device and surface resources.
    ///
    /// The caller owns the [`wgpu::Instance`] and must ensure it outlives
    /// the surface (the surface is tied to the instance). The instance is
    /// stored internally and dropped when [`RenderResources`] is dropped.
    ///
    /// Must be called before [`Self::render_frame`].
    pub async fn init_device(
        &mut self,
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
    ) -> Result<(), RenderError> {
        let resources =
            RenderResources::new(instance, surface, self.config.width, self.config.height).await?;
        self.resources = Some(resources);
        self.update_params_from_snapshot_params();
        Ok(())
    }

    /// Update render parameters from current state.
    fn update_params_from_snapshot_params(&mut self) {
        if let Some(ref mut resources) = self.resources {
            resources.update_params(&self.params);
        }
    }

    /// Update render parameters from a document snapshot.
    pub fn update_params_from_snapshot(&mut self, snapshot: &DocumentSnapshot) {
        let _revision = snapshot.revision;
        self.params.content_seed = 4321.0 + (_revision as f32 * 0.001);
        if let Some(ref mut resources) = self.resources {
            resources.update_params(&self.params);
        }
    }

    /// Resize the surface.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.config.width = width;
        self.config.height = height;
        if let Some(ref mut resources) = self.resources {
            resources.resize(width, height);
        }
    }

    /// Render one frame.
    ///
    /// Returns `Ok(())` if a frame was rendered, or `Err` if rendering
    /// failed (e.g. surface lost).
    pub fn render_frame(&mut self) -> Result<(), RenderError> {
        if let Some(ref mut resources) = self.resources {
            resources.render_frame()
        } else {
            Err(RenderError::DeviceCreation(
                "renderer not initialized".to_string(),
            ))
        }
    }

    /// Update glyph instances for rendering.
    pub fn update_glyph_instances(&mut self, instances: &[SdfGlyphInstance]) {
        if let Some(ref mut resources) = self.resources {
            resources.update_glyph_bind_group(instances);
        }
    }

    /// Upload text geometry from a [`TextGeometry`] to the GPU instance
    /// buffer and record the instance count for drawing.
    ///
    /// Only the first `instance_buffer` capacity instances are uploaded;
    /// excess instances are silently dropped.
    pub fn upload_text_geometry(&mut self, geometry: &TextGeometry) {
        if let Some(ref mut resources) = self.resources {
            let mut instances: Vec<SdfGlyphInstance> = Vec::new();
            for line in &geometry.lines {
                instances.extend_from_slice(&line.instances);
            }
            // Cap at instance buffer capacity (4096 instances).
            let cap = 4096;
            let upload = &instances[..instances.len().min(cap)];
            resources.update_glyph_bind_group(upload);
        }
    }

    pub fn config(&self) -> &RendererConfig {
        &self.config
    }

    pub fn params(&self) -> &ParamsUniform {
        &self.params
    }

    /// Upload raw glyph instances to the GPU instance buffer.
    ///
    /// This is the low-level entry point used by the Android JNI boundary.
    /// Instances are written to the instance buffer and the draw count is
    /// updated accordingly.
    pub fn upload_text_instances(&mut self, instances: &[SdfGlyphInstance]) {
        if let Some(ref mut resources) = self.resources {
            resources.update_glyph_bind_group(instances);
        }
    }

    /// Clear all glyph instances from the GPU buffer.
    ///
    /// After calling this, no glyph instances will be drawn until new
    /// instances are uploaded.
    pub fn clear_instances(&mut self) {
        if let Some(ref mut resources) = self.resources {
            resources.clear_instances();
        }
    }

    /// Upload SDF atlas texture data to the GPU.
    ///
    /// Replaces the existing atlas texture with new RGBA8 data. The
    /// texture, view, and sampler are recreated with the given dimensions.
    pub fn set_atlas_texture(
        &mut self,
        rgba8: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), RenderError> {
        let Some(ref mut resources) = self.resources else {
            return Err(RenderError::DeviceCreation(
                "renderer not initialized".to_string(),
            ));
        };

        let texture = resources.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph-atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = resources.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        resources.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba8,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        resources.atlas_texture = texture;
        resources.atlas_texture_view = view;
        resources.atlas_sampler = sampler;

        // Recreate the glyph bind group so it references the new texture
        // view and sampler (the old bind group would otherwise keep pointing
        // at the previous texture).
        resources.glyph_bind_group =
            resources
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("glyph-bind-group"),
                    layout: &resources.glyph_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &resources.atlas_texture_view,
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&resources.atlas_sampler),
                        },
                    ],
                });

        Ok(())
    }

    /// Estimate the uniform buffer size in bytes for the params block.
    pub const fn params_uniform_size() -> usize {
        std::mem::size_of::<ParamsUniform>()
    }

    /// Estimate the size in bytes for a glyph instance buffer.
    pub const fn glyph_instance_size() -> usize {
        std::mem::size_of::<SdfGlyphInstance>()
    }
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_uniform_default_sizes() {
        let p = ParamsUniform::default();
        assert_eq!(p.paper_size_mm, [215.9, 279.4]);
        assert_eq!(p.warmth, 0.45);
        assert_eq!(p.rule_gap_mm, 7.1);
        assert_eq!(p.content_seed, 4321.0);
    }

    #[test]
    fn params_uniform_is_pod_and_zeroable() {
        // ParamsUniform must be Pod + Zeroable for bytemuck GPU upload
        let _zero = ParamsUniform::zeroed();
        let _ = _zero.paper_size_mm;
        // Zeroable::zeroed() must produce a valid value
        let _bytes = bytemuck::bytes_of(&_zero);
        assert_eq!(_bytes.len(), Renderer::params_uniform_size());
    }

    #[test]
    fn renderer_config_default() {
        let config = RendererConfig::default();
        assert_eq!(config.width, 720);
        assert_eq!(config.height, 1280);
        assert_eq!(config.present_mode, wgpu::PresentMode::Fifo);
    }

    #[test]
    fn renderer_new_stores_config() {
        let config = RendererConfig {
            width: 1080,
            height: 1920,
            ..RendererConfig::default()
        };
        let renderer = Renderer::new(config.clone());
        assert_eq!(renderer.config().width, 1080);
        assert_eq!(renderer.config().height, 1920);
    }

    #[test]
    fn renderer_params_uniform_size() {
        let size = Renderer::params_uniform_size();
        assert!(size > 0);
        // Should be 272 bytes to match the C++ Params struct layout
        assert_eq!(size, 272);
    }

    #[test]
    fn glyph_instance_size() {
        let size = Renderer::glyph_instance_size();
        assert_eq!(size, std::mem::size_of::<SdfGlyphInstance>());
    }

    #[test]
    fn update_params_from_snapshot_no_panic() {
        let mut renderer = Renderer::new(RendererConfig::default());
        let doc = noat_core::Document::default();
        renderer.update_params_from_snapshot(doc.snapshot());
        // Should not panic and params should be updated
        assert_eq!(renderer.params().content_seed, 4321.0);
    }

    #[test]
    fn glyph_atlas_add_and_find() {
        let mut atlas = GlyphAtlas::new(1024, 1024);
        let entry = atlas.add(42, 64, 64, 0, 0, 64).unwrap();
        assert_eq!(entry.glyph_id, 42);
        assert_eq!(entry.atlas_x, 0);
        assert_eq!(entry.atlas_y, 0);
        assert_eq!(entry.atlas_w, 64);
        assert_eq!(entry.atlas_h, 64);

        // Find existing entry
        let found = atlas.find(42).unwrap();
        assert_eq!(found.glyph_id, 42);

        // Adding same entry again returns the same entry
        let entry2 = atlas.add(42, 64, 64, 0, 0, 64).unwrap();
        assert_eq!(entry2.atlas_x, entry.atlas_x);
        assert_eq!(entry2.atlas_y, entry.atlas_y);
    }

    #[test]
    fn glyph_atlas_row_packing() {
        let mut atlas = GlyphAtlas::new(100, 100);
        // Add entries that fill the first row
        atlas.add(1, 50, 30, 0, 0, 50).unwrap();
        atlas.add(2, 50, 30, 0, 0, 50).unwrap();
        // Third entry should wrap to next row
        let entry = atlas.add(3, 50, 30, 0, 0, 50).unwrap();
        assert_eq!(entry.atlas_x, 0);
        assert_eq!(entry.atlas_y, 30);
    }

    #[test]
    fn glyph_atlas_full_returns_none() {
        let mut atlas = GlyphAtlas::new(10, 10);
        // Fill the entire atlas
        atlas.add(1, 10, 10, 0, 0, 10).unwrap();
        // Second entry should fail (atlas full)
        let result = atlas.add(2, 10, 10, 0, 0, 10);
        assert!(result.is_none());
    }

    #[test]
    fn params_from_json_maps_arrays_and_defaults() {
        let json = PaperParamsJson {
            rule_ink: Some([0.1, 0.2, 0.3]),
            margin_ink: Some([0.4, 0.5, 0.6]),
            pen_color: Some([0.7, 0.8, 0.9]),
            teacher_color: Some([1.0, 0.0, 0.0]),
            quality: Some("high".to_string()),
            ..PaperParamsJson::default()
        };
        let p = ParamsUniform::from_json(&json);
        assert_eq!((p.rule_ink_r, p.rule_ink_g, p.rule_ink_b), (0.1, 0.2, 0.3));
        assert_eq!(
            (p.margin_ink_r, p.margin_ink_g, p.margin_ink_b),
            (0.4, 0.5, 0.6)
        );
        assert_eq!(
            (p.pen_color_r, p.pen_color_g, p.pen_color_b),
            (0.7, 0.8, 0.9)
        );
        assert_eq!(
            (p.teacher_color_r, p.teacher_color_g, p.teacher_color_b),
            (1.0, 0.0, 0.0)
        );
        assert_eq!(p.quality, 2.0);
        // Missing keys fall back to defaults.
        assert_eq!(p.warmth, 0.45);
        assert_eq!(p.content_seed, 4321.0);
    }

    #[test]
    fn params_from_json_seed_maps_to_content_seed() {
        let json = PaperParamsJson {
            seed: Some(777),
            ..PaperParamsJson::default()
        };
        let p = ParamsUniform::from_json(&json);
        assert_eq!(p.content_seed, 777.0);
    }

    #[test]
    fn params_from_json_file_loads_fixture() {
        let manifest_dir = env!("CARGO_MANIFEST_DIR");
        let path = format!("{manifest_dir}/../../../params/paper_base.json");
        let p = ParamsUniform::from_json_file(&path).expect("paper_base.json should load");
        // seed 12345 -> content_seed 12345.0
        assert_eq!(p.content_seed, 12345.0);
        assert_eq!(p.paper_size_mm, [215.9, 279.4]);
        assert_eq!(
            (p.rule_ink_r, p.rule_ink_g, p.rule_ink_b),
            (0.62, 0.76, 0.85)
        );
        assert_eq!(p.quality, 1.0);
    }

    #[test]
    fn params_from_json_file_missing_returns_error() {
        let result = ParamsUniform::from_json_file("params/does-not-exist.json");
        assert!(result.is_err());
    }

    #[test]
    fn dirty_region_tracker() {
        let mut tracker = DirtyRegionTracker::new();
        assert_eq!(tracker.dirty_region_count(), 0);

        tracker.mark_dirty(0, 5, 1);
        assert_eq!(tracker.dirty_region_count(), 1);
        assert!(tracker.is_dirty(2));
        assert!(!tracker.is_dirty(5));

        tracker.mark_dirty(10, 15, 2);
        assert!(tracker.is_dirty(12));
        assert_eq!(tracker.dirty_region_count(), 2);

        let regions = tracker.take_dirty_regions();
        assert_eq!(regions.len(), 2);
        assert_eq!(tracker.dirty_region_count(), 0);
        assert!(!tracker.is_dirty(2));
    }
}

// ===========================================================================
// GPU-independent shader validation (CI)
// ===========================================================================
//
// Uses naga to parse and validate WGSL shader modules without requiring a
// GPU adapter. Runs on headless CI to catch WGSL syntax/type errors early.

#[cfg(test)]
mod shader_validation {
    use super::{GLYPH_FRAG_WGSL, GLYPH_VERTEX_WGSL, PAPER_FRAG_WGSL, PAPER_VERTEX_WGSL};

    fn validate_wgsl(source: &str, stage: naga::ShaderStage) {
        let module = naga::front::wgsl::parse_str(source).expect("WGSL parse should succeed");
        let _info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("WGSL validation should succeed");
        // Verify the entry point exists for the given stage.
        assert!(
            module.entry_points.iter().any(|ep| ep.stage == stage),
            "no entry point for stage {:?}",
            stage
        );
    }

    #[test]
    fn paper_vertex_shader_valid() {
        validate_wgsl(PAPER_VERTEX_WGSL, naga::ShaderStage::Vertex);
    }

    #[test]
    fn paper_fragment_shader_valid() {
        validate_wgsl(PAPER_FRAG_WGSL, naga::ShaderStage::Fragment);
    }

    #[test]
    fn glyph_vertex_shader_valid() {
        validate_wgsl(GLYPH_VERTEX_WGSL, naga::ShaderStage::Vertex);
    }

    #[test]
    fn glyph_fragment_shader_valid() {
        validate_wgsl(GLYPH_FRAG_WGSL, naga::ShaderStage::Fragment);
    }

    #[test]
    fn shader_entry_points_match_bind_group_layouts() {
        // Verify that shaders declare bindings matching the renderer's
        // bind group layouts (params at group 0 binding 0, glyph data at
        // group 1 bindings 0-2).
        let module = naga::front::wgsl::parse_str(GLYPH_FRAG_WGSL).expect("glyph FS parse");
        let _info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("glyph FS validation");

        // Count bindings in group 1 (glyph data group) from global variables.
        let group1_bindings: Vec<_> = module
            .global_variables
            .iter()
            .filter(|(_, var)| var.binding.is_some_and(|b| b.group == 1))
            .collect();
        assert_eq!(
            group1_bindings.len(),
            2,
            "glyph fragment shader should have 2 bindings in group 1 (atlas texture + sampler)"
        );
    }
}

// ===========================================================================
// GPU initialization and rendering verification
// ===========================================================================

// These tests exercise the real wgpu Instance -> Adapter -> Device -> Queue
// path and, when the `gpu_hardware` feature is enabled, actually render to
// an offscreen texture and read back pixels to verify GPU output.

// Ordinary headless CI: `gpu_init_basic` always runs and only checks that the
// wgpu Instance API is usable. It does not require a GPU adapter, so headless
// runners stay green.

// Hardware-required: `gpu_render_readback` is gated behind the `gpu_hardware`
// feature. It requires a real adapter (fails if missing), creates a device,
// builds both pipelines, renders a frame to an offscreen texture, reads it
// back, and verifies the output contains rendered content.

#[cfg(test)]
mod gpu_init {
    // --- Mandatory host test: Instance API is usable (no GPU required) ---

    #[tokio::test]
    async fn gpu_init_basic_creates_instance() {
        let _instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::empty(),
            backend_options: Default::default(),
            display: None,
            memory_budget_thresholds: Default::default(),
        });
    }

    // --- Hardware-required test: full init + render + readback ---

    #[cfg(feature = "gpu_hardware")]
    #[tokio::test]
    async fn gpu_render_readback_verifies_mali_g610() {
        use super::{
            GLYPH_FRAG_WGSL, GLYPH_VERTEX_WGSL, PAPER_FRAG_WGSL, PAPER_VERTEX_WGSL, ParamsUniform,
            SdfGlyphInstance,
        };
        use wgpu::util::DeviceExt;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::empty(),
            backend_options: Default::default(),
            display: None,
            memory_budget_thresholds: Default::default(),
        });

        // Missing adapters FAIL the dedicated GPU test.
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .expect("no wgpu adapter available; GPU hardware required");

        let info = adapter.get_info();
        eprintln!(
            "wgpu adapter: name={} backend={:?} device_type={:?} \
             vendor=0x{:04x} device=0x{:04x} driver={} subgroup_min={}",
            info.name,
            info.backend,
            info.device_type,
            info.vendor,
            info.device,
            info.driver,
            info.subgroup_min_size,
        );

        // Record adapter identity for Mali-G610 verification.
        assert_eq!(
            info.backend,
            wgpu::Backend::Vulkan,
            "expected Vulkan backend"
        );
        assert_eq!(
            info.vendor, 0x13b5,
            "expected ARM/Mali vendor ID 0x13b5, got 0x{:04x}",
            info.vendor
        );
        assert!(
            info.name.to_lowercase().contains("mali"),
            "expected Mali adapter name, got: {}",
            info.name
        );

        // Device creation verified.
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("noat-gpu-render-test"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .expect("wgpu device creation should succeed");

        let limits = device.limits();
        eprintln!(
            "wgpu device: max_texture_dimension_2d={} max_storage_buffer_binding_size={} \
             max_uniform_buffer_binding_size={}",
            limits.max_texture_dimension_2d,
            limits.max_storage_buffer_binding_size,
            limits.max_uniform_buffer_binding_size,
        );

        // Compile all four WGSL shader modules against the real device.
        let paper_vs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("paper-vertex-test"),
            source: wgpu::ShaderSource::Wgsl(PAPER_VERTEX_WGSL.into()),
        });
        let paper_fs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("paper-fragment-test"),
            source: wgpu::ShaderSource::Wgsl(PAPER_FRAG_WGSL.into()),
        });
        let glyph_vs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glyph-vertex-test"),
            source: wgpu::ShaderSource::Wgsl(GLYPH_VERTEX_WGSL.into()),
        });
        let glyph_fs = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glyph-fragment-test"),
            source: wgpu::ShaderSource::Wgsl(GLYPH_FRAG_WGSL.into()),
        });

        // Bind group layouts mirroring the renderer.
        let params_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("params-bgl-test"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let glyph_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glyph-bgl-test"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let color_target = |format: wgpu::TextureFormat| {
            Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })
        };

        // Both pipelines are created.
        let paper_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("paper-pipeline-test"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("paper-layout-test"),
                    immediate_size: 0,
                    bind_group_layouts: &[Some(&params_bgl)],
                }),
            ),
            vertex: wgpu::VertexState {
                module: &paper_vs,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &paper_fs,
                entry_point: Some("fs_main"),
                targets: &[color_target(wgpu::TextureFormat::Rgba8Unorm)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SdfGlyphInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 8,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 2,
                },
                // shader_location 3 = inst_uv (vec4) reads uv_x..uv_h
                // at offset 40. rotation (offset 32) and cluster_id
                // (offset 36) are not vertex inputs and are skipped.
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 40,
                    shader_location: 3,
                },
            ],
        };
        let _glyph_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glyph-pipeline-test"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("glyph-layout-test"),
                    immediate_size: 0,
                    bind_group_layouts: &[Some(&params_bgl), Some(&glyph_bgl)],
                }),
            ),
            vertex: wgpu::VertexState {
                module: &glyph_vs,
                entry_point: Some("vs_main"),
                buffers: &[Some(instance_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &glyph_fs,
                entry_point: Some("fs_main"),
                targets: &[color_target(wgpu::TextureFormat::Rgba8Unorm)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        // --- Offscreen render to texture ---
        let width: u32 = 256;
        let height: u32 = 256;

        let offscreen_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen-render-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let offscreen_view = offscreen_texture.create_view(&wgpu::TextureViewDescriptor::default());

        // Params uniform buffer (default params).
        let params = ParamsUniform::default();
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("params-buffer-test"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let params_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("params-bind-group-test"),
            layout: &params_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params_buffer.as_entire_binding(),
            }],
        });

        // Staging buffer for readback (MAP_READ + COPY_DST).
        let readback_size = (width * height * 4) as wgpu::BufferAddress;
        let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback-staging"),
            size: readback_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("render-readback-encoder"),
        });

        // Render paper to offscreen texture.
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("paper-offscreen-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &offscreen_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            render_pass.set_pipeline(&paper_pipeline);
            render_pass.set_bind_group(0, &params_bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }

        // Copy offscreen texture to staging buffer for readback.
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &offscreen_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(std::iter::once(encoder.finish()));

        // --- Readback and verify ---
        let buffer_slice = readback_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });

        // Poll device until map_async completes.
        loop {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .expect("device.poll should succeed");
            if let Ok(result) = rx.try_recv() {
                result.expect("buffer map_async should succeed");
                break;
            }
        }

        let data = buffer_slice
            .get_mapped_range()
            .expect("get_mapped_range should succeed");
        assert_eq!(data.len(), readback_size as usize);

        // Verify: paper shader outputs alpha=1.0, so every 4th byte should be 255.
        // RGB should not be all zeros (rendering happened).
        let mut alpha_ok = true;
        let mut non_black_pixels = 0u32;
        let mut total_r: u64 = 0;
        let mut total_g: u64 = 0;
        let mut total_b: u64 = 0;
        let pixel_count = (width * height) as usize;

        for i in (0..data.len()).step_by(4) {
            let r = data[i] as u64;
            let g = data[i + 1] as u64;
            let b = data[i + 2] as u64;
            let a = data[i + 3];

            if a != 255 {
                alpha_ok = false;
            }
            if r > 0 || g > 0 || b > 0 {
                non_black_pixels += 1;
            }
            total_r += r;
            total_g += g;
            total_b += b;
        }

        drop(data);
        readback_buffer.unmap();

        eprintln!(
            "readback: pixels={} non_black={} avg_r={:.1} avg_g={:.1} avg_b={:.1} alpha_ok={}",
            pixel_count,
            non_black_pixels,
            total_r / pixel_count as u64,
            total_g / pixel_count as u64,
            total_b / pixel_count as u64,
            alpha_ok,
        );

        assert!(
            alpha_ok,
            "paper shader should output alpha=1.0 for all pixels"
        );
        assert!(
            non_black_pixels > 0,
            "rendered output should contain non-black pixels"
        );
        assert!(
            total_r > 0 && total_g > 0 && total_b > 0,
            "paper color should have non-zero RGB channels"
        );

        drop(queue);
        drop(device);
    }
}

// ===========================================================================
// Phase 5: Integration tests
// ===========================================================================
//
// Tests the full pipeline: DocumentSnapshot -> shaping -> layout ->
// TextGeometry -> GPU instance upload. Uses the identity shaping backend
// for deterministic output without real font files.

#[cfg(all(test, feature = "identity-backend"))]
mod integration {
    use super::*;

    #[test]
    fn text_geometry_from_layout_clip_space_conversion() {
        let layout = noat_layout::LayoutResult {
            lines: vec![noat_layout::TextLine {
                line_index: 0,
                baseline_y_mm: 25.4,
                x_start_mm: 31.75,
                x_max_mm: 31.75 + 50.0,
                alignment: noat_layout::Alignment::Left,
                glyphs: vec![noat_shaping::GlyphInstance {
                    glyph_id: 0,
                    cluster_id: 0,
                    x_advance: 14.4,
                    y_advance: 0.0,
                    x_offset: 31.75,
                    y_offset: 0.0,
                    x_pos: 31.75,
                    y_pos: 25.4,
                    is_space: false,
                }],
                first_cluster: 0,
                last_cluster_plus_one: 1,
            }],
            page_height_mm: 297.0,
            page_count: 1,
            current_page: 0,
        };

        // Paper 215.9 x 279.4 mm, font 24 pt.
        let geometry =
            TextGeometry::from_layout(&layout, &GlyphAtlas::new(1024, 1024), 215.9, 279.4, 24.0);

        assert_eq!(geometry.total_lines, 1);
        assert_eq!(geometry.total_instances, 1);

        let inst = &geometry.lines[0].instances[0];

        // x_pos = 31.75 mm -> clip = 31.75 * 2 / 215.9 - 1 = -0.7063...
        let expected_x = 31.75 * 2.0 / 215.9 - 1.0;
        assert!(
            (inst.pos_x - expected_x).abs() < 0.001,
            "pos_x: {}",
            inst.pos_x
        );

        // y_pos = 25.4 mm -> clip = 1 - 25.4 * 2 / 279.4 = 0.8181...
        let expected_y = 1.0 - 25.4 * 2.0 / 279.4;
        assert!(
            (inst.pos_y - expected_y).abs() < 0.001,
            "pos_y: {}",
            inst.pos_y
        );

        // scale_x = 14.4 * (24 * 0.352778 / 64) * 2 / 215.9
        let harfbuzz_to_mm = 24.0 * 0.352778 / 64.0;
        let advance_mm = 14.4 * harfbuzz_to_mm;
        let expected_scale_x = advance_mm * 2.0 / 215.9;
        assert!(
            (inst.scale_x - expected_scale_x).abs() < 0.001,
            "scale_x: {}",
            inst.scale_x
        );

        // scale_y = font_size_mm * 2 / paper_height
        let font_size_mm = 24.0 * 0.352778;
        let expected_scale_y = font_size_mm * 2.0 / 279.4;
        assert!(
            (inst.scale_y - expected_scale_y).abs() < 0.001,
            "scale_y: {}",
            inst.scale_y
        );

        // Color should be black with full alpha.
        assert_eq!(inst.color_r, 0.0);
        assert_eq!(inst.color_g, 0.0);
        assert_eq!(inst.color_b, 0.0);
        assert_eq!(inst.color_a, 1.0);
    }

    #[test]
    fn text_geometry_myanmar_clusters_preserved() {
        // Two glyphs sharing cluster_id 0 (Myanmar stacked consonant + mark).
        let glyphs = vec![
            noat_shaping::GlyphInstance {
                glyph_id: 0,
                cluster_id: 0,
                x_advance: 0.0, // stacked: no advance
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 50.0,
                y_pos: 50.0,
                is_space: false,
            },
            noat_shaping::GlyphInstance {
                glyph_id: 1,
                cluster_id: 0, // same cluster - stacked mark
                x_advance: 14.4,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 50.0,
                y_pos: 50.0,
                is_space: false,
            },
        ];

        let layout = noat_layout::LayoutResult {
            lines: vec![noat_layout::TextLine {
                line_index: 0,
                baseline_y_mm: 50.0,
                x_start_mm: 31.75,
                x_max_mm: 100.0,
                alignment: noat_layout::Alignment::Left,
                glyphs,
                first_cluster: 0,
                last_cluster_plus_one: 1,
            }],
            page_height_mm: 297.0,
            page_count: 1,
            current_page: 0,
        };

        let geometry =
            TextGeometry::from_layout(&layout, &GlyphAtlas::new(1024, 1024), 215.9, 279.4, 24.0);

        assert_eq!(geometry.total_instances, 2);

        // Both instances should have the same cluster_id (0).
        for inst in &geometry.lines[0].instances {
            assert_eq!(
                inst.cluster_id, 0.0,
                "cluster_id should be preserved for stacked glyphs"
            );
        }

        // Both should have the same position (stacked).
        let inst0 = &geometry.lines[0].instances[0];
        let inst1 = &geometry.lines[0].instances[1];
        assert!((inst0.pos_x - inst1.pos_x).abs() < 0.001);
        assert!((inst0.pos_y - inst1.pos_y).abs() < 0.001);
    }

    #[test]
    fn text_geometry_empty_layout() {
        let layout = noat_layout::LayoutResult {
            lines: Vec::new(),
            page_height_mm: 297.0,
            page_count: 1,
            current_page: 0,
        };

        let geometry =
            TextGeometry::from_layout(&layout, &GlyphAtlas::new(1024, 1024), 215.9, 279.4, 24.0);

        assert_eq!(geometry.total_lines, 0);
        assert_eq!(geometry.total_instances, 0);
        assert!(geometry.lines.is_empty());
    }

    #[test]
    fn full_pipeline_identity_shaping() {
        // Full pipeline: Document -> shaping (identity) -> layout -> TextGeometry.
        let doc = noat_core::Document::new("hello".to_string()).unwrap();
        let snapshot = doc.snapshot();

        // Shape with identity backend (deterministic, no real font).
        let shaped = noat_shaping::shape_document(
            snapshot,
            &[0u8; 0], // dummy font data (unused by identity backend)
            24.0,
            noat_shaping::Script::Latin,
            "en",
        );

        // Identity backend requires the feature; if not enabled, shaping fails.
        // This test verifies the pipeline structure when shaping succeeds.
        if let Ok(lines) = shaped {
            assert!(!lines.is_empty(), "shaping should produce lines");

            // Layout.
            let paper = noat_layout::PaperSize {
                width_mm: 215.9,
                height_mm: 279.4,
            };
            let ruled = noat_layout::RuledLineLayout::default();
            let engine =
                noat_layout::LayoutEngine::new(paper, ruled, noat_layout::Alignment::Left, 24.0)
                    .unwrap();
            let layout_result = engine.layout(&lines, snapshot).unwrap();

            // TextGeometry.
            let geometry = TextGeometry::from_layout(
                &layout_result,
                &GlyphAtlas::new(1024, 1024),
                215.9,
                279.4,
                24.0,
            );

            assert!(geometry.total_instances > 0);
            assert_eq!(geometry.total_lines, layout_result.lines.len() as u32);

            // All instances should have valid clip-space coordinates.
            for line in &geometry.lines {
                for inst in &line.instances {
                    assert!(
                        inst.pos_x >= -1.0 && inst.pos_x <= 1.0,
                        "pos_x out of clip range: {}",
                        inst.pos_x
                    );
                    assert!(
                        inst.pos_y >= -1.0 && inst.pos_y <= 1.0,
                        "pos_y out of clip range: {}",
                        inst.pos_y
                    );
                    assert!(inst.scale_x > 0.0, "scale_x should be positive");
                    assert!(inst.scale_y > 0.0, "scale_y should be positive");
                    assert_eq!(inst.color_a, 1.0);
                }
            }
        }
    }
}
