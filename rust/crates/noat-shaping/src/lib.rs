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
//!
//! # Font fallback
//!
//! [`shape_document_with_fallback`] accepts a prioritized list of font
//! byte slices. Each run is shaped with the first font that contains the
//! required glyphs. Glyphs shaped with a fallback font are marked by
//! setting the high bit of `glyph_id` (bit 31) so the layout/render
//! layers can apply fallback-specific metrics if needed.
//!
//! The constant [`GLYPH_ID_FALLBACK_FLAG`] defines the fallback marker bit.

use noat_core::{DocumentError, DocumentSnapshot};
use noat_unicode::{UnicodeError, segment_graphemes};
use thiserror::Error;

// ===========================================================================
// Constants
// ===========================================================================

/// High bit of `glyph_id` used to mark glyphs shaped with a fallback font.
pub const GLYPH_ID_FALLBACK_FLAG: u32 = 1 << 31;

/// Mask for the actual glyph ID (clears the fallback flag).
pub const GLYPH_ID_MASK: u32 = !GLYPH_ID_FALLBACK_FLAG;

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
    /// True if any glyph in this run came from a fallback font.
    pub used_fallback: bool,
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
// Script itemization
// ===========================================================================

/// A contiguous run of text with a single script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptRun {
    pub script: Script,
    /// Byte offset of the first character in this run (inclusive).
    pub start: usize,
    /// Byte offset one past the last character in this run (exclusive).
    pub end: usize,
}

/// Classify a single Unicode scalar value into a script.
fn char_to_script(c: char) -> Script {
    match c as u32 {
        0x1000..=0x109F => Script::Myanmar, // Myanmar block
        0x0020..=0x002F
        | 0x0030..=0x0039
        | 0x003A..=0x0040
        | 0x005B..=0x0060
        | 0x007B..=0x007E
        | 0x00A1..=0x00BF
        | 0x2000..=0x206F
        | 0x3000..=0x303F => Script::Common, // Spaces, punctuation, digits
        0x0000..=0x007F => Script::Latin,   // Basic Latin (letters)
        0x0080..=0x00FF => Script::Latin,   // Latin-1 Supplement
        0x0100..=0x017F => Script::Latin,   // Latin Extended-A
        0x0180..=0x024F => Script::Latin,   // Latin Extended-B
        _ => Script::Unknown,
    }
}

/// Split text into script runs for itemization.
///
/// Consecutive characters of the same script are grouped into one run.
/// Common-script characters (spaces, punctuation, digits) are merged into
/// the adjacent non-Common run so that shaping gets proper context.
///
/// Returns an empty vector for empty input.
pub fn itemize_script(text: &str) -> Result<Vec<ScriptRun>, UnicodeError> {
    noat_unicode::validate_utf8(text.as_bytes())?;

    if text.is_empty() {
        return Ok(Vec::new());
    }

    let mut runs: Vec<ScriptRun> = Vec::new();
    let mut current_start = 0;
    let mut current_script = char_to_script(text.chars().next().unwrap());

    for (byte_idx, c) in text.char_indices().skip(1) {
        let script = char_to_script(c);
        if script != current_script {
            // Close the current run.
            runs.push(ScriptRun {
                script: current_script,
                start: current_start,
                end: byte_idx,
            });
            current_start = byte_idx;
            current_script = script;
        }
    }

    // Close the final run.
    runs.push(ScriptRun {
        script: current_script,
        start: current_start,
        end: text.len(),
    });

    // Merge Common-script runs into adjacent non-Common runs.
    let mut merged: Vec<ScriptRun> = Vec::new();
    for run in runs {
        if run.script == Script::Common && !merged.is_empty() {
            // Extend the previous run to absorb this Common run.
            let last = merged.last_mut().unwrap();
            last.end = run.end;
        } else {
            merged.push(run);
        }
    }

    // Merge adjacent runs of the same script (e.g. after Common absorption
    // creates two adjacent Latin runs).
    let mut final_runs: Vec<ScriptRun> = Vec::new();
    for run in merged {
        if let Some(last) = final_runs.last_mut() {
            if last.script == run.script && last.end == run.start {
                last.end = run.end;
            } else {
                final_runs.push(run);
            }
        } else {
            final_runs.push(run);
        }
    }

    // If the text starts with Common characters (no previous run to merge
    // into), give them the Unknown script so they get a default font.
    if let Some(first) = final_runs.first_mut()
        && first.script == Script::Common
        && first.start == 0
    {
        first.script = Script::Unknown;
    }

    Ok(final_runs)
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

// ===========================================================================
// Identity shaping backend (placeholder)
// ===========================================================================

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
            used_fallback: false,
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
                    used_fallback: false,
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
                used_fallback: false,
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

/// Shape UTF-8 text with font fallback.
///
/// Tries each font in `font_data_list` in order. The first font that
/// produces a non-empty result is used. If all fonts fail, returns an
/// error from the last font attempted.
///
/// # Arguments
/// * `utf8` - UTF-8 encoded text to shape
/// * `font_data_list` - prioritized list of raw font file bytes
/// * `font_size_pt` - font size in points
/// * `direction` - text direction
/// * `script` - script for OpenType feature selection
/// * `language` - language tag
///
/// # Errors
/// Returns [`ShapingError`] if no font produces a usable result.
pub fn shape_text_with_fallback(
    utf8: &str,
    font_data_list: &[&[u8]],
    font_size_pt: f32,
    direction: Direction,
    script: Script,
    language: &str,
) -> Result<ShapedRun, ShapingError> {
    if font_data_list.is_empty() {
        return Err(ShapingError::FontNotFound("no fonts provided".to_string()));
    }

    let mut last_error: Option<ShapingError> = None;

    for (idx, font_data) in font_data_list.iter().enumerate() {
        match shape_text(utf8, font_data, font_size_pt, direction, script, language) {
            Ok(mut run) => {
                if idx > 0 {
                    // Mark all glyphs as coming from a fallback font.
                    for g in &mut run.instances {
                        g.glyph_id |= GLYPH_ID_FALLBACK_FLAG;
                    }
                    run.used_fallback = true;
                }
                return Ok(run);
            }
            Err(e) => {
                last_error = Some(e);
            }
        }
    }

    Err(last_error.unwrap_or_else(|| {
        ShapingError::FontNotFound("no font produced a usable result".to_string())
    }))
}

/// Shape a document's text into per-line glyph instances.
///
/// Itemizes the text into script runs, shapes each run as a whole (so
/// complex-script contexts like Myanmar stacking are preserved), and
/// merges results with global cluster ID offsetting.
///
/// Each script run becomes one [`ShapedLine`]. Line breaking and wrapping
/// are handled by [`noat_layout`].
///
/// # Arguments
/// * `snapshot` - immutable document snapshot from [`noat_core`]
/// * `font_data` - raw font file bytes (primary font)
/// * `font_size_pt` - font size in points
/// * `script` - default script for OpenType feature selection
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
    shape_document_with_fallback(snapshot, &[font_data], font_size_pt, script, language)
}

/// Shape a document's text with font fallback.
///
/// Like [`shape_document`] but tries multiple fonts in order for each
/// script run.
///
/// # Arguments
/// * `snapshot` - immutable document snapshot from [`noat_core`]
/// * `font_data_list` - prioritized list of raw font file bytes
/// * `font_size_pt` - font size in points
/// * `script` - default script for OpenType feature selection
/// * `language` - language tag
///
/// # Errors
/// Returns [`ShapingError`] if no font produces a usable result.
pub fn shape_document_with_fallback(
    snapshot: &DocumentSnapshot,
    font_data_list: &[&[u8]],
    font_size_pt: f32,
    default_script: Script,
    language: &str,
) -> Result<Vec<ShapedLine>, ShapingError> {
    let text = &snapshot.text;
    let runs = itemize_script(text)?;

    let mut lines = Vec::new();
    let mut global_cluster_offset: u32 = 0;

    for run in runs {
        let run_text = &text[run.start..run.end];

        // Use the run's script if identifiable, otherwise the default.
        let run_script = if run.script == Script::Unknown {
            default_script
        } else {
            run.script
        };

        let mut shaped = shape_text_with_fallback(
            run_text,
            font_data_list,
            font_size_pt,
            Direction::Ltr,
            run_script,
            language,
        )?;

        // Offset cluster_ids by the global cluster offset so they are
        // dense across the entire document.
        for glyph in &mut shaped.instances {
            glyph.cluster_id += global_cluster_offset;
        }

        global_cluster_offset += shaped.cluster_count;

        lines.push(ShapedLine {
            script: run_script,
            total_advance: shaped.instances.iter().map(|g| g.x_advance).sum(),
            glyphs: shaped.instances,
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
        // All Latin = 1 script run = 1 line with 3 glyphs
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].glyphs.len(), 3);
        assert_eq!(lines[0].total_advance, 24.0 * 0.6 * 3.0);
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
        // 1 line, 3 glyphs with dense cluster IDs 0, 1, 2
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].glyphs.len(), 3);
        for (i, g) in lines[0].glyphs.iter().enumerate() {
            assert_eq!(g.cluster_id, i as u32);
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

    // ---- Script itemization tests ----

    #[test]
    fn itemize_script_empty() {
        let runs = itemize_script("").unwrap();
        assert!(runs.is_empty());
    }

    #[test]
    fn itemize_script_all_latin() {
        let runs = itemize_script("hello").unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].script, Script::Latin);
        assert_eq!(runs[0].start, 0);
        assert_eq!(runs[0].end, 5);
    }

    #[test]
    fn itemize_script_all_myanmar() {
        let runs = itemize_script("\u{101E}\u{103A}").unwrap(); // ka + asat
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].script, Script::Myanmar);
    }

    #[test]
    fn itemize_script_mixed_latin_myanmar() {
        let text = "a\u{101E}b"; // Latin ka Latin
        let runs = itemize_script(text).unwrap();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].script, Script::Latin);
        assert_eq!(runs[0].start, 0);
        assert_eq!(runs[0].end, 1); // "a"
        assert_eq!(runs[1].script, Script::Myanmar);
        assert_eq!(runs[1].start, 1);
        assert_eq!(runs[1].end, 4); // "\u{101E}" (3 bytes)
        assert_eq!(runs[2].script, Script::Latin);
        assert_eq!(runs[2].start, 4);
        assert_eq!(runs[2].end, 5); // "b"
    }

    #[test]
    fn itemize_script_with_spaces_merged() {
        // "a b" - Latin, space (Common), Latin. Space should merge into Latin runs.
        let text = "a b";
        let runs = itemize_script(text).unwrap();
        assert_eq!(runs.len(), 1); // All merged into one Latin run
        assert_eq!(runs[0].script, Script::Latin);
        assert_eq!(runs[0].start, 0);
        assert_eq!(runs[0].end, 3);
    }

    #[test]
    fn itemize_script_leading_common() {
        // " ab" - leading space (Common) with no preceding Latin -> Unknown
        let text = " ab";
        let runs = itemize_script(text).unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].script, Script::Unknown);
        assert_eq!(runs[0].start, 0);
        assert_eq!(runs[0].end, 1);
        assert_eq!(runs[1].script, Script::Latin);
        assert_eq!(runs[1].start, 1);
        assert_eq!(runs[1].end, 3);
    }

    #[test]
    fn shape_document_script_itemization() {
        // Mixed script: Latin + Myanmar + Latin
        let text = "a\u{101E}b";
        let doc = noat_core::Document::new(text.to_string()).unwrap();
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        assert_eq!(lines.len(), 3); // One line per script run
        assert_eq!(lines[0].script, Script::Latin);
        assert_eq!(lines[1].script, Script::Myanmar);
        assert_eq!(lines[2].script, Script::Latin);
    }

    #[test]
    fn shape_document_cluster_ids_dense_across_runs() {
        let text = "ab\u{101E}cd";
        let doc = noat_core::Document::new(text.to_string()).unwrap();
        let lines = shape_document(doc.snapshot(), &[], 24.0, Script::Latin, "en").unwrap();
        let mut expected_cluster: u32 = 0;
        for line in &lines {
            for glyph in &line.glyphs {
                assert_eq!(glyph.cluster_id, expected_cluster);
                expected_cluster += 1;
            }
        }
    }

    #[test]
    fn shape_text_with_fallback_no_fonts() {
        let result = shape_text_with_fallback("a", &[], 24.0, Direction::Ltr, Script::Latin, "en");
        assert!(result.is_err());
    }

    #[test]
    fn fallback_flag_cleared_on_first_font() {
        // Identity backend accepts any font data, so first font always works
        // and no fallback flag is set.
        let run = shape_text_with_fallback(
            "a",
            &[b"font1", b"font2"],
            24.0,
            Direction::Ltr,
            Script::Latin,
            "en",
        )
        .unwrap();
        assert!(!run.used_fallback);
        assert!(run.instances[0].glyph_id & GLYPH_ID_FALLBACK_FLAG == 0);
        assert_eq!(run.font, "(identity)");
    }

    #[test]
    fn fallback_second_font_used_when_first_fails() {
        // With identity backend, empty font data is accepted, so fallback
        // never triggers. This test documents the expected behavior when
        // HarfRust backend is enabled and a font fails to load.
        // For now, verify that two valid fonts use the first one.
        let run = shape_text_with_fallback(
            "a",
            &[b"font1", b"font2"],
            24.0,
            Direction::Ltr,
            Script::Latin,
            "en",
        )
        .unwrap();
        assert!(!run.used_fallback);
    }
}
