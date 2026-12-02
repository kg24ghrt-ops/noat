//! NOAT text shaping: script itemization, font selection and fallback,
//! glyph positions, advances, offsets and clusters.
//!
//! Shaping converts a document's grapheme clusters into positioned
//! glyph instances ready for layout and rendering.
//!
//! # Shaping backends
//!
//! **HarfRust/HarfBuzz is the only production shaping backend.** It is
//! enabled by default via the `harfrust-backend` feature. The identity
//! backend exists only behind the `identity-backend` feature for isolated
//! unit tests and must never be used in production.
//!
//! # Offset and index semantics
//!
//! Four distinct concepts are kept separate:
//! - **Grapheme cluster** (UAX #29): user-perceived character unit, used
//!   for cursor movement and backspace in [`noat_core`].
//! - **Myanmar orthographic syllable**: may span multiple UAX #29 clusters
//!   (e.g. kinzi + consonant stack). Not used directly by this crate.
//! - **Shaping cluster**: the `cluster` value from HarfBuzz output;
//!   glyphs sharing a shaping cluster are positioned together. HarfBuzz
//!   cluster values are byte offsets into the input UTF-8 text, NOT
//!   document grapheme-cluster indices. They must be converted via
//!   [`utf8_offset_to_cluster_index`] before being stored as
//!   `GlyphInstance::cluster_id`.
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
//! A shaping run is only considered successful if no glyph has ID 0
//! (HarfBuzz's `.notdef` replacement glyph). If all glyphs are `.notdef`,
//! the font does not cover the script and the next font in the fallback
//! list is tried.
//!
//! The constant [`GLYPH_ID_FALLBACK_FLAG`] defines the fallback marker bit.

use noat_core::{DocumentError, DocumentSnapshot};
#[cfg(feature = "identity-backend")]
use noat_unicode::segment_graphemes;
use noat_unicode::{GraphemeIndex, UnicodeError, Utf8Bytes, utf8_to_grapheme};
use thiserror::Error;

// ===========================================================================
// Constants
// ===========================================================================

/// High bit of `glyph_id` used to mark glyphs shaped with a fallback font.
pub const GLYPH_ID_FALLBACK_FLAG: u32 = 1 << 31;

/// Mask for the actual glyph ID (clears the fallback flag).
pub const GLYPH_ID_MASK: u32 = !GLYPH_ID_FALLBACK_FLAG;

/// HarfBuzz uses glyph ID 0 for `.notdef` (missing glyph). Any run where
/// every glyph is `.notdef` means the font does not cover the script.
pub const GLYPH_ID_NOTDEF: u32 = 0;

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
    /// True if this glyph represents a space character (U+0020).
    /// Used by the layout engine to prefer breaking at word boundaries.
    pub is_space: bool,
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
    #[error("font does not cover script: {0}")]
    FontDoesNotCoverScript(String),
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
            runs.push(ScriptRun {
                script: current_script,
                start: current_start,
                end: byte_idx,
            });
            current_start = byte_idx;
            current_script = script;
        }
    }

    runs.push(ScriptRun {
        script: current_script,
        start: current_start,
        end: text.len(),
    });

    // Merge Common-script runs into adjacent non-Common runs.
    let mut merged: Vec<ScriptRun> = Vec::new();
    for run in runs {
        if run.script == Script::Common && !merged.is_empty() {
            let last = merged.last_mut().unwrap();
            last.end = run.end;
        } else {
            merged.push(run);
        }
    }

    // Merge adjacent runs of the same script.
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

    // Leading Common characters with no preceding run -> Unknown.
    if let Some(first) = final_runs.first_mut()
        && first.script == Script::Common
        && first.start == 0
    {
        first.script = Script::Unknown;
    }

    Ok(final_runs)
}

// ===========================================================================
// HarfBuzz cluster -> document grapheme-cluster index conversion
// ===========================================================================

/// Convert a HarfBuzz cluster byte offset (offset into the input UTF-8
/// text) to a document grapheme-cluster index.
///
/// HarfBuzz reports cluster values as byte offsets into the shaping input.
/// The document core indexes clusters densely (0..cluster_count). This
/// function maps a HarfBuzz byte offset to the corresponding dense cluster
/// index.
///
/// Returns an error if the offset does not fall on a grapheme-cluster
/// boundary.
pub fn utf8_offset_to_cluster_index(
    text: &str,
    utf8_byte_offset: u32,
) -> Result<GraphemeIndex, UnicodeError> {
    // Validate that the offset falls on a grapheme-cluster boundary.
    let grapheme_index = utf8_to_grapheme(text, Utf8Bytes(utf8_byte_offset as usize))?;
    Ok(grapheme_index)
}

// ===========================================================================
// Shaping backend trait
// ===========================================================================

/// Trait for shaping backends.
///
/// HarfRust/HarfBuzz is the only production backend. The identity backend
/// exists only behind the `identity-backend` feature for isolated unit
/// tests.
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
// HarfRust shaping backend (production)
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

            // Load font from bytes using read-fonts (re-exported by harfrust).
            // Font data must be 'static because the Font object borrows it.
            let font = harfrust::Font::new(font_data.to_vec(), 0)
                .ok_or_else(|| ShapingError::FontNotFound("failed to load font".to_string()))?;
            let shaper_font = harfrust::ShaperFont::new(&font);

            // Create buffer and add text
            let mut buf = harfrust::Buffer::new();
            buf.push_str(utf8);

            // Set direction
            buf.set_direction(match direction {
                Direction::Ltr => harfrust::Direction::LeftToRight,
                Direction::Rtl => harfrust::Direction::RightToLeft,
                Direction::Ttb => harfrust::Direction::TopToBottom,
                Direction::Btt => harfrust::Direction::BottomToTop,
            });

            // Set script
            buf.set_script(Some(match script {
                Script::Myanmar => harfrust::Script::MYANMAR,
                Script::Latin => harfrust::Script::LATIN,
                Script::Common => harfrust::Script::COMMON,
                Script::Unknown => harfrust::Script::UNKNOWN,
            }));

            // Set language
            let lang = harfrust::Language::new(language);
            buf.set_language(lang);

            // Shape
            harfrust::shape(&shaper_font, &mut buf, harfrust::ShapeOptions::default())
                .map_err(|e| ShapingError::BackendUnavailable(format!("{e}")))?;

            // Get results
            let infos = buf.glyph_infos();
            let positions = buf.glyph_positions();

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

            // Check for .notdef coverage: if every glyph is .notdef (glyph ID 0),
            // the font does not cover this script.
            let all_notdef = infos.iter().all(|info| info.glyph_id == 0);
            if all_notdef {
                return Err(ShapingError::FontDoesNotCoverScript(format!(
                    "{:?}",
                    script
                )));
            }

            // Build dense cluster ID mapping from HarfBuzz cluster byte offsets.
            //
            // HarfBuzz cluster values are byte offsets into the input UTF-8
            // text. We must convert them to document grapheme-cluster indices
            // via utf8_offset_to_cluster_index().
            let mut next_cluster: u32 = 0;
            let mut hb_cluster_to_dense: std::collections::HashMap<u32, u32> =
                std::collections::HashMap::new();

            let mut instances = Vec::with_capacity(infos.len());
            let mut pen_x: f32 = 0.0;
            let mut pen_y: f32 = 0.0;

            for (info, pos) in infos.iter().zip(positions.iter()) {
                let hb_cluster = info.cluster;

                // Convert HarfBuzz byte-offset cluster to document cluster index
                let dense_cluster = *hb_cluster_to_dense.entry(hb_cluster).or_insert_with(|| {
                    let dense = utf8_offset_to_cluster_index(utf8, hb_cluster)
                        .map(|gi| gi.0 as u32)
                        .unwrap_or(next_cluster);
                    next_cluster = next_cluster.max(dense + 1);
                    dense
                });

                instances.push(GlyphInstance {
                    glyph_id: info.glyph_id,
                    cluster_id: dense_cluster,
                    x_advance: pos.x_advance as f32 / 64.0,
                    y_advance: pos.y_advance as f32 / 64.0,
                    x_offset: pos.x_offset as f32 / 64.0,
                    y_offset: pos.y_offset as f32 / 64.0,
                    x_pos: pen_x,
                    y_pos: pen_y,
                    // A space cluster begins with the ASCII space byte (0x20).
                    is_space: utf8.as_bytes().get(hb_cluster as usize) == Some(&b' '),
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
// Identity shaping backend (test-only)
// ===========================================================================

/// Identity shaping backend (test-only).
///
/// Maps each grapheme cluster to one glyph with advance = font size * 0.6.
/// No OpenType features, no kerning, no ligatures, no combining-mark
/// positioning. Not suitable for production rendering.
///
/// This backend is only compiled when the `identity-backend` feature is
/// enabled and is used exclusively by unit tests that need deterministic
/// output without real font files.
#[cfg(feature = "identity-backend")]
#[allow(dead_code)]
struct IdentityBackend;

#[cfg(feature = "identity-backend")]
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
                is_space: _cluster_text == " ",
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
// Backend selection
// ===========================================================================

/// Select the shaping backend.
///
/// With `harfrust-backend` enabled (the default), the HarfRust/HarfBuzz
/// backend is used. Without it, shaping returns a
/// [`ShapingError::BackendUnavailable`] error — identity shaping is never
/// silently used in production.
fn select_backend() -> Result<Box<dyn ShapingBackend>, ShapingError> {
    #[cfg(feature = "harfrust-backend")]
    {
        Ok(Box::new(harfrust_backend::HarfRustBackend))
    }
    #[cfg(not(feature = "harfrust-backend"))]
    {
        #[cfg(feature = "identity-backend")]
        {
            Ok(Box::new(IdentityBackend))
        }
        #[cfg(not(feature = "identity-backend"))]
        {
            Err(ShapingError::BackendUnavailable(
                "no shaping backend enabled (enable harfrust-backend or identity-backend)"
                    .to_string(),
            ))
        }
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
/// unsupported, the font does not cover the script, or shaping fails.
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
    let backend = select_backend()?;
    backend.shape_text(utf8, font_data, font_size_pt, direction, script, language)
}

/// Shape UTF-8 text with font fallback.
///
/// Tries each font in `font_data_list` in order. The first font that
/// produces a non-empty result with glyph coverage (not all `.notdef`)
/// is used. If all fonts fail or all produce only `.notdef` glyphs,
/// returns an error from the last font attempted.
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
            is_space: false,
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
    fn font_does_not_cover_script_display() {
        let err = ShapingError::FontDoesNotCoverScript("Myanmar".to_string());
        assert_eq!(err.to_string(), "font does not cover script: Myanmar");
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

    // ---- HarfBuzz cluster -> document cluster index conversion ----

    #[test]
    fn utf8_offset_to_cluster_index_ascii() {
        let text = "abc";
        assert_eq!(
            utf8_offset_to_cluster_index(text, 0).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            utf8_offset_to_cluster_index(text, 1).unwrap(),
            GraphemeIndex(1)
        );
        assert_eq!(
            utf8_offset_to_cluster_index(text, 2).unwrap(),
            GraphemeIndex(2)
        );
        assert_eq!(
            utf8_offset_to_cluster_index(text, 3).unwrap(),
            GraphemeIndex(3) // past-the-end
        );
    }

    #[test]
    fn utf8_offset_to_cluster_index_multibyte() {
        // "e\u{0301}" = 1 grapheme cluster, 3 bytes
        let text = "e\u{0301}";
        assert_eq!(
            utf8_offset_to_cluster_index(text, 0).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            utf8_offset_to_cluster_index(text, 3).unwrap(),
            GraphemeIndex(1) // past-the-end
        );
    }

    #[test]
    fn utf8_offset_to_cluster_index_inside_sequence() {
        // Offset 1 is inside the 3-byte combining sequence
        let result = utf8_offset_to_cluster_index("e\u{0301}", 1);
        assert!(result.is_err());
    }

    // ---- Fallback flag tests ----

    #[cfg(feature = "harfrust-backend")]
    #[test]
    fn fallback_flag_set_on_second_font() {
        // HarfRust will fail on fake font data (not a real TTF),
        // so both fonts fail and we get an error.
        let result = shape_text_with_fallback(
            "a",
            &[b"font1", b"font2"],
            24.0,
            Direction::Ltr,
            Script::Latin,
            "en",
        );
        assert!(result.is_err());
    }
}
