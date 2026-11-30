//! NOAT core: document state, text editing operations, selection,
//! composition state, and versioned document snapshots.
//!
//! This crate is independent of Android and GPU APIs. It owns the
//! document model that all higher layers (shaping, layout, render)
//! consume through immutable snapshots.

use thiserror::Error;

/// A grapheme cluster: the smallest user-perceived character unit
/// used for cursor movement, backspace, and shaping boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GraphemeCluster {
    pub utf8_range: (usize, usize), // byte range into the document's UTF-8 string
    pub codepoint_count: usize,
}

/// Text selection: an inclusive start and exclusive end cluster index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub start: usize,
    pub end: usize,
}

impl Selection {
    pub fn new(start: usize, end: usize) -> Result<Self, DocumentError> {
        if start > end {
            return Err(DocumentError::InvalidSelection { start, end });
        }
        Ok(Self { start, end })
    }

    pub fn is_caret(&self) -> bool {
        self.start == self.end
    }
}

/// Composition (IME) state: uncommitted text being edited by the input method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composition {
    pub text: String,
    pub cursor: usize, // byte offset within `text`
}

/// A versioned, immutable document snapshot. Each edit produces a new
/// revision; older revisions can be coalesced or discarded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentSnapshot {
    pub revision: u64,
    pub text: String,
    pub clusters: Vec<GraphemeCluster>,
    pub selection: Selection,
    pub composition: Option<Composition>,
}

impl DocumentSnapshot {
    pub fn new(text: String) -> Result<Self, DocumentError> {
        let ranges = noat_unicode::segment_graphemes(&text)?;
        let clusters: Vec<GraphemeCluster> = ranges
            .into_iter()
            .map(|(start, end)| GraphemeCluster {
                utf8_range: (start, end),
                codepoint_count: text[start..end].chars().count(),
            })
            .collect();
        let selection = Selection::new(0, 0)?;
        Ok(Self {
            revision: 0,
            text,
            clusters,
            selection,
            composition: None,
        })
    }

    pub fn cluster_count(&self) -> usize {
        self.clusters.len()
    }
}

/// Errors produced by document operations.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum DocumentError {
    #[error("invalid selection: start={start} > end={end}")]
    InvalidSelection { start: usize, end: usize },
    #[error("cluster index out of bounds: {index} >= {len}")]
    ClusterOutOfBounds { index: usize, len: usize },
    #[error("invalid UTF-8 in document text")]
    InvalidUtf8,
    #[error("unsupported grapheme segmentation at byte offset {offset}")]
    SegmentationFailure { offset: usize },
    #[error(transparent)]
    Unicode(#[from] noat_unicode::UnicodeError),
}

/// Mutable document state. Edits increment the revision and produce a
/// new [`DocumentSnapshot`].
#[derive(Debug, Clone)]
pub struct Document {
    snapshot: DocumentSnapshot,
}

impl Document {
    pub fn new(text: String) -> Result<Self, DocumentError> {
        Ok(Self {
            snapshot: DocumentSnapshot::new(text)?,
        })
    }

    pub fn snapshot(&self) -> &DocumentSnapshot {
        &self.snapshot
    }

    pub fn revision(&self) -> u64 {
        self.snapshot.revision
    }

    pub fn set_text(&mut self, text: String) -> Result<(), DocumentError> {
        let snapshot = DocumentSnapshot::new(text)?;
        self.snapshot = DocumentSnapshot {
            revision: self.snapshot.revision + 1,
            ..snapshot
        };
        Ok(())
    }

    pub fn set_selection(&mut self, selection: Selection) -> Result<(), DocumentError> {
        if selection.end > self.snapshot.cluster_count() {
            return Err(DocumentError::ClusterOutOfBounds {
                index: selection.end,
                len: self.snapshot.cluster_count(),
            });
        }
        self.snapshot.selection = selection;
        Ok(())
    }

    pub fn move_selection(&mut self, delta: isize) -> Result<(), DocumentError> {
        let current = self.snapshot.selection.start as isize;
        let new = (current + delta).clamp(0, self.snapshot.cluster_count() as isize) as usize;
        self.set_selection(Selection::new(new, new)?)
    }

    pub fn backspace(&mut self) -> Result<(), DocumentError> {
        if self.snapshot.selection.is_caret() && self.snapshot.selection.start > 0 {
            self.move_selection(-1)?;
        }
        // Deletion logic handled by callers via edit(); here we just move caret.
        Ok(())
    }

    pub fn begin_composition(&mut self, text: String) {
        self.snapshot.composition = Some(Composition { text, cursor: 0 });
    }

    pub fn end_composition(&mut self) -> Option<String> {
        self.snapshot.composition.take().map(|c| c.text)
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new(String::new()).expect("empty document is always valid")
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_document_revision_zero() {
        let doc = Document::default();
        assert_eq!(doc.revision(), 0);
        assert_eq!(doc.snapshot().cluster_count(), 0);
        assert!(doc.snapshot().selection.is_caret());
    }

    #[test]
    fn set_text_increments_revision() {
        let mut doc = Document::new("hello".to_string()).unwrap();
        assert_eq!(doc.revision(), 0);
        doc.set_text("world".to_string()).unwrap();
        assert_eq!(doc.revision(), 1);
        assert_eq!(doc.snapshot().text, "world");
    }

    #[test]
    fn selection_is_caret_when_start_equals_end() {
        let sel = Selection::new(3, 3).unwrap();
        assert!(sel.is_caret());
        let sel = Selection::new(1, 5).unwrap();
        assert!(!sel.is_caret());
    }

    #[test]
    fn invalid_selection_rejected() {
        let result = Selection::new(5, 2);
        assert!(result.is_err());
        matches!(result.unwrap_err(), DocumentError::InvalidSelection { .. });
    }

    #[test]
    fn move_selection_clamped() {
        let mut doc = Document::new("abc".to_string()).unwrap();
        doc.set_selection(Selection::new(1, 1).unwrap()).unwrap();
        doc.move_selection(5).unwrap();
        assert_eq!(doc.snapshot().selection.start, 3);
        doc.move_selection(-10).unwrap();
        assert_eq!(doc.snapshot().selection.start, 0);
    }

    #[test]
    fn composition_lifecycle() {
        let mut doc = Document::default();
        doc.begin_composition("中".to_string());
        assert!(doc.snapshot().composition.is_some());
        let committed = doc.end_composition();
        assert_eq!(committed, Some("中".to_string()));
        assert!(doc.snapshot().composition.is_none());
    }

    #[test]
    fn backspace_at_start_is_noop() {
        let mut doc = Document::new("a".to_string()).unwrap();
        doc.backspace().unwrap();
        assert_eq!(doc.snapshot().selection.start, 0);
    }
}
