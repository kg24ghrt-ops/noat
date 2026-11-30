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

use bytemuck::{Pod, Zeroable};
use log::debug;
use noat_core::DocumentSnapshot;
use thiserror::Error;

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
    #[error("pipeline creation failed: {0}")]
    PipelineCreation(String),
    #[error("texture creation failed: {0}")]
    TextureCreation(String),
    #[error("wgpu error: {0}")]
    Wgpu(#[from] wgpu::Error),
}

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
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SdfGlyphInstance {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub color_r: f32,
    pub color_g: f32,
    pub color_b: f32,
    pub color_a: f32,
    pub cluster_id: f32,
    pub pad0: f32,
    pub pad1: f32,
    pub pad2: f32,
}

/// Renderer configuration (no GPU resources created yet).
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

/// Renderer: owns wgpu device, queue, pipelines, and GPU resources.
///
/// Created via [`Renderer::new`] which requires a surface handle and
/// adapter. GPU resource creation is fallible and returns [`RenderError`].
pub struct Renderer {
    config: RendererConfig,
    params: ParamsUniform,
}

impl Renderer {
    /// Create a renderer with the given configuration.
    ///
    /// This does not create any GPU resources; use [`Self::init_device`]
    /// to initialize the wgpu device and surface.
    pub fn new(config: RendererConfig) -> Self {
        debug!(
            "creating renderer config: {}x{} present_mode={:?}",
            config.width, config.height, config.present_mode
        );
        Self {
            config,
            params: ParamsUniform::default(),
        }
    }

    /// Update render parameters from a document snapshot.
    pub fn update_params_from_snapshot(&mut self, snapshot: &DocumentSnapshot) {
        // Document revision can inform render invalidation without
        // logging any document content.
        let _revision = snapshot.revision;
        self.params.content_seed = 4321.0 + (_revision as f32 * 0.001);
    }

    pub fn config(&self) -> &RendererConfig {
        &self.config
    }

    pub fn params(&self) -> &ParamsUniform {
        &self.params
    }

    /// Estimate the uniform buffer size in bytes for the params block.
    pub const fn params_uniform_size() -> usize {
        std::mem::size_of::<ParamsUniform>()
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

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
    fn update_params_from_snapshot_no_panic() {
        let mut renderer = Renderer::new(RendererConfig::default());
        let doc = noat_core::Document::default();
        renderer.update_params_from_snapshot(doc.snapshot());
        // Should not panic and params should be updated
        assert_eq!(renderer.params().content_seed, 4321.0);
    }
}
