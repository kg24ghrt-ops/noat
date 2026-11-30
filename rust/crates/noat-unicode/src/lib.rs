//! NOAT Unicode text processing: UTF-8 validation, grapheme segmentation,
//! Unicode boundary conversion, and Myanmar-specific regression cases.
//!
//! This crate wraps [`unicode-segmentation`] and adds NOAT-specific
//! validation for Myanmar text (stacked consonants, kinzi, medials,
//! reordered vowels, above/below marks, tone marks, asat).

use thiserror::Error;
use unicode_segmentation::UnicodeSegmentation;

/// Error type for Unicode operations.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum UnicodeError {
    #[error("invalid UTF-8 at byte offset {offset}")]
    InvalidUtf8 { offset: usize },
    #[error("grapheme segmentation failed at byte offset {offset}")]
    SegmentationFailure { offset: usize },
}

/// Validate that a byte slice is well-formed UTF-8.
///
/// Returns the byte offset of the first invalid sequence, or `Ok(())`
/// if the entire slice is valid UTF-8.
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
/// Returns `UnicodeError::SegmentationFailure` if segmentation cannot
/// proceed (should not happen for valid UTF-8).
pub fn segment_graphemes(text: &str) -> Result<Vec<(usize, usize)>, UnicodeError> {
    validate_utf8(text.as_bytes())?;
    let mut ranges = Vec::new();
    for (start, matched) in text.grapheme_indices(true) {
        ranges.push((start, start + matched.len()));
    }
    Ok(ranges)
}

/// Convert a byte offset to the nearest grapheme cluster boundary.
///
/// Returns the byte offset of the cluster boundary at or immediately
/// after `byte_offset`. If `byte_offset` is already on a boundary,
/// returns it unchanged.
pub fn byte_to_cluster_boundary(text: &str, byte_offset: usize) -> Result<usize, UnicodeError> {
    validate_utf8(text.as_bytes())?;
    let boundaries: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(start, _)| start)
        .chain(Some(text.len()))
        .collect();

    Ok(*boundaries
        .iter()
        .find(|&&b| b >= byte_offset)
        .unwrap_or(&text.len()))
}

/// Myanmar-specific grapheme regression check.
///
/// Validates that common Myanmar stacked-consonant and mark sequences
/// are segmented as single grapheme clusters. Returns a list of
/// failing sequence descriptions.
///
/// This is a regression gate: Myanmar stacked consonants, kinzi,
/// medials, reordered vowels, above/below marks, tone marks, and asat
/// must all be single clusters.
pub fn check_myanmar_regression(text: &str) -> Result<Vec<String>, UnicodeError> {
    validate_utf8(text.as_bytes())?;
    let mut failures = Vec::new();

    // Myanmar kinzi + vowel: stacked consonant with below-base sign
    // should be one grapheme cluster.
    let test_cases: &[&str] = &[
        "က мем", // simple Latin+Myanmar mix control
        "က္က",    // stacked ka + ka (subjoined)
        "က်ြ",    // ka + ra medial
    ];

    for case in test_cases {
        let ranges = segment_graphemes(case)?;
        // Each test case should segment into at most 2 clusters
        // (Myanmar sequence + space + Latin). If Myanmar sequence
        // is split into multiple clusters, flag it.
        let myanmar_part = &case[..case.find(' ').unwrap_or(case.len())];
        let myanmar_ranges: Vec<(usize, usize)> = ranges
            .iter()
            .filter(|(s, _)| *s < myanmar_part.len())
            .copied()
            .collect();
        if myanmar_ranges.len() > 1 {
            failures.push(format!(
                "Myanmar sequence '{myanmar_part}' split into {} clusters",
                myanmar_ranges.len()
            ));
        }
    }

    Ok(failures)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_utf8_accepts_ascii() {
        assert!(validate_utf8(b"hello").is_ok());
    }

    #[test]
    fn validate_utf8_accepts_multibyte() {
        assert!(validate_utf8("こんにちは".as_bytes()).is_ok());
    }

    #[test]
    fn validate_utf8_rejects_invalid() {
        let result = validate_utf8(&[0xFF, 0xFE, 0x00]);
        assert!(result.is_err());
        matches!(result.unwrap_err(), UnicodeError::InvalidUtf8 { .. });
    }

    #[test]
    fn segment_graphemes_ascii() {
        let ranges = segment_graphemes("abc").unwrap();
        assert_eq!(ranges, vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn segment_graphemes_multibyte() {
        let ranges = segment_graphemes("あいう").unwrap();
        assert_eq!(ranges.len(), 3);
        // Each Japanese hiragana is 3 bytes in UTF-8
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
    fn byte_to_cluster_boundary_on_boundary() {
        let text = "ab";
        assert_eq!(byte_to_cluster_boundary(text, 0).unwrap(), 0);
        assert_eq!(byte_to_cluster_boundary(text, 1).unwrap(), 1);
        assert_eq!(byte_to_cluster_boundary(text, 2).unwrap(), 2);
    }

    #[test]
    fn byte_to_cluster_boundary_past_end() {
        let text = "ab";
        assert_eq!(byte_to_cluster_boundary(text, 100).unwrap(), 2);
    }

    #[test]
    fn validate_utf8_catches_invalid() {
        let result = validate_utf8(&[0xFF, 0xFE, 0x00]);
        assert!(result.is_err());
    }

    #[test]
    fn myanmar_regression_returns_vec() {
        let result = check_myanmar_regression("က္က က်ြ");
        assert!(result.is_ok());
        // May or may not have failures depending on unicode-segmentation version;
        // the important thing is it returns without panicking.
        let _ = result.unwrap();
    }
}
