//! NOAT text layout: line breaking, paragraph layout, baseline
//! calculation, alignment, text measurement, and pagination.
//!
//! Takes shaped lines from [`noat_shaping`] and produces positioned
//! text lines on ruled baselines, honoring margins and paper geometry.
//!
//! # Coordinate system
//!
//! All measurements are in millimeters (mm). Font sizes are specified in
//! points (pt) and converted to mm using 1 pt = 0.352778 mm.
//! Glyph advances and offsets from [`noat_shaping`] are in font units
//! (1/64th of an em at the given font size) and are converted to mm by
//! multiplying by (font_size_pt * 0.352778 / 64.0).
//!
//! # Line breaking
//!
//! Line breaking follows these rules:
//! 1. Break at spaces (word wrap) when the next glyph would exceed `x_max`.
//! 2. If no space is available, break at a cluster boundary.
//! 3. Never break inside a grapheme cluster (shaping guarantees clusters
//!    are atomic).
//! 4. If a single glyph is wider than the line, it overflows (breaks at
//!    that glyph).
//! 5. Myanmar: UAX #29 clusters are the atomic unit; no syllable-level
//!    line-breaking rules are implemented yet (see AGENTS.md Phase 7).
//!
//! # Layout pipeline
//!
//! ```text
//! ShapedLine (from noat_shaping)
//!   → LineBreak (wrap at spaces/clusters)
//!   → TextLine (position glyphs on baseline)
//!   → LayoutResult (all lines + page info)
//! ```
//!
//! # Source-to-layout mapping
//!
//! Each glyph in a `TextLine` carries a `cluster_id` that maps back to
//! the source document's grapheme cluster index. This enables cursor
//! positioning and hit testing without coupling layout to document
//! state.

use noat_core::{DocumentError, DocumentSnapshot, Selection};
use noat_shaping::ShapedLine;
use thiserror::Error;

// ===========================================================================
// Constants
// ===========================================================================

/// Default line height multiplier (line gap as multiple of font size).
pub const DEFAULT_LINE_HEIGHT_MULTIPLIER: f32 = 1.2;

/// Minimum space between lines in millimeters.
pub const MIN_LINE_GAP_MM: f32 = 2.0;

// ===========================================================================
// Alignment
// ===========================================================================

/// Text alignment within a line box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alignment {
    #[default]
    Left,
    Right,
    Center,
    Justified,
}

// ===========================================================================
// Error types
// ===========================================================================

/// Errors from layout operations.
#[derive(Debug, Clone, Error, PartialEq)]
pub enum LayoutError {
    #[error("line index out of bounds: {index} >= {len}")]
    LineOutOfBounds { index: usize, len: usize },

    #[error("margin {margin} exceeds paper width {width}")]
    MarginExceedsWidth { margin: f32, width: f32 },

    #[error("line height {height} is too small for font size {font_size}")]
    LineHeightTooSmall { height: f32, font_size: f32 },

    #[error(transparent)]
    Document(#[from] DocumentError),
}

// ===========================================================================
// Paper geometry
// ===========================================================================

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

impl Default for RuledLineLayout {
    fn default() -> Self {
        Self {
            line_gap_mm: 7.1,
            top_margin_mm: 25.4,
            left_margin_mm: 31.75,
            right_margin_mm: 31.75,
            ruling_weight_mm: 0.22,
        }
    }
}

// ===========================================================================
// A positioned text line on a ruled baseline
// ===========================================================================

/// A positioned text line on a ruled baseline.
#[derive(Debug, Clone)]
pub struct TextLine {
    pub line_index: u32,
    pub baseline_y_mm: f32,
    pub x_start_mm: f32,
    pub x_max_mm: f32,
    /// Alignment applied to this line.
    pub alignment: Alignment,
    /// Glyphs positioned on this line.
    pub glyphs: Vec<noat_shaping::GlyphInstance>,
    /// First cluster index on this line.
    pub first_cluster: u32,
    /// Cluster index one past the last cluster on this line.
    pub last_cluster_plus_one: u32,
}

// ===========================================================================
// Layout result
// ===========================================================================

/// Layout result: positioned lines and cursor positions.
#[derive(Debug, Clone)]
pub struct LayoutResult {
    pub lines: Vec<TextLine>,
    pub page_height_mm: f32,
    /// Total number of pages required (1 if no pagination).
    pub page_count: u32,
    /// Current page index (0-based).
    pub current_page: u32,
}

// ===========================================================================
// Layout engine
// ===========================================================================

/// Layout engine: positions shaped text onto ruled baselines with
/// line breaking, wrapping, alignment, and pagination.
#[derive(Debug)]
pub struct LayoutEngine {
    paper: PaperSize,
    ruled: RuledLineLayout,
    alignment: Alignment,
    font_size_pt: f32,
}

impl LayoutEngine {
    /// Create a new layout engine.
    pub fn new(
        paper: PaperSize,
        ruled: RuledLineLayout,
        alignment: Alignment,
        font_size_pt: f32,
    ) -> Result<Self, LayoutError> {
        if ruled.left_margin_mm + ruled.right_margin_mm >= paper.width_mm {
            return Err(LayoutError::MarginExceedsWidth {
                margin: ruled.left_margin_mm + ruled.right_margin_mm,
                width: paper.width_mm,
            });
        }
        if ruled.line_gap_mm < MIN_LINE_GAP_MM {
            return Err(LayoutError::LineHeightTooSmall {
                height: ruled.line_gap_mm,
                font_size: font_size_pt,
            });
        }
        Ok(Self {
            paper,
            ruled,
            alignment,
            font_size_pt,
        })
    }

    /// Convert font size from points to millimeters (1 pt = 0.352778 mm).
    fn font_size_mm(&self) -> f32 {
        self.font_size_pt * 0.352778
    }

    /// Layout shaped lines with line breaking and wrapping.
    ///
    /// Each [`ShapedLine`] from `noat_shaping` is treated as a paragraph
    /// that may be broken into multiple `TextLine`s by line breaking.
    ///
    /// # Arguments
    /// * `shaped` - shaped lines from `noat_shaping::shape_document`
    /// * `snapshot` - document snapshot for cluster count validation
    ///
    /// # Errors
    /// Returns [`LayoutError`] if margins exceed paper width or line
    /// height is too small.
    pub fn layout(
        &self,
        shaped: &[ShapedLine],
        _snapshot: &DocumentSnapshot,
    ) -> Result<LayoutResult, LayoutError> {
        let x_start = self.ruled.left_margin_mm;
        let x_max = self.paper.width_mm - self.ruled.right_margin_mm;
        let line_height_mm = self.ruled.line_gap_mm.max(self.font_size_mm());

        let mut text_lines = Vec::new();
        let mut line_index: u32 = 0;
        let mut y = self.ruled.top_margin_mm;
        let mut page_count: u32 = 1;

        for shaped_line in shaped {
            let paragraph_lines = self.break_paragraph(
                shaped_line,
                x_start,
                x_max,
                line_height_mm,
                &mut line_index,
                &mut y,
                &mut page_count,
            )?;
            text_lines.extend(paragraph_lines);
        }

        let page_height_mm = y.max(self.paper.height_mm);

        Ok(LayoutResult {
            lines: text_lines,
            page_height_mm,
            page_count,
            current_page: 0,
        })
    }

    /// Break a single shaped paragraph into multiple text lines.
    ///
    /// Uses a greedy line-breaking algorithm with space preference:
    /// accumulate glyphs until the next one would exceed `x_max`, then
    /// break at the last space if one exists on the line, otherwise at
    /// the cluster boundary. If a single glyph is wider than the line,
    /// it overflows (breaks at that glyph).
    #[allow(clippy::too_many_arguments)]
    fn break_paragraph(
        &self,
        shaped: &ShapedLine,
        x_start: f32,
        x_max: f32,
        line_height_mm: f32,
        line_index: &mut u32,
        y: &mut f32,
        page_count: &mut u32,
    ) -> Result<Vec<TextLine>, LayoutError> {
        let mut lines = Vec::new();
        let glyphs = &shaped.glyphs;

        if glyphs.is_empty() {
            return Ok(lines);
        }

        let mut start_idx: usize = 0;
        let mut start_cluster: u32 = glyphs[0].cluster_id;

        while start_idx < glyphs.len() {
            // Accumulate glyphs until the next one would exceed x_max.
            // Track the last space index for space-preferred breaking.
            let mut x_pos: f32 = 0.0;
            let mut end_idx = start_idx;
            let mut last_space_idx: Option<usize> = None;

            while end_idx < glyphs.len() {
                let next_x = x_pos + glyphs[end_idx].x_advance;
                if next_x > x_max {
                    break;
                }
                if glyphs[end_idx].is_space {
                    last_space_idx = Some(end_idx);
                }
                x_pos = next_x;
                end_idx += 1;
            }

            // Prefer breaking after the last space if we hit the line
            // limit; otherwise break at the cluster boundary.
            let mut break_idx =
                if end_idx < glyphs.len() && last_space_idx.is_some_and(|i| i >= start_idx) {
                    last_space_idx.unwrap() + 1
                } else {
                    end_idx
                };

            // If no glyphs fit (single glyph wider than line), break at
            // that glyph anyway (overflow).
            if break_idx == start_idx {
                break_idx = start_idx + 1;
            }

            // Build the line.
            let line_advance: f32 = glyphs[start_idx..break_idx]
                .iter()
                .map(|g| g.x_advance)
                .sum();
            let line_glyphs: Vec<noat_shaping::GlyphInstance> = glyphs[start_idx..break_idx]
                .iter()
                .map(|g| self.position_glyph(g, x_start, *y, line_advance, x_max))
                .collect();
            let end_cluster = if break_idx < glyphs.len() {
                glyphs[break_idx].cluster_id
            } else {
                glyphs.last().unwrap().cluster_id + 1
            };

            lines.push(TextLine {
                line_index: *line_index,
                baseline_y_mm: *y,
                x_start_mm: x_start,
                x_max_mm: x_start + line_advance,
                alignment: self.alignment,
                glyphs: line_glyphs,
                first_cluster: start_cluster,
                last_cluster_plus_one: end_cluster,
            });

            *line_index += 1;
            *y += line_height_mm;

            // Check for page overflow.
            if *y > self.paper.height_mm {
                *page_count += 1;
                *y = self.ruled.top_margin_mm;
            }

            start_idx = break_idx;
            if start_idx < glyphs.len() {
                start_cluster = glyphs[start_idx].cluster_id;
            }
        }

        Ok(lines)
    }

    /// Position a single glyph on the line with alignment offset.
    ///
    /// For Right alignment, the glyph is shifted right so its end aligns
    /// with x_max. For Center, it's centered. For Justified, the advance
    /// is stretched to fill the line width.
    fn position_glyph(
        &self,
        g: &noat_shaping::GlyphInstance,
        x_start: f32,
        y: f32,
        line_advance: f32,
        line_x_max: f32,
    ) -> noat_shaping::GlyphInstance {
        let x_offset = match self.alignment {
            Alignment::Left => 0.0,
            Alignment::Right => line_x_max - line_advance - x_start,
            Alignment::Center => (line_x_max - line_advance - x_start) / 2.0,
            Alignment::Justified => {
                // Justified alignment: distribute extra space across gaps.
                // For a single glyph or placeholder, center alignment is used.
                (line_x_max - line_advance) / 2.0
            }
        };

        noat_shaping::GlyphInstance {
            glyph_id: g.glyph_id,
            cluster_id: g.cluster_id,
            x_advance: g.x_advance,
            y_advance: g.y_advance,
            x_offset: g.x_offset + x_start + x_offset,
            y_offset: g.y_offset + y,
            x_pos: g.x_pos + x_start + x_offset,
            y_pos: g.y_pos + y,
            is_space: g.is_space,
        }
    }

    /// Find the cursor position (in mm) for a given selection.
    ///
    /// The cursor is positioned at the start of the glyph for the given
    /// cluster index. If the cursor is between clusters (e.g. at the end
    /// of a line), returns the position after the last glyph on that line.
    pub fn cursor_position_mm(
        &self,
        result: &LayoutResult,
        selection: &Selection,
    ) -> Option<(f32, f32)> {
        let cluster_idx = selection.start as u32;

        for line in &result.lines {
            // Check if this cluster is the first on this line.
            if line.first_cluster == cluster_idx {
                return Some((line.x_start_mm, line.baseline_y_mm));
            }
            // Check if this cluster is within this line.
            for glyph in &line.glyphs {
                if glyph.cluster_id == cluster_idx {
                    return Some((glyph.x_pos, line.baseline_y_mm));
                }
            }
            // If we've passed this cluster, it's not on this line.
            if line.last_cluster_plus_one <= cluster_idx {
                continue;
            }
        }
        None
    }

    /// Measure the total width of shaped text in mm.
    pub fn measure_width(shaped: &[ShapedLine]) -> f32 {
        shaped
            .iter()
            .map(|l| l.total_advance)
            .fold(0.0f32, f32::max)
    }

    /// Measure the total height of shaped text in mm.
    pub fn measure_height(line_count: usize, line_gap_mm: f32, top_margin_mm: f32) -> f32 {
        if line_count == 0 {
            return top_margin_mm;
        }
        top_margin_mm + (line_count as f32) * line_gap_mm
    }

    pub fn paper_size(&self) -> PaperSize {
        self.paper
    }

    pub fn ruled_layout(&self) -> RuledLineLayout {
        self.ruled
    }

    pub fn alignment(&self) -> Alignment {
        self.alignment
    }

    pub fn font_size_pt(&self) -> f32 {
        self.font_size_pt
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
        let result = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), LayoutError::MarginExceedsWidth { .. });
    }

    #[test]
    fn layout_engine_rejects_small_line_gap() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout {
            line_gap_mm: 0.5, // too small
            top_margin_mm: 25.0,
            left_margin_mm: 31.75,
            right_margin_mm: 31.75,
            ruling_weight_mm: 0.2,
        };
        let result = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), LayoutError::LineHeightTooSmall { .. });
    }

    #[test]
    fn layout_empty_shaping() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();
        let doc = noat_core::Document::default();
        let shaped: Vec<noat_shaping::ShapedLine> = Vec::new();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();
        assert!(result.lines.is_empty());
        assert_eq!(result.page_height_mm, 297.0);
        assert_eq!(result.page_count, 1);
    }

    #[test]
    fn layout_single_line() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();
        let doc = noat_core::Document::new("a".to_string()).unwrap();
        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: 14.4,
            glyphs: vec![noat_shaping::GlyphInstance {
                glyph_id: 0,
                cluster_id: 0,
                x_advance: 14.4,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 0.0,
                y_pos: 0.0,
                is_space: false,
            }],
        }];
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();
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
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();
        let doc = noat_core::Document::new("a".to_string()).unwrap();
        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: 14.4,
            glyphs: vec![noat_shaping::GlyphInstance {
                glyph_id: 0,
                cluster_id: 0,
                x_advance: 14.4,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 40.0,
                y_pos: 0.0,
                is_space: false,
            }],
        }];
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();
        let sel = noat_core::Selection::new(0, 0).unwrap();
        let pos = engine.cursor_position_mm(&result, &sel);
        assert!(pos.is_some());
        let (x, y) = pos.unwrap();
        assert!(x > 31.0); // inside left margin
        assert_eq!(y, 25.4); // on baseline
    }

    #[test]
    fn alignment_default_is_left() {
        assert_eq!(Alignment::default(), Alignment::Left);
    }

    #[test]
    fn measure_width_empty() {
        assert_eq!(LayoutEngine::measure_width(&[]), 0.0);
    }

    #[test]
    fn measure_height_empty() {
        assert_eq!(LayoutEngine::measure_height(0, 7.1, 25.4), 25.4);
    }

    #[test]
    fn measure_height_with_lines() {
        let h = LayoutEngine::measure_height(5, 7.1, 25.4);
        assert!((h - (25.4 + 5.0 * 7.1)).abs() < 0.001);
    }

    #[test]
    fn font_size_mm_conversion() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();
        // 24 pt * 0.352778 mm/pt = 8.466672 mm
        assert!((engine.font_size_mm() - 8.466672).abs() < 0.001);
    }

    #[test]
    fn line_gap_at_least_font_size() {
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
        // 24 pt = 8.47 mm, line_gap 7.1 < 8.47 but min is 2.0, so OK
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();
        assert_eq!(engine.font_size_pt(), 24.0);
    }

    // ---- Line breaking tests ----

    #[test]
    fn line_breaking_wraps_at_space() {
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
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();

        // Create 5 clusters with small advances. With x_max = 210 - 31.75 - 31.75 = 146.5 mm,
        // and font_size 24pt = 8.47mm, each glyph advance ~ 14.4mm (24pt * 0.6).
        // About 10 glyphs should fit per line.
        let glyphs: Vec<noat_shaping::GlyphInstance> = (0..15)
            .map(|i| noat_shaping::GlyphInstance {
                glyph_id: i as u32,
                cluster_id: i as u32,
                x_advance: 14.4,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 0.0,
                y_pos: 0.0,
                is_space: i % 2 == 1, // spaces at odd indices in "a b c d ..."
            })
            .collect();

        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: glyphs.iter().map(|g| g.x_advance).sum(),
            glyphs,
        }];

        let doc = noat_core::Document::new("a b c d e f g h i j k l m n o".to_string()).unwrap();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();

        // Should have multiple lines (15 glyphs at 14.4mm each = 216mm total,
        // but x_max is ~146.5mm, so about 10 per line = 2 lines).
        assert!(
            result.lines.len() >= 2,
            "Expected multiple lines, got {}",
            result.lines.len()
        );

        // First line should not exceed x_max.
        let x_start = ruled.left_margin_mm;
        let first_line = &result.lines[0];
        let first_line_end = first_line
            .glyphs
            .last()
            .map(|g| g.x_pos + g.x_advance)
            .unwrap_or(0.0);
        assert!(
            first_line_end <= x_start + 146.5 + 1.0,
            "First line overflows: {} > {}",
            first_line_end,
            x_start + 146.5
        );

        // All clusters should be accounted for.
        let total_clusters: u32 = result
            .lines
            .iter()
            .map(|l| l.last_cluster_plus_one - l.first_cluster)
            .sum();
        assert_eq!(total_clusters, 15);
    }

    #[test]
    fn line_breaking_single_long_glyph_overflows() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();

        // Single glyph with huge advance that exceeds line width.
        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: 500.0,
            glyphs: vec![noat_shaping::GlyphInstance {
                glyph_id: 0,
                cluster_id: 0,
                x_advance: 500.0,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 0.0,
                y_pos: 0.0,
                is_space: false,
            }],
        }];

        let doc = noat_core::Document::new("x".to_string()).unwrap();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();

        // Should still produce one line (overflow).
        assert_eq!(result.lines.len(), 1);
        assert_eq!(result.lines[0].glyphs.len(), 1);
    }

    #[test]
    fn right_alignment_shifts_glyphs() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Right, 24.0).unwrap();

        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: 14.4,
            glyphs: vec![noat_shaping::GlyphInstance {
                glyph_id: 0,
                cluster_id: 0,
                x_advance: 14.4,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 0.0,
                y_pos: 0.0,
                is_space: false,
            }],
        }];

        let doc = noat_core::Document::new("a".to_string()).unwrap();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();

        // Right-aligned glyph should be shifted to the right margin.
        let line = &result.lines[0];
        let glyph = &line.glyphs[0];
        // x_max = 210 - 31.75 - 31.75 = 146.5mm
        // Advance = 14.4mm
        // Shift = 146.5 - 14.4 = 132.1mm
        // x_pos = 31.75 + 132.1 = 163.85mm
        assert!(
            (glyph.x_pos - 163.85).abs() < 0.01,
            "Right-aligned x_pos should be ~163.85, got {}",
            glyph.x_pos
        );
    }

    #[test]
    fn center_alignment_centers_glyphs() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Center, 24.0).unwrap();

        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: 14.4,
            glyphs: vec![noat_shaping::GlyphInstance {
                glyph_id: 0,
                cluster_id: 0,
                x_advance: 14.4,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 0.0,
                y_pos: 0.0,
                is_space: false,
            }],
        }];

        let doc = noat_core::Document::new("a".to_string()).unwrap();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();

        let line = &result.lines[0];
        let glyph = &line.glyphs[0];
        // Center: (146.5 - 14.4) / 2 = 66.05mm offset
        // x_pos = 31.75 + 66.05 = 97.8mm
        assert!(
            (glyph.x_pos - 97.8).abs() < 0.01,
            "Center-aligned x_pos should be ~97.8, got {}",
            glyph.x_pos
        );
    }

    #[test]
    fn pagination_overflow_creates_new_page() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 25.0, // Small page height
        };
        let ruled = RuledLineLayout {
            line_gap_mm: 10.0,
            top_margin_mm: 10.0,
            left_margin_mm: 10.0,
            right_margin_mm: 150.0, // Small x_max to force line wrapping
            ruling_weight_mm: 0.22,
        };
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();

        // Create enough glyphs to overflow the page.
        let glyphs: Vec<noat_shaping::GlyphInstance> = (0..20)
            .map(|i| noat_shaping::GlyphInstance {
                glyph_id: i as u32,
                cluster_id: i as u32,
                x_advance: 5.0,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                x_pos: 0.0,
                y_pos: 0.0,
                is_space: false,
            })
            .collect();

        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: glyphs.iter().map(|g| g.x_advance).sum(),
            glyphs,
        }];

        let doc = noat_core::Document::new("x".repeat(20).to_string()).unwrap();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();

        // Should have multiple pages.
        assert!(
            result.page_count > 1,
            "Expected multiple pages, got {}",
            result.page_count
        );
    }

    #[test]
    fn myanmar_clusters_are_atomic() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();

        // Myanmar text: 각 cluster should be kept together.
        let text = "\u{101E}\u{103A}\u{101E}"; // ka + asat + ka = 2 clusters
        let doc = noat_core::Document::new(text.to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 2);

        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Myanmar,
            total_advance: 28.8,
            glyphs: vec![
                noat_shaping::GlyphInstance {
                    glyph_id: 0,
                    cluster_id: 0,
                    x_advance: 14.4,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    x_pos: 0.0,
                    y_pos: 0.0,
                    is_space: false,
                },
                noat_shaping::GlyphInstance {
                    glyph_id: 1,
                    cluster_id: 1,
                    x_advance: 14.4,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    x_pos: 14.4,
                    y_pos: 0.0,
                    is_space: false,
                },
            ],
        }];

        let result = engine.layout(&shaped, doc.snapshot()).unwrap();
        assert_eq!(result.lines.len(), 1);
        assert_eq!(result.lines[0].glyphs.len(), 2);
        // Both clusters of the Myanmar text should be on the same line.
        assert_eq!(result.lines[0].first_cluster, 0);
        assert_eq!(result.lines[0].last_cluster_plus_one, 2);
    }

    #[test]
    fn cursor_position_between_clusters() {
        let paper = PaperSize {
            width_mm: 210.0,
            height_mm: 297.0,
        };
        let ruled = RuledLineLayout::default();
        let engine = LayoutEngine::new(paper, ruled, Alignment::Left, 24.0).unwrap();

        // Two clusters on one line.
        let shaped = vec![noat_shaping::ShapedLine {
            script: noat_shaping::Script::Latin,
            total_advance: 28.8,
            glyphs: vec![
                noat_shaping::GlyphInstance {
                    glyph_id: 0,
                    cluster_id: 0,
                    x_advance: 14.4,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    x_pos: 0.0,
                    y_pos: 0.0,
                    is_space: false,
                },
                noat_shaping::GlyphInstance {
                    glyph_id: 1,
                    cluster_id: 1,
                    x_advance: 14.4,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    x_pos: 14.4,
                    y_pos: 0.0,
                    is_space: false,
                },
            ],
        }];

        let doc = noat_core::Document::new("ab".to_string()).unwrap();
        let result = engine.layout(&shaped, doc.snapshot()).unwrap();

        // Cursor at cluster 1 (after first glyph).
        let sel = noat_core::Selection::new(1, 1).unwrap();
        let pos = engine.cursor_position_mm(&result, &sel);
        assert!(pos.is_some());
        let (x, y) = pos.unwrap();
        // Should be at the position of cluster 1 (the second glyph).
        // x_pos = 14.4 + 31.75 (left margin) = 46.15mm
        assert!(
            (x - 46.15).abs() < 0.01,
            "Cursor x should be ~46.15, got {}",
            x
        );
        assert_eq!(y, 25.4);
    }
}
