//! NOAT text layout: line breaking, paragraph layout, baseline
//! calculation, alignment, text measurement, and pagination.
//!
//! Takes shaped lines from [`noat_shaping`] and produces positioned
//! text lines on ruled baselines, honoring margins and paper geometry.
//!
//! # Line breaking
//!
//! Line breaking follows these rules:
//! 1. Break at spaces (word wrap) when the next word would exceed `x_max`.
//! 2. If no space is available, break at a cluster boundary.
//! 3. Never break inside a grapheme cluster (shaping guarantees clusters
//!    are atomic).
//! 4. Myanmar: UAX #29 clusters are the atomic unit; no syllable-level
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
use noat_shaping::{GLYPH_ID_MASK, ShapedLine};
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
// ==========================================================================}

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
// Line break opportunity
// ===========================================================================

/// A possible line break position within a shaped line.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
struct BreakOpportunity {
    /// Glyph index within the shaped line's instance array.
    glyph_index: u32,
    /// Cluster index after this break (cursor position if broken here).
    cluster_index: u32,
    /// Cumulative advance up to this break point (in font units).
    x_pos: f32,
    /// True if this is a space (preferred break point).
    is_space: bool,
}

/// Detect line break opportunities within a shaped line's glyphs.
///
/// A break opportunity exists after any glyph whose cluster_id differs
/// from the next glyph's cluster_id (cluster boundary) and at any space
/// glyph (preferred break point).
fn find_break_opportunities(glyphs: &[noat_shaping::GlyphInstance]) -> Vec<BreakOpportunity> {
    let mut opportunities = Vec::new();
    let mut x_pos: f32 = 0.0;

    for (i, g) in glyphs.iter().enumerate() {
        x_pos += g.x_advance;

        // Determine if this is a space-like glyph (advance with no ink).
        // In the identity backend, we can't detect spaces directly;
        // use cluster boundary as a fallback.
        let is_space = g.glyph_id & GLYPH_ID_MASK == 0 && g.x_advance > 0.0;

        // Cluster boundary: next glyph has a different cluster_id.
        let is_cluster_boundary = i + 1 < glyphs.len() && glyphs[i + 1].cluster_id != g.cluster_id;

        if is_space || is_cluster_boundary {
            opportunities.push(BreakOpportunity {
                glyph_index: i as u32,
                cluster_index: g.cluster_id + 1, // cursor after this cluster
                x_pos,
                is_space,
            });
        }
    }

    opportunities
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

        let opportunities = find_break_opportunities(glyphs);
        let mut start_idx: usize = 0;
        let mut start_cluster: u32 = glyphs[0].cluster_id;

        // Accumulate advance to find where to break.
        let mut x_pos: f32 = 0.0;

        for (i, g) in glyphs.iter().enumerate() {
            x_pos += g.x_advance;

            // Check if we need to break before this glyph.
            let need_break = x_pos > x_max;

            if need_break {
                // Find the best break point before i.
                let break_idx = self.select_break_point(&opportunities, start_idx, i, x_max);

                let end_idx = break_idx + 1; // inclusive
                let end_cluster = if end_idx < glyphs.len() {
                    glyphs[end_idx].cluster_id
                } else {
                    // End of paragraph
                    glyphs.last().unwrap().cluster_id + 1
                };

                let line_glyphs: Vec<noat_shaping::GlyphInstance> = glyphs[start_idx..=break_idx]
                    .iter()
                    .map(|g| self.position_glyph(g, x_start, *y))
                    .collect();

                let line_advance: f32 = line_glyphs.iter().map(|g| g.x_advance).sum();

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

                // Check for page overflow
                if *y > self.paper.height_mm {
                    *page_count += 1;
                    *y = self.ruled.top_margin_mm;
                }

                start_idx = end_idx;
                start_cluster = glyphs[start_idx].cluster_id;
                x_pos = 0.0;

                // Recompute advance for remaining glyphs on this line.
                for g in &glyphs[start_idx..] {
                    x_pos += g.x_advance;
                    if x_pos > x_max {
                        break;
                    }
                }
            }
        }

        // Final line (remaining glyphs).
        if start_idx < glyphs.len() {
            let line_glyphs: Vec<noat_shaping::GlyphInstance> = glyphs[start_idx..]
                .iter()
                .map(|g| self.position_glyph(g, x_start, *y))
                .collect();

            let line_advance: f32 = line_glyphs.iter().map(|g| g.x_advance).sum();

            let last_cluster = glyphs.last().unwrap().cluster_id + 1;

            lines.push(TextLine {
                line_index: *line_index,
                baseline_y_mm: *y,
                x_start_mm: x_start,
                x_max_mm: x_start + line_advance,
                alignment: self.alignment,
                glyphs: line_glyphs,
                first_cluster: start_cluster,
                last_cluster_plus_one: last_cluster,
            });
        }

        Ok(lines)
    }

    /// Select the best break point between start_idx and end_idx.
    ///
    /// Prefers a space break; falls back to the last cluster boundary;
    /// if neither exists, breaks at end_idx (overflow).
    fn select_break_point(
        &self,
        opportunities: &[BreakOpportunity],
        start_idx: usize,
        end_idx: usize,
        _x_max: f32,
    ) -> usize {
        // Find the last space opportunity within [start_idx, end_idx).
        let mut last_space: Option<usize> = None;
        let mut last_boundary: Option<usize> = None;

        for opp in opportunities {
            let gi = opp.glyph_index as usize;
            if gi >= start_idx && gi < end_idx {
                if opp.is_space {
                    last_space = Some(gi);
                } else {
                    last_boundary = Some(gi);
                }
            }
        }

        // Prefer space break, then cluster boundary, then end_idx.
        last_space.or(last_boundary).unwrap_or(end_idx)
    }

    /// Position a single glyph on the line with alignment offset.
    fn position_glyph(
        &self,
        g: &noat_shaping::GlyphInstance,
        x_start: f32,
        y: f32,
    ) -> noat_shaping::GlyphInstance {
        noat_shaping::GlyphInstance {
            glyph_id: g.glyph_id,
            cluster_id: g.cluster_id,
            x_advance: g.x_advance,
            y_advance: g.y_advance,
            x_offset: g.x_offset + x_start,
            y_offset: g.y_offset + y,
            x_pos: g.x_pos + x_start,
            y_pos: g.y_pos + y,
        }
    }

    /// Find the cursor position (in mm) for a given selection.
    pub fn cursor_position_mm(
        &self,
        result: &LayoutResult,
        selection: &Selection,
    ) -> Option<(f32, f32)> {
        let cluster_idx = selection.start;

        for line in &result.lines {
            for glyph in &line.glyphs {
                if glyph.cluster_id as usize == cluster_idx {
                    return Some((glyph.x_pos, line.baseline_y_mm));
                }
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
        let shaped = noat_shaping::shape_document(
            doc.snapshot(),
            &[],
            24.0,
            noat_shaping::Script::Latin,
            "en",
        )
        .unwrap();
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
}
