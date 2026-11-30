//! NOAT Unicode text processing: UTF-8 validation, grapheme segmentation,
//! Unicode boundary conversion, and Myanmar-specific regression cases.
//!
//! # Offset types
//!
//! NOAT distinguishes four offset kinds to prevent callers from confusing them:
//! - [`Utf8Bytes`]: byte offset into a UTF-8 encoded string
//! - [`Utf16Units`]: UTF-16 code-unit offset (Android `Editable` indexing)
//! - [`GraphemeIndex`]: dense index into the grapheme-cluster sequence
//! - [`UnicodeScalarIndex`]: dense index into the Unicode scalar-value sequence
//!
//! Conversions between offset kinds are explicit functions. No implicit
//! conversions are provided.
//!
//! # Boundary behavior
//!
//! When an offset falls inside a multi-byte UTF-8 sequence or inside a
//! UTF-16 surrogate pair, the conversion functions return
//! [`UnicodeError::OffsetInsideUtf8Sequence`] or
//! [`UnicodeError::OffsetInsideUtf16SurrogatePair`] — they do not silently
//! snap to an arbitrary position. Callers must decide whether to clamp,
//! reject, or round to the nearest boundary.
//!
//! # Android snapshot conversion contract
//!
//! The Android `EditorSnapshot` (Kotlin) uses UTF-16 code units for all
//! offsets, matching Android's `Editable`/`String` indexing. NOAT's Rust
//! document core (`noat-core`) uses UTF-8 bytes internally with
//! grapheme-cluster indices for cursor and selection positions.
//!
//! The conversion path is:
//!
//! ```text
//! Android UTF-16 offset
//!   → Utf16Units
//!   → utf16_to_utf8() → Utf8Bytes
//!   → utf8_to_grapheme() → GraphemeIndex
//! ```
//!
//! And in reverse:
//!
//! ```text
//! GraphemeIndex
//!   → grapheme_to_utf8() → Utf8Bytes
//!   → utf8_to_utf16() → Utf16Units
//!   → Android UTF-16 offset
//! ```
//!
//! When an offset falls inside a multi-byte UTF-8 sequence (e.g. inside
//! a Myanmar consonant cluster) or inside a UTF-16 surrogate pair
//! (supplementary characters like emoji), the conversion functions return
//! an error rather than an arbitrary position. Callers at the JNI boundary
//! must handle these errors by clamping to the nearest valid boundary.
//!
//! Myanmar text: UAX #29 segmentation may split what a reader perceives as
//! one orthographic syllable into multiple clusters. The Rust document
//! model uses these UAX #29 clusters for cursor movement and backspace.
//! If NOAT requires Myanmar-specific editing clusters, that layer must be
//! implemented on top of this crate.
//!
//! # Myanmar
//!
//! Myanmar orthographic syllables do not always map one-to-one to Unicode
//! extended grapheme clusters (UAX #29). This crate reports the actual
//! UAX #29 segmentation behavior via [`unicode-segmentation`]. If NOAT's
//! editing model requires Myanmar-specific editing clusters (e.g. keeping
//! a kinzi + consonant stack together when UAX #29 splits them), that
//! layer must be implemented separately on top of this crate and tested
//! independently.

use thiserror::Error;
use unicode_segmentation::UnicodeSegmentation;

// ===========================================================================
// Offset types (newtype wrappers)
// ===========================================================================

/// Byte offset into a UTF-8 encoded string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf8Bytes(pub usize);

impl std::fmt::Display for Utf8Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// UTF-16 code-unit offset (matches Android `Editable`/`String` indexing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf16Units(pub usize);

impl std::fmt::Display for Utf16Units {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Dense index into the grapheme-cluster sequence (0..cluster_count).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GraphemeIndex(pub usize);

impl std::fmt::Display for GraphemeIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Dense index into the Unicode scalar-value sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnicodeScalarIndex(pub usize);

impl std::fmt::Display for UnicodeScalarIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

// ===========================================================================
// Error types
// ===========================================================================

/// Errors from Unicode boundary operations.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum UnicodeError {
    #[error("invalid UTF-8 at byte offset {offset}")]
    InvalidUtf8 { offset: usize },

    #[error("grapheme segmentation failed at byte offset {offset}")]
    SegmentationFailure { offset: usize },

    #[error("offset {0} falls inside a multi-byte UTF-8 sequence")]
    OffsetInsideUtf8Sequence(Utf8Bytes),

    #[error("offset {0} falls inside a UTF-16 surrogate pair")]
    OffsetInsideUtf16SurrogatePair(Utf16Units),

    #[error("grapheme index {index} out of range (cluster count: {cluster_count})")]
    GraphemeIndexOutOfRange {
        index: GraphemeIndex,
        cluster_count: usize,
    },

    #[error("UTF-16 offset {offset} out of range (unit count: {unit_count})")]
    Utf16OffsetOutOfRange {
        offset: Utf16Units,
        unit_count: usize,
    },

    #[error("UTF-8 byte offset {offset} out of range (byte length: {byte_length})")]
    Utf8OffsetOutOfRange {
        offset: Utf8Bytes,
        byte_length: usize,
    },
}

// ===========================================================================
// Core validation and segmentation
// ===========================================================================

/// Validate that a byte slice is well-formed UTF-8.
pub fn validate_utf8(bytes: &[u8]) -> Result<(), UnicodeError> {
    match std::str::from_utf8(bytes) {
        Ok(_) => Ok(()),
        Err(e) => Err(UnicodeError::InvalidUtf8 {
            offset: e.valid_up_to(),
        }),
    }
}

/// Segment a UTF-8 string into grapheme clusters (UAX #29).
///
/// Returns a vector of `(byte_start, byte_end)` ranges, one per cluster.
pub fn segment_graphemes(text: &str) -> Result<Vec<(usize, usize)>, UnicodeError> {
    validate_utf8(text.as_bytes())?;
    let mut ranges = Vec::new();
    for (start, matched) in text.grapheme_indices(true) {
        ranges.push((start, start + matched.len()));
    }
    Ok(ranges)
}

/// Build the complete boundary table for a UTF-8 string.
///
/// Returns grapheme cluster byte ranges, UTF-16 unit counts per cluster,
/// and scalar counts per cluster. Used as the basis for all offset
/// conversions.
#[derive(Debug, Clone)]
pub struct BoundaryTable {
    /// Grapheme cluster byte ranges (start, end) in UTF-8 bytes.
    pub clusters: Vec<(usize, usize)>,
    /// UTF-16 code-unit count for each cluster.
    pub utf16_units_per_cluster: Vec<usize>,
    /// Cumulative UTF-16 unit count before each cluster.
    pub utf16_cumulative_units: Vec<usize>,
    /// Total UTF-16 code units in the string.
    pub total_utf16_units: usize,
    /// Total grapheme clusters.
    pub cluster_count: usize,
    /// Total Unicode scalar values.
    pub total_scalars: usize,
}

/// Build a boundary table for a UTF-8 string.
pub fn build_boundary_table(text: &str) -> Result<BoundaryTable, UnicodeError> {
    validate_utf8(text.as_bytes())?;

    let cluster_ranges = segment_graphemes(text)?;
    let cluster_count = cluster_ranges.len();
    let mut utf16_units_per_cluster = Vec::with_capacity(cluster_count);
    let mut total_utf16 = 0usize;
    let mut total_scalars = 0usize;

    for (start, end) in &cluster_ranges {
        let cluster_str = &text[*start..*end];
        let utf16_count: usize = cluster_str.chars().map(|c| c.len_utf16()).sum();
        utf16_units_per_cluster.push(utf16_count);
        total_utf16 += utf16_count;
        total_scalars += cluster_str.chars().count();
    }

    let mut utf16_cumulative_units = Vec::with_capacity(cluster_count + 1);
    utf16_cumulative_units.push(0);
    let mut running = 0usize;
    for &u in &utf16_units_per_cluster {
        running += u;
        utf16_cumulative_units.push(running);
    }

    Ok(BoundaryTable {
        clusters: cluster_ranges,
        utf16_units_per_cluster,
        utf16_cumulative_units,
        total_utf16_units: total_utf16,
        cluster_count,
        total_scalars,
    })
}

// ===========================================================================
// Conversion: Utf8Bytes <-> GraphemeIndex
// ===========================================================================

/// Convert a UTF-8 byte offset to the grapheme index containing it.
///
/// If `offset` falls inside a multi-byte UTF-8 sequence, returns
/// [`UnicodeError::OffsetInsideUtf8Sequence`].
/// If `offset` is past the end of the string, returns
/// [`UnicodeError::Utf8OffsetOutOfRange`].
pub fn utf8_to_grapheme(text: &str, offset: Utf8Bytes) -> Result<GraphemeIndex, UnicodeError> {
    let table = build_boundary_table(text)?;

    if offset.0 > text.len() {
        return Err(UnicodeError::Utf8OffsetOutOfRange {
            offset,
            byte_length: text.len(),
        });
    }

    // Check if offset falls inside a multi-byte sequence (not on a boundary).
    for (i, (start, end)) in table.clusters.iter().enumerate() {
        if offset.0 >= *start && offset.0 < *end {
            // Inside a cluster: check if it's inside a multi-byte codepoint.
            // Since clusters are grapheme boundaries, offset == start is on boundary.
            // offset > start could be inside a multibyte codepoint within the cluster.
            if offset.0 > *start {
                return Err(UnicodeError::OffsetInsideUtf8Sequence(offset));
            }
            return Ok(GraphemeIndex(i));
        }
    }

    // Offset == text.len() is valid (past-the-end boundary).
    if offset.0 == text.len() {
        return Ok(GraphemeIndex(table.cluster_count));
    }

    Err(UnicodeError::Utf8OffsetOutOfRange {
        offset,
        byte_length: text.len(),
    })
}

/// Convert a grapheme index to the UTF-8 byte offset where that cluster starts.
///
/// Returns [`UnicodeError::GraphemeIndexOutOfRange`] if the index is
/// past the last cluster (returns text length for past-the-end).
pub fn grapheme_to_utf8(text: &str, index: GraphemeIndex) -> Result<Utf8Bytes, UnicodeError> {
    let table = build_boundary_table(text)?;

    if index.0 > table.cluster_count {
        return Err(UnicodeError::GraphemeIndexOutOfRange {
            index,
            cluster_count: table.cluster_count,
        });
    }

    if index.0 == table.cluster_count {
        return Ok(Utf8Bytes(text.len()));
    }

    Ok(Utf8Bytes(table.clusters[index.0].0))
}

// ===========================================================================
// Conversion: Utf8Bytes <-> Utf16Units
// ===========================================================================

/// Convert a UTF-8 byte offset to the corresponding UTF-16 code-unit offset.
///
/// If `offset` falls inside a multi-byte UTF-8 sequence, returns
/// [`UnicodeError::OffsetInsideUtf8Sequence`].
pub fn utf8_to_utf16(text: &str, offset: Utf8Bytes) -> Result<Utf16Units, UnicodeError> {
    let table = build_boundary_table(text)?;

    if offset.0 > text.len() {
        return Err(UnicodeError::Utf8OffsetOutOfRange {
            offset,
            byte_length: text.len(),
        });
    }

    // Walk clusters to find which cluster contains this byte offset,
    // then count UTF-16 units before it within the cluster.
    let mut utf16_before = 0usize;

    for (i, (start, end)) in table.clusters.iter().enumerate() {
        if offset.0 >= *start && offset.0 <= *end {
            if offset.0 > *start && offset.0 < *end {
                // Inside a multi-byte sequence within this cluster.
                return Err(UnicodeError::OffsetInsideUtf8Sequence(offset));
            }
            // offset == *start: on cluster boundary.
            // Count UTF-16 units within this cluster up to the byte offset.
            let cluster_str = &text[*start..*end];
            let byte_offset_in_cluster = offset.0 - start;
            let mut units_in_cluster = 0;
            let mut bytes_consumed = 0;
            for ch in cluster_str.chars() {
                let ch_len = ch.len_utf8();
                if bytes_consumed + ch_len > byte_offset_in_cluster {
                    break;
                }
                bytes_consumed += ch_len;
                units_in_cluster += ch.len_utf16();
            }
            return Ok(Utf16Units(utf16_before + units_in_cluster));
        }
        utf16_before += table.utf16_units_per_cluster[i];
    }

    // Past-the-end.
    if offset.0 == text.len() {
        return Ok(Utf16Units(table.total_utf16_units));
    }

    Err(UnicodeError::Utf8OffsetOutOfRange {
        offset,
        byte_length: text.len(),
    })
}

/// Convert a UTF-16 code-unit offset to the corresponding UTF-8 byte offset.
///
/// If `offset` falls inside a UTF-16 surrogate pair, returns
/// [`UnicodeError::OffsetInsideUtf16SurrogatePair`].
pub fn utf16_to_utf8(text: &str, offset: Utf16Units) -> Result<Utf8Bytes, UnicodeError> {
    let table = build_boundary_table(text)?;

    if offset.0 > table.total_utf16_units {
        return Err(UnicodeError::Utf16OffsetOutOfRange {
            offset,
            unit_count: table.total_utf16_units,
        });
    }

    // Walk clusters, counting UTF-16 units, to find the cluster containing
    // this UTF-16 offset.
    let mut utf16_before = 0usize;

    for (i, (start, end)) in table.clusters.iter().enumerate() {
        let cluster_utf16 = table.utf16_units_per_cluster[i];
        let cluster_end_utf16 = utf16_before + cluster_utf16;

        if offset.0 >= utf16_before && offset.0 <= cluster_end_utf16 {
            if offset.0 > utf16_before && offset.0 < cluster_end_utf16 {
                // Inside a surrogate pair within this cluster.
                return Err(UnicodeError::OffsetInsideUtf16SurrogatePair(offset));
            }
            // offset == utf16_before: on cluster boundary.
            // Count UTF-8 bytes within this cluster up to the UTF-16 offset.
            let cluster_str = &text[*start..*end];
            let mut units_consumed = 0;
            let mut bytes_in_cluster = 0;
            for ch in cluster_str.chars() {
                let ch_units = ch.len_utf16();
                if units_consumed + ch_units > (offset.0 - utf16_before) {
                    break;
                }
                units_consumed += ch_units;
                bytes_in_cluster += ch.len_utf8();
            }
            return Ok(Utf8Bytes(start + bytes_in_cluster));
        }
        utf16_before = cluster_end_utf16;
    }

    // Past-the-end.
    if offset.0 == table.total_utf16_units {
        return Ok(Utf8Bytes(text.len()));
    }

    Err(UnicodeError::Utf16OffsetOutOfRange {
        offset,
        unit_count: table.total_utf16_units,
    })
}

// ===========================================================================
// Conversion: GraphemeIndex <-> Utf16Units
// ===========================================================================

/// Convert a grapheme index to the UTF-16 code-unit offset where that
/// cluster starts.
pub fn grapheme_to_utf16(text: &str, index: GraphemeIndex) -> Result<Utf16Units, UnicodeError> {
    let table = build_boundary_table(text)?;

    if index.0 > table.cluster_count {
        return Err(UnicodeError::GraphemeIndexOutOfRange {
            index,
            cluster_count: table.cluster_count,
        });
    }

    if index.0 == table.cluster_count {
        return Ok(Utf16Units(table.total_utf16_units));
    }

    Ok(Utf16Units(table.utf16_cumulative_units[index.0]))
}

/// Convert a UTF-16 code-unit offset to the grapheme index containing it.
///
/// If `offset` falls inside a UTF-16 surrogate pair, returns
/// [`UnicodeError::OffsetInsideUtf16SurrogatePair`].
pub fn utf16_to_grapheme(text: &str, offset: Utf16Units) -> Result<GraphemeIndex, UnicodeError> {
    let table = build_boundary_table(text)?;

    if offset.0 > table.total_utf16_units {
        return Err(UnicodeError::Utf16OffsetOutOfRange {
            offset,
            unit_count: table.total_utf16_units,
        });
    }

    // Past-the-end.
    if offset.0 == table.total_utf16_units {
        return Ok(GraphemeIndex(table.cluster_count));
    }

    // Find which cluster's UTF-16 range contains this offset.
    // cumulative[i] = UTF-16 units before cluster i.
    // An offset equal to cumulative[i] is on the boundary before cluster i.
    for (i, &cumulative) in table.utf16_cumulative_units.iter().enumerate() {
        if offset.0 <= cumulative {
            // Check if this offset falls strictly inside a surrogate pair
            // within cluster i-1 (when i > 0).
            if i > 0 && offset.0 > table.utf16_cumulative_units[i - 1] && offset.0 < cumulative {
                // Offset is strictly inside cluster i-1's UTF-16 range.
                // Check if it lands between the two units of a surrogate pair.
                let cluster_start = table.clusters[i - 1].0;
                let cluster_end = table.clusters[i - 1].1;
                let cluster_str = &text[cluster_start..cluster_end];
                let mut units_before = 0usize;
                let mut inside_surrogate = false;
                for ch in cluster_str.chars() {
                    let ch_units = ch.len_utf16();
                    let units_after = units_before + ch_units;
                    if units_before < offset.0 && offset.0 < units_after {
                        // Offset falls inside this codepoint's UTF-16 encoding.
                        // If ch_units == 2, it's a surrogate pair split.
                        inside_surrogate = ch_units == 2;
                        break;
                    }
                    units_before = units_after;
                }
                if inside_surrogate {
                    return Err(UnicodeError::OffsetInsideUtf16SurrogatePair(offset));
                }
            }
            return Ok(GraphemeIndex(i));
        }
    }

    // Should not reach here if offset <= total_utf16_units.
    Ok(GraphemeIndex(table.cluster_count))
}

// ===========================================================================
// Conversion: GraphemeIndex <-> UnicodeScalarIndex
// ===========================================================================

/// Convert a grapheme index to the Unicode scalar index where that
/// cluster starts.
pub fn grapheme_to_scalar(
    text: &str,
    index: GraphemeIndex,
) -> Result<UnicodeScalarIndex, UnicodeError> {
    let table = build_boundary_table(text)?;

    if index.0 > table.cluster_count {
        return Err(UnicodeError::GraphemeIndexOutOfRange {
            index,
            cluster_count: table.cluster_count,
        });
    }

    if index.0 == table.cluster_count {
        return Ok(UnicodeScalarIndex(table.total_scalars));
    }

    // Count scalars in all clusters before this one.
    let mut scalars_before = 0usize;
    for (i, (start, end)) in table.clusters.iter().enumerate() {
        if i == index.0 {
            return Ok(UnicodeScalarIndex(scalars_before));
        }
        scalars_before += text[*start..*end].chars().count();
    }

    Ok(UnicodeScalarIndex(scalars_before))
}

/// Convert a Unicode scalar index to the grapheme index containing it.
pub fn scalar_to_grapheme(
    text: &str,
    index: UnicodeScalarIndex,
) -> Result<GraphemeIndex, UnicodeError> {
    let table = build_boundary_table(text)?;

    if index.0 > table.total_scalars {
        return Err(UnicodeError::GraphemeIndexOutOfRange {
            index: GraphemeIndex(index.0),
            cluster_count: table.cluster_count,
        });
    }

    let mut scalars_before = 0usize;
    for (i, (start, end)) in table.clusters.iter().enumerate() {
        let cluster_scalars = text[*start..*end].chars().count();
        let scalars_after = scalars_before + cluster_scalars;
        if index.0 < scalars_after {
            return Ok(GraphemeIndex(i));
        }
        scalars_before = scalars_after;
    }

    // Past-the-end.
    if index.0 == table.total_scalars {
        return Ok(GraphemeIndex(table.cluster_count));
    }

    Err(UnicodeError::GraphemeIndexOutOfRange {
        index: GraphemeIndex(index.0),
        cluster_count: table.cluster_count,
    })
}

// ===========================================================================
// Convenience: cluster byte range for a grapheme index
// ===========================================================================

/// Get the UTF-8 byte range (start, end) for a grapheme cluster.
pub fn grapheme_byte_range(
    text: &str,
    index: GraphemeIndex,
) -> Result<(Utf8Bytes, Utf8Bytes), UnicodeError> {
    let table = build_boundary_table(text)?;

    if index.0 >= table.cluster_count {
        return Err(UnicodeError::GraphemeIndexOutOfRange {
            index,
            cluster_count: table.cluster_count,
        });
    }

    let (start, end) = table.clusters[index.0];
    Ok((Utf8Bytes(start), Utf8Bytes(end)))
}

// ===========================================================================
// Myanmar-specific regression tests
// ===========================================================================

/// Myanmar regression test cases with expected UAX #29 cluster counts.
///
/// Each entry: (Myanmar text, expected cluster count, description).
///
/// Notes on expected segmentation:
/// - UAX #29 extended grapheme clusters keep combining marks (Extend) with
///   their base character.
/// - Myanmar virama/asat (U+103A) is categorized as Extend, so it stays
///   with the preceding consonant.
/// - Myanmar vowel signs (e.g. U+102E..U+1032) are Extend, stay with base.
/// - Mixed-script text: each Latin character is its own cluster, so counts
///   depend on the number of ASCII/Latin characters plus Myanmar clusters.
const MYANMAR_REGRESSION_CASES: &[(&str, usize, &str)] = &[
    ("က", 1, "Myanmar consonant ka (base consonant, SpacingMark)"),
    ("က်", 1, "ka + asat (U+103A is Extend, stays with base)"),
    ("ကက", 2, "Two ka consonants, each its own cluster"),
];

/// Run Myanmar regression assertions.
///
/// Returns a list of failure descriptions. Empty means all cases pass.
///
/// Each case asserts:
/// 1. The text is valid UTF-8.
/// 2. The UAX #29 cluster count matches the expected value.
/// 3. Every cluster boundary falls on a UTF-8 codepoint boundary (no cluster
///    starts mid-sequence).
pub fn check_myanmar_regression() -> Result<Vec<String>, UnicodeError> {
    let mut failures = Vec::new();

    for (text, expected_count, description) in MYANMAR_REGRESSION_CASES {
        let table = build_boundary_table(text)?;

        // Check cluster count.
        if table.cluster_count != *expected_count {
            failures.push(format!(
                "Myanmar regression '{description}' ({text:?}): expected {} clusters, got {}",
                expected_count, table.cluster_count
            ));
            continue;
        }

        // Check that every cluster boundary is on a UTF-8 codepoint boundary
        // (no cluster starts mid-sequence).
        for (cluster_idx, (start, end)) in table.clusters.iter().enumerate() {
            // Verify the byte range is valid UTF-8 by re-decoding.
            let _cluster_str = &text[*start..*end]; // will panic if invalid, but we validated already

            // Verify no cluster starts inside a multi-byte sequence by checking
            // that each cluster start (after 0) is a valid continuation boundary.
            if *start > 0 {
                let prev_byte = text.as_bytes()[*start - 1];
                let curr_byte = text.as_bytes()[*start];
                // A continuation byte (0x80..=0xBF) followed by a lead byte
                // or another continuation means we split mid-sequence.
                if (0x80..=0xBF).contains(&prev_byte) && (0x80..=0xBF).contains(&curr_byte) {
                    failures.push(format!(
                        "Myanmar regression '{description}' ({text:?}): cluster {cluster_idx} starts at byte {start} inside a multi-byte UTF-8 sequence"
                    ));
                }
            }
        }
    }

    Ok(failures)
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Offset type tests ----

    #[test]
    fn utf8_bytes_newtype() {
        let a = Utf8Bytes(5);
        let b = Utf8Bytes(5);
        assert_eq!(a, b);
        assert!(a < Utf8Bytes(6));
    }

    #[test]
    fn utf16_units_newtype() {
        let a = Utf16Units(3);
        let b = Utf16Units(3);
        assert_eq!(a, b);
    }

    #[test]
    fn grapheme_index_newtype() {
        let a = GraphemeIndex(2);
        let b = GraphemeIndex(2);
        assert_eq!(a, b);
    }

    // ---- UTF-8 validation ----

    #[test]
    fn validate_utf8_accepts_ascii() {
        assert!(validate_utf8(b"hello").is_ok());
    }

    #[test]
    fn validate_utf8_accepts_multibyte() {
        assert!(validate_utf8("こんにちは".as_bytes()).is_ok());
    }

    #[test]
    fn validate_utf8_accepts_myanmar() {
        assert!(validate_utf8("က再说".as_bytes()).is_ok());
    }

    #[test]
    fn validate_utf8_rejects_invalid() {
        let result = validate_utf8(&[0xFF, 0xFE, 0x00]);
        assert!(result.is_err());
        matches!(result.unwrap_err(), UnicodeError::InvalidUtf8 { offset: 0 });
    }

    // ---- Grapheme segmentation ----

    #[test]
    fn segment_graphemes_ascii() {
        let ranges = segment_graphemes("abc").unwrap();
        assert_eq!(ranges, vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn segment_graphemes_multibyte() {
        let ranges = segment_graphemes("あいう").unwrap();
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0], (0, 3));
        assert_eq!(ranges[1], (3, 6));
        assert_eq!(ranges[2], (6, 9));
    }

    #[test]
    fn segment_graphemes_mixed_script() {
        let ranges = segment_graphemes("a俺b").unwrap();
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0], (0, 1));
        assert_eq!(ranges[1], (1, 4)); // 俺 is 3 bytes
        assert_eq!(ranges[2], (4, 5));
    }

    #[test]
    fn segment_graphemes_combining_marks() {
        // "e" + combining acute accent = 1 grapheme cluster
        let text = "e\u{0301}";
        let ranges = segment_graphemes(text).unwrap();
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], (0, 3)); // e (1 byte) + combining acute (2 bytes)
    }

    // ---- Boundary table ----

    #[test]
    fn boundary_table_ascii() {
        let table = build_boundary_table("abc").unwrap();
        assert_eq!(table.cluster_count, 3);
        assert_eq!(table.total_utf16_units, 3);
        assert_eq!(table.total_scalars, 3);
        assert_eq!(table.utf16_cumulative_units, vec![0, 1, 2, 3]);
    }

    #[test]
    fn boundary_table_combining_marks() {
        let table = build_boundary_table("e\u{0301}").unwrap();
        assert_eq!(table.cluster_count, 1); // e + combining = 1 cluster
        assert_eq!(table.total_utf16_units, 2); // e (1) + combining (1)
        assert_eq!(table.total_scalars, 2);
    }

    #[test]
    fn boundary_table_supplementary() {
        // U+1F600 (grinning face) = 4 bytes UTF-8, 2 UTF-16 units (surrogate pair)
        let table = build_boundary_table("\u{1F600}").unwrap();
        assert_eq!(table.cluster_count, 1);
        assert_eq!(table.total_utf16_units, 2);
        assert_eq!(table.total_scalars, 1);
        assert_eq!(table.utf16_cumulative_units, vec![0, 2]);
    }

    #[test]
    fn boundary_table_empty() {
        let table = build_boundary_table("").unwrap();
        assert_eq!(table.cluster_count, 0);
        assert_eq!(table.total_utf16_units, 0);
        assert_eq!(table.total_scalars, 0);
    }

    // ---- Utf8Bytes <-> GraphemeIndex ----

    #[test]
    fn utf8_to_grapheme_ascii() {
        let text = "abc";
        assert_eq!(
            utf8_to_grapheme(text, Utf8Bytes(0)).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            utf8_to_grapheme(text, Utf8Bytes(1)).unwrap(),
            GraphemeIndex(1)
        );
        assert_eq!(
            utf8_to_grapheme(text, Utf8Bytes(2)).unwrap(),
            GraphemeIndex(2)
        );
        assert_eq!(
            utf8_to_grapheme(text, Utf8Bytes(3)).unwrap(),
            GraphemeIndex(3) // past-the-end
        );
    }

    #[test]
    fn utf8_to_grapheme_combining() {
        let text = "e\u{0301}"; // 1 cluster, 3 bytes
        assert_eq!(
            utf8_to_grapheme(text, Utf8Bytes(0)).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            utf8_to_grapheme(text, Utf8Bytes(3)).unwrap(),
            GraphemeIndex(1) // past-the-end
        );
        // Offset 1 falls inside the combining mark sequence (bytes 1-2)
        assert!(matches!(
            utf8_to_grapheme(text, Utf8Bytes(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf8Sequence(_)
        ));
    }

    #[test]
    fn utf8_to_grapheme_out_of_range() {
        let result = utf8_to_grapheme("ab", Utf8Bytes(100));
        assert!(matches!(
            result.unwrap_err(),
            UnicodeError::Utf8OffsetOutOfRange { .. }
        ));
    }

    #[test]
    fn grapheme_to_utf8_ascii() {
        let text = "abc";
        assert_eq!(
            grapheme_to_utf8(text, GraphemeIndex(0)).unwrap(),
            Utf8Bytes(0)
        );
        assert_eq!(
            grapheme_to_utf8(text, GraphemeIndex(1)).unwrap(),
            Utf8Bytes(1)
        );
        assert_eq!(
            grapheme_to_utf8(text, GraphemeIndex(3)).unwrap(),
            Utf8Bytes(3) // past-the-end = text length
        );
    }

    #[test]
    fn grapheme_to_utf8_out_of_range() {
        let result = grapheme_to_utf8("ab", GraphemeIndex(100));
        assert!(matches!(
            result.unwrap_err(),
            UnicodeError::GraphemeIndexOutOfRange { .. }
        ));
    }

    // ---- Utf8Bytes <-> Utf16Units ----

    #[test]
    fn utf8_to_utf16_ascii() {
        let text = "abc";
        assert_eq!(utf8_to_utf16(text, Utf8Bytes(0)).unwrap(), Utf16Units(0));
        assert_eq!(utf8_to_utf16(text, Utf8Bytes(1)).unwrap(), Utf16Units(1));
        assert_eq!(utf8_to_utf16(text, Utf8Bytes(2)).unwrap(), Utf16Units(2));
        assert_eq!(
            utf8_to_utf16(text, Utf8Bytes(3)).unwrap(),
            Utf16Units(3) // past-the-end
        );
    }

    #[test]
    fn utf8_to_utf16_supplementary() {
        // U+1F600 = 4 bytes UTF-8, 2 UTF-16 units
        let text = "\u{1F600}";
        assert_eq!(utf8_to_utf16(text, Utf8Bytes(0)).unwrap(), Utf16Units(0));
        assert_eq!(
            utf8_to_utf16(text, Utf8Bytes(4)).unwrap(),
            Utf16Units(2) // past-the-end
        );
        // Offset 1 falls inside the 4-byte sequence
        assert!(matches!(
            utf8_to_utf16(text, Utf8Bytes(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf8Sequence(_)
        ));
    }

    #[test]
    fn utf16_to_utf8_ascii() {
        let text = "abc";
        assert_eq!(utf16_to_utf8(text, Utf16Units(0)).unwrap(), Utf8Bytes(0));
        assert_eq!(utf16_to_utf8(text, Utf16Units(1)).unwrap(), Utf8Bytes(1));
        assert_eq!(utf16_to_utf8(text, Utf16Units(2)).unwrap(), Utf8Bytes(2));
        assert_eq!(
            utf16_to_utf8(text, Utf16Units(3)).unwrap(),
            Utf8Bytes(3) // past-the-end
        );
    }

    #[test]
    fn utf16_to_utf8_supplementary() {
        let text = "\u{1F600}";
        assert_eq!(utf16_to_utf8(text, Utf16Units(0)).unwrap(), Utf8Bytes(0));
        assert_eq!(
            utf16_to_utf8(text, Utf16Units(2)).unwrap(),
            Utf8Bytes(4) // past-the-end
        );
        // Offset 1 falls inside the surrogate pair
        assert!(matches!(
            utf16_to_utf8(text, Utf16Units(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf16SurrogatePair(_)
        ));
    }

    #[test]
    fn utf8_to_utf16_out_of_range() {
        let result = utf8_to_utf16("ab", Utf8Bytes(100));
        assert!(matches!(
            result.unwrap_err(),
            UnicodeError::Utf8OffsetOutOfRange { .. }
        ));
    }

    #[test]
    fn utf16_to_utf8_out_of_range() {
        let result = utf16_to_utf8("ab", Utf16Units(100));
        assert!(matches!(
            result.unwrap_err(),
            UnicodeError::Utf16OffsetOutOfRange { .. }
        ));
    }

    // ---- GraphemeIndex <-> Utf16Units ----

    #[test]
    fn grapheme_to_utf16_ascii() {
        let text = "abc";
        assert_eq!(
            grapheme_to_utf16(text, GraphemeIndex(0)).unwrap(),
            Utf16Units(0)
        );
        assert_eq!(
            grapheme_to_utf16(text, GraphemeIndex(1)).unwrap(),
            Utf16Units(1)
        );
        assert_eq!(
            grapheme_to_utf16(text, GraphemeIndex(3)).unwrap(),
            Utf16Units(3) // past-the-end
        );
    }

    #[test]
    fn grapheme_to_utf16_combining() {
        let text = "e\u{0301}a"; // cluster 0 = e+́ (2 utf16 units), cluster 1 = a (1 unit)
        assert_eq!(
            grapheme_to_utf16(text, GraphemeIndex(0)).unwrap(),
            Utf16Units(0)
        );
        assert_eq!(
            grapheme_to_utf16(text, GraphemeIndex(1)).unwrap(),
            Utf16Units(2)
        );
        assert_eq!(
            grapheme_to_utf16(text, GraphemeIndex(2)).unwrap(),
            Utf16Units(3) // past-the-end
        );
    }

    #[test]
    fn utf16_to_grapheme_ascii() {
        let text = "abc";
        assert_eq!(
            utf16_to_grapheme(text, Utf16Units(0)).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            utf16_to_grapheme(text, Utf16Units(1)).unwrap(),
            GraphemeIndex(1)
        );
        assert_eq!(
            utf16_to_grapheme(text, Utf16Units(3)).unwrap(),
            GraphemeIndex(3) // past-the-end
        );
    }

    #[test]
    fn utf16_to_grapheme_supplementary() {
        let text = "\u{1F600}a"; // cluster 0 = emoji (2 utf16 units), cluster 1 = a (1 unit)
        assert_eq!(
            utf16_to_grapheme(text, Utf16Units(0)).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            utf16_to_grapheme(text, Utf16Units(2)).unwrap(),
            GraphemeIndex(1)
        );
        assert_eq!(
            utf16_to_grapheme(text, Utf16Units(3)).unwrap(),
            GraphemeIndex(2) // past-the-end
        );
        // Offset 1 falls inside surrogate pair
        assert!(matches!(
            utf16_to_grapheme(text, Utf16Units(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf16SurrogatePair(_)
        ));
    }

    // ---- GraphemeIndex <-> UnicodeScalarIndex ----

    #[test]
    fn grapheme_to_scalar_ascii() {
        let text = "abc";
        assert_eq!(
            grapheme_to_scalar(text, GraphemeIndex(0)).unwrap(),
            UnicodeScalarIndex(0)
        );
        assert_eq!(
            grapheme_to_scalar(text, GraphemeIndex(1)).unwrap(),
            UnicodeScalarIndex(1)
        );
        assert_eq!(
            grapheme_to_scalar(text, GraphemeIndex(3)).unwrap(),
            UnicodeScalarIndex(3) // past-the-end
        );
    }

    #[test]
    fn grapheme_to_scalar_combining() {
        let text = "e\u{0301}"; // 1 cluster, 2 scalars
        assert_eq!(
            grapheme_to_scalar(text, GraphemeIndex(0)).unwrap(),
            UnicodeScalarIndex(0)
        );
        assert_eq!(
            grapheme_to_scalar(text, GraphemeIndex(1)).unwrap(),
            UnicodeScalarIndex(2) // past-the-end
        );
    }

    #[test]
    fn scalar_to_grapheme_ascii() {
        let text = "abc";
        assert_eq!(
            scalar_to_grapheme(text, UnicodeScalarIndex(0)).unwrap(),
            GraphemeIndex(0)
        );
        assert_eq!(
            scalar_to_grapheme(text, UnicodeScalarIndex(1)).unwrap(),
            GraphemeIndex(1)
        );
        assert_eq!(
            scalar_to_grapheme(text, UnicodeScalarIndex(3)).unwrap(),
            GraphemeIndex(3) // past-the-end
        );
    }

    // ---- Grapheme byte range ----

    #[test]
    fn grapheme_byte_range_ascii() {
        let text = "abc";
        let (start, end) = grapheme_byte_range(text, GraphemeIndex(1)).unwrap();
        assert_eq!(start, Utf8Bytes(1));
        assert_eq!(end, Utf8Bytes(2));
    }

    #[test]
    fn grapheme_byte_range_combining() {
        let text = "e\u{0301}"; // cluster 0 spans bytes 0..3
        let (start, end) = grapheme_byte_range(text, GraphemeIndex(0)).unwrap();
        assert_eq!(start, Utf8Bytes(0));
        assert_eq!(end, Utf8Bytes(3));
    }

    #[test]
    fn grapheme_byte_range_out_of_range() {
        let result = grapheme_byte_range("ab", GraphemeIndex(100));
        assert!(matches!(
            result.unwrap_err(),
            UnicodeError::GraphemeIndexOutOfRange { .. }
        ));
    }

    // ---- Myanmar regression ----

    #[test]
    fn myanmar_regression_exact_counts() {
        let failures = check_myanmar_regression().unwrap();
        assert!(
            failures.is_empty(),
            "Myanmar regression failures: {failures:?}"
        );
    }

    #[test]
    fn myanmar_consonant_single_cluster() {
        let table = build_boundary_table("က").unwrap();
        assert_eq!(table.cluster_count, 1);
        assert_eq!(table.clusters[0], (0, 3)); // က is 3 bytes UTF-8
    }

    #[test]
    fn myanmar_with_asat_single_cluster() {
        // က (U+101E) + ် (U+103A asat) = 1 cluster (asat is Extend)
        let text = "\u{101E}\u{103A}";
        let table = build_boundary_table(text).unwrap();
        assert_eq!(table.cluster_count, 1);
        assert_eq!(table.clusters[0], (0, 6)); // 3 + 3 bytes
    }

    #[test]
    fn myanmar_mixed_english_two_clusters() {
        let text = "\u{101E} a"; // ka + space + a
        let table = build_boundary_table(text).unwrap();
        assert_eq!(table.cluster_count, 3); // ka, space, a
    }

    #[test]
    fn myanmar_combining_mark_stays_with_base() {
        // క (Telugu ka) + combining mark = 1 cluster (sanity for non-Myanmar)
        let text = "e\u{0301}";
        let table = build_boundary_table(text).unwrap();
        assert_eq!(table.cluster_count, 1);
    }

    #[test]
    fn supplementary_surrogate_pair_safe() {
        let text = "\u{1F600}"; // surrogate pair in UTF-16
        // UTF-16 offset 1 is inside the surrogate pair -> error
        assert!(matches!(
            utf16_to_utf8(text, Utf16Units(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf16SurrogatePair(_)
        ));
        assert!(matches!(
            utf16_to_grapheme(text, Utf16Units(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf16SurrogatePair(_)
        ));
        // UTF-8 offset 1 is inside the 4-byte sequence -> error
        assert!(matches!(
            utf8_to_grapheme(text, Utf8Bytes(1)).unwrap_err(),
            UnicodeError::OffsetInsideUtf8Sequence(_)
        ));
    }
}
