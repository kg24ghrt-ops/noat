//! NOAT text shaping: script itemization, font selection and fallback,
//! glyph positions, advances, offsets and clusters.
//!
//! Shaping converts a document's grapheme clusters into positioned
//! glyph instances ready for layout and rendering.
//!
//! # Shaping backends
//!
//! The default build uses no external shaping engine (identity shaping:
//! one glyph per cluster, advance = font size). The `harfrust-backend`
//! feature enables HarfRust as a candidate backend — see AGENTS.md
//! HarfRust warning for required Myanmar conformance tests before
//! production adoption.

use noat_core::{DocumentError, DocumentSnapshot};
use noat_unicode::UnicodeError;

/// A positioned glyph instance produced by the shaper.
///
/// All instances sharing a `cluster_id` must receive the same
/// warp/rotation/offset so stacked consonants and marks stay attached.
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

/// Result of shaping a single document line.
#[derive(Debug, Clone)]
pub struct ShapedLine {
    pub script: Script,
    pub glyphs: Vec<GlyphInstance>,
    pub total_advance: f32,
}

/// Font selection result.
#[derive(Debug, Clone)]
pub struct FontSelection {
    pub font_name: String,
    pub size_pt: f32,
}

/// Errors from shaping operations.
#[derive(Debug, Clone, thiserror::Error)]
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

/// Shape a document's text into per-line glyph instances.
///
/// Default (no `harfrust-backend` feature): identity shaping where
/// each grapheme cluster maps to one glyph with advance = font size.
pub fn shape_document(
    snapshot: &DocumentSnapshot,
    font_size: f32,
) -> Result<Vec<ShapedLine>, ShapingError> {
    let mut lines = Vec::new();
    let mut line_glyphs = Vec::new();
    let mut x_pos: f32 = 0.0;

    for (i, _cluster) in snapshot.clusters.iter().enumerate() {
        // Simple line break: treat each cluster as its own line for now.
        // Real line breaking is handled by noat-layout.
        if !line_glyphs.is_empty() {
            lines.push(ShapedLine {
                script: Script::Latin,
                glyphs: line_glyphs.clone(),
                total_advance: x_pos,
            });
            line_glyphs.clear();
            x_pos = 0.0;
        }

        let glyph = GlyphInstance {
            glyph_id: i as u32,
            cluster_id: i as u32,
            x_advance: font_size * 0.6,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            x_pos,
            y_pos: 0.0,
        };
        line_glyphs.push(glyph);
        x_pos += font_size * 0.6;
    }

    if !line_glyphs.is_empty() {
        lines.push(ShapedLine {
            script: Script::Latin,
            glyphs: line_glyphs,
            total_advance: x_pos,
        });
    }

    Ok(lines)
}

/// Identify the script of a grapheme cluster from its UTF-8 bytes.
pub fn identify_script(bytes: &[u8]) -> Result<Script, UnicodeError> {
    noat_unicode::validate_utf8(bytes)?;
    // Simple heuristic: Myanmar block (U+1000-U+109F)
    if let Ok(s) = std::str::from_utf8(bytes)
        && s.chars().all(|c| matches!(c, '\u{1000}'..='\u{109F}'))
    {
        return Ok(Script::Myanmar);
    }
    Ok(Script::Latin)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_empty_document() {
        let doc = noat_core::Document::default();
        let lines = shape_document(doc.snapshot(), 24.0).unwrap();
        assert!(lines.is_empty());
    }

    #[test]
    fn shape_single_cluster() {
        let mut doc = noat_core::Document::new("a".to_string()).unwrap();
        doc.set_selection(noat_core::Selection::new(1, 1).unwrap())
            .unwrap();
        let lines = shape_document(doc.snapshot(), 24.0).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].glyphs.len(), 1);
        assert_eq!(lines[0].total_advance, 24.0 * 0.6);
    }

    #[test]
    fn shape_multiple_clusters() {
        let doc = noat_core::Document::new("abc".to_string()).unwrap();
        let lines = shape_document(doc.snapshot(), 24.0).unwrap();
        assert_eq!(lines.len(), 3);
        for line in &lines {
            assert_eq!(line.glyphs.len(), 1);
        }
    }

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
}
