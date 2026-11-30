//! NOAT text shaping: script itemization, font selection and fallback,
//! glyph positions, advances, offsets and clusters.
//!
//! Shaping converts a document's grapheme clusters into positioned
//! glyph instances ready for layout and rendering.
//!
//! # Shaping backends
//!
//! Two backends are available:
//!
//! - **Identity shaping** (default, no features): one glyph per grapheme
//!   cluster, advance = font size. This is a placeholder and must NOT be
//!   used for production rendering. Enabled when the `harfrust-backend`
//!   feature is NOT selected.
//! - **HarfRust shaping** (`harfrust-backend` feature): real HarfBuzz
//!   complex-script shaping via the HarfRust bindings. Required for
//!   correct Myanmar shaping (stacked consonants, kinzi, medials,
//!   reordered vowels, above/below marks, tone marks, asat).
//!
//! See AGENTS.md HarfRust warning: before enabling `harfrust-backend` for
//! production, test Myanmar stacked consonants, kinzi, medials, reordered
//! vowels, above/below marks, tone marks, asat, and mixed English/Myanmar
//! paragraphs against the existing C++ engine.
//!
//! # Offset and index semantics
//!
//! Four distinct concepts are kept separate:
//! - **Grapheme cluster** (UAX #29): user-perceived character unit, used
//!   for cursor movement and backspace in [`noat_core`].
//! - **Myanmar orthographic syllable**: may span multiple UAX #29 clusters
//!   (e.g. kinzi + consonant stack). Not used directly by this crate.
//! - **Shaping cluster**: the `cluster` value from HarfBuzz output;
//!   glyphs sharing a shaping cluster are positioned together.
//! - **Glyph index**: position within the shaped glyph array.
//!
//! The `cluster_id` field on [`GlyphInstance`] maps each glyph to its
//! source grapheme cluster index in the document.

use noat_core::{DocumentError, DocumentSnapshot};
use noat_unicode::{UnicodeError, segment_graphemes};
use thiserror::Error;

// ===========================================================================
// Common types (always compiled)
// ===========================================================================

/// A single positioned glyph instance produced by the shaper.
///
/// All instances sharing a `cluster_id` must receive the same
/// warp/rotation/offset so stacked consonants and marks stay attached.
///
/// Coordinates are in font units at `size` (before layout applies
/// paper-space transform).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphInstance {
    pub glyph_id: u32,
    pub cluster_id: u32,
    pub x_advance: f32,
    pub y_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    pub x_pos: f32,
    pub y_pos: f32,
}

/// Script identifier for itemization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Latin,
    Myanmar,
    Common,
    Unknown,
}

/// Result of shaping a single run (contiguous span with one
/// direction/script/language).
#[derive(Debug, Clone)]
pub struct ShapedRun {
    pub font: String,
    pub size: f32,
    pub glyph_count: u32,
    pub cluster_count: u32,
    pub instances: Vec<GlyphInstance>,
}

/// Result of shaping a single document line.
#[derive(Debug, Clone)]
pub struct ShapedLine {
    pub script: Script,
    pub glyphs: Vec<GlyphInstance>,
    pub total_advance: f32,
}

/// Text direction for shaping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
    Ttb,
    Btt,
}

/// Font selection result.
#[derive(Debug, Clone)]
pub struct FontSelection {
    pub font_name: String,
    pub size_pt: f32,
}

/// Errors from shaping operations.
#[derive(Debug, Clone, Error)]
pub enum ShapingError {
    #[error("unsupported script: {0:?}")]
    UnsupportedScript(Script),
    #[error("font not found: {0}")]
    FontNotFound(String),
    #[error("shaping backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error(transparent)]
    Document(#[from] DocumentError),
    #[error(transparent)]
    Unicode(#[from] UnicodeError),
}

// ===========================================================================
// Shaping backend trait
// ===========================================================================

/// Trait for shaping backends. The identity backend is always available;
/// the HarfRust backend is feature-gated.
trait ShapingBackend {
    fn shape_text(
        &self,
        utf8: &str,
        font_data: &[u8],
        font_size_pt: f32,
        direction: Direction,
        script: Script,
        language: &str,
    ) -> Result<ShapedRun, ShapingError>;
}

/// Identity shaping backend (placeholder).
///
/// Maps each grapheme cluster to one glyph with advance = font size * 0.6.
/// No OpenType features, no kerning, no ligatures, no combining-mark
/// positioning. Not suitable for production rendering.
struct IdentityBackend;

impl ShapingBackend for IdentityBackend {
    fn shape_text(
        &self,
        utf8: &str,
        _font_data: &[u8],
        font_size_pt: f32,
        _direction: Direction,
        _script: Script,
        _language: &str,
    ) -> Result<ShapedRun, ShapingError> {
        let mut instances = Vec::new();
        let mut x_pos: f32 = 0.0;

        for (cluster_id, (start, end)) in (0_u32..).zip(segment_graphemes(utf8)?) {
            let _cluster_text = &utf8[start..end];
            let glyph = GlyphInstance {
                glyph_id: cluster_id,
                cluster_id,
                x_advance: font_size_pt * 0.6,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos,
                y_pos: 0.0,
            };
            instances.push(glyph);
            x_pos += font_size_pt * 0.6;
        }

        Ok(ShapedRun {
            font: "(identity)".to_string(),
            size: font_size_pt,
            glyph_count: instances.len() as u32,
            cluster_count: instances.len() as u32,
            instances,
        })
    }
}

// ===========================================================================
// HarfRust shaping backend (feature-gated)
// ===========================================================================

#[cfg(feature = "harfrust-backend")]
mod harfrust_backend {
    use super::*;

    /// HarfRust-based shaping backend.
    ///
    /// Uses the HarfRust bindings to the HarfBuzz C library for complex
    /// script shaping including Myanmar stacked consonants, kinzi,
    /// medials, vowel signs, tone marks, and asat.
    pub struct HarfRustBackend;

    impl super::ShapingBackend for HarfRustBackend {
        fn shape_text(
            &self,
            utf8: &str,
            font_data: &[u8],
            font_size_pt: f32,
            direction: Direction,
            script: Script,
            language: &str,
        ) -> Result<ShapedRun, ShapingError> {
            if font_data.is_empty() {
                return Err(ShapingError::FontNotFound("empty font data".to_string()));
            }

            // Create HarfBuzz blob from font data
            let blob = harfrust::hb::Blob::create(
                font_data,
                harfrust::hb::MemoryMode::READONLY,
                None,
                None,
            );
            if blob.is_empty() {
                return Err(ShapingError::FontNotFound(
                    "failed to create font blob".to_string(),
                ));
            }

            let face = harfrust::hb::Face::create(&blob, 0);
            let font = harfrust::hb::Font::create(&face);
            font.set_scale((font_size_pt * 64.0) as i32, (font_size_pt * 64.0) as i32);

            let mut buf = harfrust::hb::Buffer::create();
            buf.add_utf8(utf8, 0, utf8.len() as i32, 0, utf8.len() as i32);

            let dir = match direction {
                Direction::Ltr => harfrust::hb::Direction::LTR,
                Direction::Rtl => harfrust::hb::Direction::RTL,
                Direction::Ttb => harfrust::hb::Direction::TTB,
                Direction::Btt => harfrust::hb::Direction::BTT,
            };
            buf.set_direction(dir);

            let scr = match script {
                Script::Myanmar => harfrust::hb::Script::MYANMAR,
                Script::Latin => harfrust::hb::Script::LATIN,
                Script::Common => harfrust::hb::Script::COMMON,
                Script::Unknown => harfrust::hb::Script::INVALID,
            };
            buf.set_script(scr);

            let lang = harfrust::hb::Language::from_string(language);
            buf.set_language(lang);

            harfrust::hb::shape(&font, &mut buf, &[]);

            let (infos, positions) = buf.glyph_infos_and_positions();
            if infos.is_empty() {
                return Ok(ShapedRun {
                    font: "(harfrust)".to_string(),
                    size: font_size_pt,
                    glyph_count: 0,
                    cluster_count: 0,
                    instances: Vec::new(),
                });
            }

            // Build dense cluster ID mapping (all glyphs sharing an hb
            // cluster value get one dense id, mirroring the C++ impl).
            let mut next_cluster: u32 = 0;
            let mut max_cluster: u32 = 0;
            for info in &infos {
                max_cluster = max_cluster.max(info.cluster());
            }
            let mut cluster_map: Vec<u32> = vec![u32::MAX; (max_cluster + 1) as usize];

            let mut instances = Vec::with_capacity(infos.len());
            let mut pen_x: f32 = 0.0;
            let mut pen_y: f32 = 0.0;

            for (info, pos) in infos.iter().zip(positions.iter()) {
                let hb_cluster = info.cluster();
                if cluster_map[hb_cluster as usize] == u32::MAX {
                    cluster_map[hb_cluster as usize] = next_cluster;
                    next_cluster += 1;
                }
                let dense_cluster = cluster_map[hb_cluster as usize];

                instances.push(GlyphInstance {
                    glyph_id: info.codepoint(),
                    cluster_id: dense_cluster,
                    x_advance: pos.x_advance() as f32 / 64.0,
                    y_advance: pos.y_advance() as f32 / 64.0,
                    x_offset: pos.x_offset() as f32 / 64.0,
                    y_offset: pos.y_offset() as f32 / 64.0,
                    x_pos: pen_x,
                    y_pos: pen_y,
                });
                pen_x += instances.last().unwrap().x_advance;
                pen_y += instances.last().unwrap().y_advance;
            }

            Ok(ShapedRun {
                font: "(harfrust)".to_string(),
                size: font_size_pt,
                glyph_count: instances.len() as u32,
                cluster_count: next_cluster,
                instances,
            })
        }
    }
}

// ===========================================================================
// Backend selection
// ===========================================================================

fn select_backend() -> Box<dyn ShapingBackend> {
    #[cfg(feature = "harfrust-backend")]
    {
        Box::new(harfrust_backend::HarfRustBackend)
    }
    #[cfg(not(feature = "harfrust-backend"))]
    {
        Box::new(IdentityBackend)
    }
}

// ===========================================================================
// Public API
// ===========================================================================

/// Shape UTF-8 text into positioned glyph instances.
///
/// This is the low-level shaping function, mirroring the C++
/// `noat::shape_text()` in `shape_run.cpp`.
///
/// # Arguments
/// * `utf8` - UTF-8 encoded text to shape
/// * `font_data` - raw font file bytes (TTF/OTF)
/// * `font_size_pt` - font size in points
/// * `direction` - text direction (Ltr, Rtl, Ttb, Btt)
/// * `script` - script for OpenType feature selection
/// * `language` - language tag (e.g. "en", "my")
///
/// # Errors
/// Returns [`ShapingError`] if the font data is empty, the script is
/// unsupported, or shaping fails.
///
/// # Example
/// ```ignore
/// let run = shape_text("hello", font_data, 24.0,
///     Direction::Ltr, Script::Latin, "en")?;
/// ```
pub fn shape_text(
    utf8: &str,
    font_data: &[u8],
    font_size_pt: f32,
    direction: Direction,
    script: Script,
    language: &str,
) -> Result<ShapedRun, ShapingError> {
    let backend = select_backend();
    backend.shape_text(utf8, font_data, font_size_pt, direction, script, language)
}

/// Shape a document's text into per-line glyph instances.
///
/// Each grapheme cluster from the document snapshot becomes one line
/// (line breaking is handled by [`noat_layout`]). The `font_data` is
/// passed through to the shaping backend.
///
/// # Arguments
/// * `snapshot` - immutable document snapshot from [`noat_core`]
/// * `font_data` - raw font file bytes
/// * `font_size_pt` - font size in points
/// * `script` - script for OpenType feature selection
/// * `language` - language tag
///
/// # Errors
/// Returns [`ShapingError`] if shaping fails.
pub fn shape_document(
    snapshot: &DocumentSnapshot,
    font_data: &[u8],
    font_size_pt: f32,
    script: Script,
    language: &str,
) -> Result<Vec<ShapedLine>, ShapingError> {
    let mut lines = Vec::new();

    for (global_cluster_idx, cluster) in snapshot.clusters.iter().enumerate() {
        let (start, end) = cluster.utf8_range;
        let cluster_text = &snapshot.text[start..end];

        let mut run = shape_text(
            cluster_text,
            font_data,
            font_size_pt,
            Direction::Ltr,
            script,
            language,
        )?;

        // Offset cluster_ids by global cluster index so they are dense
        // across the entire document, not per-line.
        for glyph in &mut run.instances {
            glyph.cluster_id += global_cluster_idx as u32;
        }

        lines.push(ShapedLine {
            script,
            total_advance: run.instances.iter().map(|g| g.x_advance).sum(),
            glyphs: run.instances,
        });
    }

    Ok(lines)
}

/// Identify the script of a UTF-8 byte sequence.
///
/// Returns [`Script::Myanmar`] if all characters are in the Myanmar
/// block (U+1000-U+109F), [`Script::Latin`] otherwise.
pub fn identify_script(bytes: &[u8]) -> Result<Script, UnicodeError> {
    noat_unicode::validate_utf8(bytes)?;
    if let Ok(s) = std::str::from_utf8(bytes)
        && s.chars().all(|c| matches!(c, '\u{1000}'..='\u{109F}'))
    {
        return Ok(Script::Myanmar);
    }
    Ok(Script::Latin)
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_instance_defaults() {
        let g = GlyphInstance {
            glyph_id: 0,
            cluster_id: 0,
            x_advance: 14.4,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            x_pos: 0.0,
            y_pos: 0.0,
        };
        assert_eq!(g.x_advance, 14.4);
    }

    #[test]
    fn identify_myanmar_script() {
        let myanmar_bytes = "\u{1000}".as_bytes(); // Myanmar letter ka
        assert_eq!(identify_script(myanmar_bytes).unwrap(), Script::Myanmar);
        assert_eq!(identify_script(b"a").unwrap(), Script::Latin);
    }

    #[test]
    fn shaping_error_display() {
        let err = ShapingError::FontNotFound("NotoSans".to_string());
        assert_eq!(err.to_string(), "font not found: NotoSans");
    }

    #[test]
    fn shape_empty_document() {
        let doc = noat_core::Document::default();
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        assert!(lines.is_empty());
    }

    #[test]
    fn shape_single_cluster_identity() {
        let mut doc = noat_core::Document::new("a".to_string()).unwrap();
        doc.set_selection(noat_core::Selection::new(1, 1).expect("valid selection"))
            .unwrap();
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].glyphs.len(), 1);
        assert_eq!(lines[0].total_advance, 24.0 * 0.6);
    }

    #[test]
    fn shape_multiple_clusters_identity() {
        let doc = noat_core::Document::new("abc".to_string()).unwrap();
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        assert_eq!(lines.len(), 3);
        for line in &lines {
            assert_eq!(line.glyphs.len(), 1);
        }
    }

    #[test]
    fn shape_document_empty_font_data() {
        let doc = noat_core::Document::new("a".to_string()).unwrap();
        // With identity backend (default), empty font data is OK.
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn cluster_ids_are_dense() {
        let doc = noat_core::Document::new("abc".to_string()).unwrap();
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        // One line per grapheme cluster ("abc" = 3 clusters)
        assert_eq!(lines.len(), 3);
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(line.glyphs[0].cluster_id, i as u32);
        }
    }

    #[test]
    fn glyph_positions_accumulate_within_run() {
        // Shape "ab" as a single run to verify positions accumulate
        let run = shape_text("ab", &[], 24.0, Direction::Ltr, Script::Latin, "en").unwrap();
        assert_eq!(run.glyph_count, 2);
        // First glyph at x=0
        assert_eq!(run.instances[0].x_pos, 0.0);
        // Second glyph at x = first advance
        assert!((run.instances[1].x_pos - 24.0 * 0.6).abs() < 0.001);
    }
}
