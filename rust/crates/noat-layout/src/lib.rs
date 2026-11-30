//! NOAT text layout: line layout, text positioning, wrapping,
//! and cursor geometry.
//!
//! Takes shaped lines from [`noat_shaping`] and produces positioned
//! text lines on ruled baselines, honoring margins and paper geometry.

use noat_core::{DocumentError, DocumentSnapshot, Selection};
use noat_shaping::ShapedLine;
use thiserror::Error;

/// Errors from layout operations.
#[derive(Debug, Clone, Error, PartialEq)]
pub enum LayoutError {
    #[error("line index out of bounds: {index} >= {len}")]
    LineOutOfBounds { index: usize, len: usize },
    #[error("margin {margin} exceeds paper width {width}")]
    MarginExceedsWidth { margin: f32, width: f32 },
    #[error(transparent)]
    Document(#[from] DocumentError),
}

/// Paper geometry in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaperSize {
    pub width_mm: f32,
    pub height_mm: f32,
}

/// Ruled-line layout constraints.
#[derive(Debug, Clone, Copy)]
pub struct RuledLineLayout {
    pub line_gap_mm: f32,
    pub top_margin_mm: f32,
    pub left_margin_mm: f32,
    pub right_margin_mm: f32,
    pub ruling_weight_mm: f32,
}

/// A positioned text line on a ruled baseline.
#[derive(Debug, Clone)]
pub struct TextLine {
    pub line_index: u32,
    pub baseline_y_mm: f32,
    pub x_start_mm: f32,
    pub x_max_mm: f32,
    pub glyphs: Vec<noat_shaping::GlyphInstance>,
}

/// Layout result: positioned lines and cursor positions.
#[derive(Debug, Clone)]
pub struct LayoutResult {
    pub lines: Vec<TextLine>,
    pub page_height_mm: f32,
}

/// Layout engine: positions shaped text onto ruled baselines.
#[derive(Debug)]
pub struct LayoutEngine {
    paper: PaperSize,
    ruled: RuledLineLayout,
}

impl LayoutEngine {
    pub fn new(paper: PaperSize, ruled: RuledLineLayout) -> Result<Self, LayoutError> {
        if ruled.left_margin_mm + ruled.right_margin_mm >= paper.width_mm {
            return Err(LayoutError::MarginExceedsWidth {
                margin: ruled.left_margin_mm + ruled.right_margin_mm,
                width: paper.width_mm,
            });
        }
        Ok(Self { paper, ruled })
    }

    pub fn layout(&self, shaped: &[ShapedLine], _snapshot: &DocumentSnapshot) -> LayoutResult {
        let mut lines = Vec::new();
        let mut y = self.ruled.top_margin_mm;
        let x_start = self.ruled.left_margin_mm;
        let x_max = self.paper.width_mm - self.ruled.right_margin_mm;

        for (i, shaped_line) in shaped.iter().enumerate() {
            let glyphs: Vec<noat_shaping::GlyphInstance> = shaped_line
                .glyphs
                .iter()
                .map(|g| noat_shaping::GlyphInstance {
                    glyph_id: g.glyph_id,
                    cluster_id: g.cluster_id,
                    x_advance: g.x_advance,
                    y_advance: g.y_advance,
                    x_offset: g.x_offset + x_start,
                    y_offset: g.y_offset + y,
                    x_pos: g.x_pos + x_start,
                    y_pos: g.y_pos + y,
                })
                .collect();

            lines.push(TextLine {
                line_index: i as u32,
                baseline_y_mm: y,
                x_start_mm: x_start,
                x_max_mm: x_max,
                glyphs,
            });

            y += self.ruled.line_gap_mm;
        }

        LayoutResult {
            lines,
            page_height_mm: y.max(self.paper.height_mm),
        }
    }

    pub fn cursor_position_mm(
        &self,
        result: &LayoutResult,
        selection: &Selection,
    ) -> Option<(f32, f32)> {
        let cluster_idx = selection.start;

        // Find the line containing this cluster
        for line in &result.lines {
            for glyph in &line.glyphs {
                if glyph.cluster_id as usize == cluster_idx {
                    return Some((glyph.x_pos, line.baseline_y_mm));
                }
            }
        }
        None
    }

    pub fn paper_size(&self) -> PaperSize {
        self.paper
    }

    pub fn ruled_layout(&self) -> RuledLineLayout {
        self.ruled
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_engine_rejects_excessive_margins() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout {
            line_gap_mm: 7.0,
            top_margin_mm: 25.0,
            left_margin_mm: 150.0,
            right_margin_mm: 100.0,
            ruling_weight_mm: 0.2,
        };
        let result = LayoutEngine::new(paper, ruled);
        assert!(result.is_err());
        matches!(result.unwrap_err(), LayoutError::MarginExceedsWidth { .. });
    }

    #[test]
    fn layout_empty_shaping() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout {
            line_gap_mm: 7.1,
            top_margin_mm: 25.4,
            left_margin_mm: 31.75,
            right_margin_mm: 31.75,
            ruling_weight_mm: 0.22,
        };
        let engine = LayoutEngine::new(paper, ruled).unwrap();
        let doc = noat_core::Document::default();
        let shaped = noat_shaping::shape_document(
            doc.snapshot(),
            &[],
            24.0,
            noat_shaping::Script::Latin,
            "en",
        )
        .unwrap();
        let result = engine.layout(&shaped, doc.snapshot());
        assert!(result.lines.is_empty());
        assert_eq!(result.page_height_mm, 297.0);
    }

    #[test]
    fn layout_single_line() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout {
            line_gap_mm: 7.1,
            top_margin_mm: 25.4,
            left_margin_mm: 31.75,
            right_margin_mm: 31.75,
            ruling_weight_mm: 0.22,
        };
        let engine = LayoutEngine::new(paper, ruled).unwrap();
        let doc = noat_core::Document::new("a".to_string()).unwrap();
        let shaped = noat_shaping::shape_document(
            doc.snapshot(),
            &[],
            24.0,
            noat_shaping::Script::Latin,
            "en",
        )
        .unwrap();
        let result = engine.layout(&shaped, doc.snapshot());
        assert_eq!(result.lines.len(), 1);
        assert_eq!(result.lines[0].baseline_y_mm, 25.4);
        assert_eq!(result.lines[0].x_start_mm, 31.75);
    }

    #[test]
    fn cursor_position_for_first_cluster() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout {
            line_gap_mm: 7.1,
            top_margin_mm: 25.4,
            left_margin_mm: 31.75,
            right_margin_mm: 31.75,
            ruling_weight_mm: 0.22,
        };
        let engine = LayoutEngine::new(paper, ruled).unwrap();
        let doc = noat_core::Document::new("a".to_string()).unwrap();
        let shaped = noat_shaping::shape_document(
            doc.snapshot(),
            &[],
            24.0,
            noat_shaping::Script::Latin,
            "en",
        )
        .unwrap();
        let result = engine.layout(&shaped, doc.snapshot());
        let sel = noat_core::Selection::new(0, 0).unwrap();
        let pos = engine.cursor_position_mm(&result, &sel);
        assert!(pos.is_some());
        let (x, y) = pos.unwrap();
        assert!(x > 31.0); // inside left margin
        assert_eq!(y, 25.4); // on baseline
    }
}
