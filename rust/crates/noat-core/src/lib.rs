//! NOAT core: document state, text editing operations, selection,
//! composition state, and versioned document snapshots.
//!
//! # Indexing convention
//!
//! All document positions use grapheme-cluster indices internally:
//! - Cluster index 0 = before the first cluster
//! - Cluster index N = after the last cluster (where N = cluster_count)
//! - Cursor and selection are expressed in cluster indices
//!
//! UTF-8 byte offsets are used only for internal storage and for
//! conversion at the Android/JNI boundary (see [`noat_unicode`]).
//!
//! # Revision semantics
//!
//! - Content mutations (`insert_text`, `delete_backward`,
//!   `delete_forward`, `replace_selection`, `commit_composition`)
//!   increment the revision.
//! - Selection-only changes (`set_selection`, `move_cursor`,
//!   `select_all`) do NOT increment the revision.
//! - Composition lifecycle (`begin_composition`, `update_composition`,
//!   `cancel_composition`) increments the revision because the
//!   composition state is part of the document snapshot.

use noat_unicode::{UnicodeError, segment_graphemes};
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

    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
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
        let ranges = segment_graphemes(&text)?;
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

    #[error("cannot insert at cluster index {index}: out of bounds")]
    InsertOutOfBounds { index: usize },

    #[error("text is read-only")]
    ReadOnly,

    #[error(transparent)]
    Unicode(#[from] UnicodeError),
}

/// Mutable document state. Edits that modify content increment the
/// revision and produce a new [`DocumentSnapshot`].
#[derive(Debug, Clone)]
pub struct Document {
    snapshot: DocumentSnapshot,
}

impl Document {
    /// Create a new document from UTF-8 text.
    pub fn new(text: String) -> Result<Self, DocumentError> {
        Ok(Self {
            snapshot: DocumentSnapshot::new(text)?,
        })
    }

    /// Returns a reference to the current immutable snapshot.
    pub fn snapshot(&self) -> &DocumentSnapshot {
        &self.snapshot
    }

    /// Returns the current revision number.
    pub fn revision(&self) -> u64 {
        self.snapshot.revision
    }

    /// Returns the number of grapheme clusters in the document.
    pub fn cluster_count(&self) -> usize {
        self.snapshot.cluster_count()
    }

    /// Returns true if the document has no committed text and no
    /// composition.
    pub fn is_empty(&self) -> bool {
        self.snapshot.text.is_empty() && self.snapshot.composition.is_none()
    }

    /// Atomically replace the entire document snapshot.
    ///
    /// Used by the Android JNI boundary to apply editor snapshots from
    /// the Kotlin side. The new revision must be strictly greater than
    /// the current revision; otherwise the update is rejected to prevent
    /// out-of-order or stale updates from diverging the native state.
    pub fn apply_snapshot(&mut self, snapshot: DocumentSnapshot) -> Result<(), DocumentError> {
        if snapshot.revision <= self.snapshot.revision {
            return Err(DocumentError::ReadOnly);
        }
        self.snapshot = snapshot;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Selection
    // -----------------------------------------------------------------------

    /// Set the selection. Does NOT increment the revision (selection-only
    /// change).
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

    /// Move the cursor by `delta` clusters. Clamped to [0, cluster_count].
    /// Does NOT increment the revision.
    pub fn move_cursor(&mut self, delta: isize) -> Result<(), DocumentError> {
        let current = self.snapshot.selection.start as isize;
        let new = (current + delta).clamp(0, self.snapshot.cluster_count() as isize) as usize;
        self.set_selection(Selection::new(new, new)?)
    }

    /// Select all clusters in the document. Does NOT increment the revision.
    pub fn select_all(&mut self) -> Result<(), DocumentError> {
        let count = self.snapshot.cluster_count();
        self.set_selection(Selection::new(0, count)?)
    }

    /// Collapse the selection to a caret at the given cluster index.
    /// Does NOT increment the revision.
    pub fn set_cursor(&mut self, cluster_index: usize) -> Result<(), DocumentError> {
        self.set_selection(Selection::new(cluster_index, cluster_index)?)
    }

    /// Returns the current cursor cluster index (start of selection;
    /// equal to end if caret).
    pub fn cursor(&self) -> usize {
        self.snapshot.selection.start
    }

    // -----------------------------------------------------------------------
    // Content mutation (increments revision)
    // -----------------------------------------------------------------------

    /// Replace the selected range with `text`. If the selection is a
    /// caret (empty), inserts `text` at the cursor position.
    /// Increments the revision.
    pub fn replace_selection(&mut self, text: &str) -> Result<(), DocumentError> {
        noat_unicode::validate_utf8(text.as_bytes())?;

        let sel = self.snapshot.selection;
        let start_byte = self.cluster_to_byte(sel.start)?;
        let end_byte = self.cluster_to_byte(sel.end)?;

        // Build new text: [0, start_byte) + replacement + [end_byte, len)
        let mut new_text =
            String::with_capacity(self.snapshot.text.len() + text.len() - (end_byte - start_byte));
        new_text.push_str(&self.snapshot.text[..start_byte]);
        new_text.push_str(text);
        new_text.push_str(&self.snapshot.text[end_byte..]);

        let mut snapshot = DocumentSnapshot::new(new_text)?;
        snapshot.revision = self.snapshot.revision + 1;

        // After replacement, cursor sits after the inserted text.
        // Count clusters in the inserted text to position the cursor.
        let inserted_clusters = segment_graphemes(text)?.len();
        let new_cursor = sel.start + inserted_clusters;
        snapshot.selection = Selection::new(new_cursor, new_cursor)?;

        self.snapshot = snapshot;
        Ok(())
    }

    /// Insert `text` at the current cursor position.
    /// Increments the revision.
    pub fn insert_text(&mut self, text: &str) -> Result<(), DocumentError> {
        self.replace_selection(text)
    }

    /// Delete the grapheme cluster before the cursor (backspace).
    /// If there is a non-empty selection, deletes the selection instead.
    /// Increments the revision.
    pub fn delete_backward(&mut self) -> Result<(), DocumentError> {
        let sel = self.snapshot.selection;

        if !sel.is_empty() {
            // Delete the selected range.
            return self.replace_selection("");
        }

        if sel.start == 0 {
            return Ok(()); // Nothing to delete at start.
        }

        // Delete the cluster before the cursor.
        let cluster_index = sel.start - 1;
        let start_byte = self.cluster_to_byte(cluster_index)?;
        let end_byte = self.cluster_to_byte(sel.start)?;

        let mut new_text =
            String::with_capacity(self.snapshot.text.len() - (end_byte - start_byte));
        new_text.push_str(&self.snapshot.text[..start_byte]);
        new_text.push_str(&self.snapshot.text[end_byte..]);

        let mut snapshot = DocumentSnapshot::new(new_text)?;
        snapshot.revision = self.snapshot.revision + 1;
        snapshot.selection = Selection::new(cluster_index, cluster_index)?;

        self.snapshot = snapshot;
        Ok(())
    }

    /// Delete the grapheme cluster at/after the cursor (forward delete).
    /// If there is a non-empty selection, deletes the selection instead.
    /// Increments the revision.
    pub fn delete_forward(&mut self) -> Result<(), DocumentError> {
        let sel = self.snapshot.selection;

        if !sel.is_empty() {
            return self.replace_selection("");
        }

        if sel.start >= self.snapshot.cluster_count() {
            return Ok(()); // Nothing to delete at end.
        }

        // Delete the cluster at the cursor.
        let start_byte = self.cluster_to_byte(sel.start)?;
        let end_byte = self.cluster_to_byte(sel.start + 1)?;

        let mut new_text =
            String::with_capacity(self.snapshot.text.len() - (end_byte - start_byte));
        new_text.push_str(&self.snapshot.text[..start_byte]);
        new_text.push_str(&self.snapshot.text[end_byte..]);

        let mut snapshot = DocumentSnapshot::new(new_text)?;
        snapshot.revision = self.snapshot.revision + 1;
        snapshot.selection = Selection::new(sel.start, sel.start)?;

        self.snapshot = snapshot;
        Ok(())
    }

    /// Insert a newline at the cursor (Enter key).
    /// Increments the revision.
    pub fn enter(&mut self) -> Result<(), DocumentError> {
        self.insert_text("\n")
    }

    // -----------------------------------------------------------------------
    // Composition (IME)
    // -----------------------------------------------------------------------

    /// Begin an IME composition with the given text.
    /// Increments the revision.
    pub fn begin_composition(&mut self, text: String) {
        self.snapshot.composition = Some(Composition { text, cursor: 0 });
        self.snapshot.revision += 1;
    }

    /// Update the composition text.
    /// Increments the revision.
    pub fn update_composition(&mut self, text: String) {
        if let Some(ref mut comp) = self.snapshot.composition {
            comp.text = text;
            comp.cursor = 0;
        } else {
            self.snapshot.composition = Some(Composition { text, cursor: 0 });
        }
        self.snapshot.revision += 1;
    }

    /// Commit the composition text into the document at the cursor.
    /// The committed text replaces any selection and is inserted at the
    /// cursor position. Increments the revision (via replace_selection).
    pub fn commit_composition(&mut self) -> Result<Option<String>, DocumentError> {
        let comp = match self.snapshot.composition.take() {
            Some(c) => c,
            None => return Ok(None),
        };

        // Insert composition text at cursor, replacing selection if any.
        // replace_selection already increments the revision.
        self.replace_selection(&comp.text)?;

        Ok(Some(comp.text))
    }

    /// Cancel the current composition (discard uncommitted text).
    /// Increments the revision.
    pub fn cancel_composition(&mut self) -> Result<(), DocumentError> {
        if self.snapshot.composition.is_some() {
            self.snapshot.composition = None;
            self.snapshot.revision += 1;
        }
        Ok(())
    }

    /// Returns the current composition, if any.
    pub fn composition(&self) -> Option<&Composition> {
        self.snapshot.composition.as_ref()
    }

    /// Returns true if there is an active composition.
    pub fn has_composition(&self) -> bool {
        self.snapshot.composition.is_some()
    }

    // -----------------------------------------------------------------------
    // Private helpers
    // -----------------------------------------------------------------------

    /// Convert a cluster index to its UTF-8 byte offset.
    fn cluster_to_byte(&self, cluster_index: usize) -> Result<usize, DocumentError> {
        if cluster_index > self.snapshot.cluster_count() {
            return Err(DocumentError::ClusterOutOfBounds {
                index: cluster_index,
                len: self.snapshot.cluster_count(),
            });
        }
        if cluster_index == self.snapshot.cluster_count() {
            return Ok(self.snapshot.text.len());
        }
        Ok(self.snapshot.clusters[cluster_index].utf8_range.0)
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new(String::new()).expect("empty document is always valid UTF-8")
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
        assert_eq!(doc.cluster_count(), 0);
        assert!(doc.snapshot().selection.is_caret());
        assert!(doc.is_empty());
    }

    #[test]
    fn set_text_increments_revision() {
        let mut doc = Document::new("hello".to_string()).unwrap();
        assert_eq!(doc.revision(), 0);
        // Replace all content with "world"
        doc.select_all().unwrap();
        doc.insert_text("world").unwrap();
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
    fn move_cursor_clamped() {
        let mut doc = Document::new("abc".to_string()).unwrap();
        doc.set_cursor(1).unwrap();
        doc.move_cursor(5).unwrap();
        assert_eq!(doc.cursor(), 3);
        doc.move_cursor(-10).unwrap();
        assert_eq!(doc.cursor(), 0);
    }

    #[test]
    fn composition_lifecycle() {
        let mut doc = Document::default();
        doc.begin_composition("中".to_string());
        assert!(doc.has_composition());
        let committed = doc.commit_composition().unwrap();
        assert_eq!(committed, Some("中".to_string()));
        assert!(!doc.has_composition());
        assert_eq!(doc.snapshot().text, "中");
    }

    #[test]
    fn cancel_composition_removes_it() {
        let mut doc = Document::new("hello".to_string()).unwrap();
        doc.begin_composition(" world".to_string());
        assert!(doc.has_composition());
        doc.cancel_composition().unwrap();
        assert!(!doc.has_composition());
        assert_eq!(doc.snapshot().text, "hello");
    }

    #[test]
    fn insert_text_at_cursor() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.set_cursor(1).unwrap();
        doc.insert_text("X").unwrap();
        assert_eq!(doc.snapshot().text, "aXb");
        assert_eq!(doc.cursor(), 2); // cursor after inserted X
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn insert_text_with_selection_replaces() {
        let mut doc = Document::new("abcde".to_string()).unwrap();
        doc.set_selection(Selection::new(1, 3).expect("valid selection"))
            .unwrap(); // select "bc"
        doc.insert_text("XY").unwrap();
        assert_eq!(doc.snapshot().text, "aXYde");
        assert_eq!(doc.cursor(), 3); // cursor after "XY"
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn backspace_deletes_cluster_before_cursor() {
        let mut doc = Document::new("abc".to_string()).unwrap();
        doc.set_cursor(2).unwrap(); // cursor between b and c
        doc.delete_backward().unwrap();
        assert_eq!(doc.snapshot().text, "ac");
        assert_eq!(doc.cursor(), 1); // cursor after a
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn backspace_at_start_is_noop() {
        let mut doc = Document::new("a".to_string()).unwrap();
        let rev_before = doc.revision();
        doc.delete_backward().unwrap();
        assert_eq!(doc.revision(), rev_before); // no change
        assert_eq!(doc.cursor(), 0);
        assert_eq!(doc.snapshot().text, "a");
    }

    #[test]
    fn backspace_with_selection_deletes_selection() {
        let mut doc = Document::new("abcde".to_string()).unwrap();
        doc.set_selection(Selection::new(1, 3).expect("valid selection"))
            .unwrap(); // select "bc"
        doc.delete_backward().unwrap();
        assert_eq!(doc.snapshot().text, "ade");
        assert_eq!(doc.cursor(), 1);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn forward_delete_deletes_cluster_at_cursor() {
        let mut doc = Document::new("abc".to_string()).unwrap();
        doc.set_cursor(1).unwrap(); // cursor between a and b
        doc.delete_forward().unwrap();
        assert_eq!(doc.snapshot().text, "ac");
        assert_eq!(doc.cursor(), 1); // cursor still at position 1 (now after a, before c)
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn forward_delete_at_end_is_noop() {
        let mut doc = Document::new("a".to_string()).unwrap();
        doc.set_cursor(1).unwrap();
        let rev_before = doc.revision();
        doc.delete_forward().unwrap();
        assert_eq!(doc.revision(), rev_before);
        assert_eq!(doc.snapshot().text, "a");
    }

    #[test]
    fn replace_selection_with_empty_deletes() {
        let mut doc = Document::new("abcde".to_string()).unwrap();
        doc.set_selection(Selection::new(1, 4).expect("valid selection"))
            .unwrap(); // select "bcd"
        doc.replace_selection("").unwrap();
        assert_eq!(doc.snapshot().text, "ae");
        assert_eq!(doc.cursor(), 1);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn select_all() {
        let mut doc = Document::new("abc".to_string()).unwrap();
        doc.select_all().unwrap();
        assert_eq!(
            doc.snapshot().selection,
            Selection::new(0, 3).expect("valid selection")
        );
        // select_all does not increment revision
        assert_eq!(doc.revision(), 0);
    }

    #[test]
    fn set_selection_no_revision_increment() {
        let mut doc = Document::new("abc".to_string()).unwrap();
        let rev_before = doc.revision();
        doc.set_selection(Selection::new(2, 2).expect("valid selection"))
            .unwrap();
        assert_eq!(doc.revision(), rev_before);
    }

    #[test]
    fn commit_composition_inserts_at_cursor() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.set_cursor(1).unwrap();
        doc.begin_composition("X".to_string());
        let committed = doc.commit_composition().unwrap();
        assert_eq!(committed, Some("X".to_string()));
        assert_eq!(doc.snapshot().text, "aXb");
        assert!(!doc.has_composition());
    }

    #[test]
    fn commit_composition_with_no_composition_returns_none() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        let result = doc.commit_composition().unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn update_composition_changes_text() {
        let mut doc = Document::default();
        doc.begin_composition("hello".to_string());
        doc.update_composition("world".to_string());
        assert_eq!(doc.composition().unwrap().text, "world");
        assert_eq!(doc.revision(), 2); // begin + update = 2 revisions
    }

    #[test]
    fn multi_byte_text_cluster_aware() {
        // "e" + combining acute = 1 cluster (3 bytes)
        let mut doc = Document::new("e\u{0301}".to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 1);
        doc.set_cursor(1).unwrap();
        doc.delete_backward().unwrap();
        assert_eq!(doc.snapshot().text, "");
        assert_eq!(doc.cursor(), 0);
    }

    #[test]
    fn selection_out_of_bounds_rejected() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        // 2 clusters, so selection end 3 is out of bounds
        let result = doc.set_selection(Selection::new(0, 3).expect("valid selection construction"));
        assert!(result.is_err());
        matches!(
            result.unwrap_err(),
            DocumentError::ClusterOutOfBounds { .. }
        );
    }

    // ---- Stale snapshot / revision ordering regression tests ----

    #[test]
    fn stale_snapshot_rejected() {
        // Revision must be strictly greater than current. A stale (lower or
        // equal) revision cannot overwrite newer document state.
        let mut doc = Document::new("hello".to_string()).unwrap();
        assert_eq!(doc.revision(), 0);

        // Apply a valid edit to revision 1.
        doc.select_all().unwrap();
        doc.insert_text("world").unwrap();
        assert_eq!(doc.revision(), 1);
        assert_eq!(doc.snapshot().text, "world");

        // Stale revision 0 must be rejected.
        let mut stale = DocumentSnapshot::new("stale".to_string()).unwrap();
        stale.revision = 0;
        assert!(doc.apply_snapshot(stale).is_err());
        // State must be unchanged.
        assert_eq!(doc.revision(), 1);
        assert_eq!(doc.snapshot().text, "world");
    }

    #[test]
    fn equal_revision_rejected() {
        // Revision equal to current is rejected (must be strictly greater).
        let mut doc = Document::new("hello".to_string()).unwrap();
        assert_eq!(doc.revision(), 0);

        let mut same = DocumentSnapshot::new("same".to_string()).unwrap();
        same.revision = 0;
        assert!(doc.apply_snapshot(same).is_err());
        assert_eq!(doc.revision(), 0);
        assert_eq!(doc.snapshot().text, "hello");
    }

    #[test]
    fn revision_monotonic_after_multiple_edits() {
        let mut doc = Document::new("a".to_string()).unwrap();
        assert_eq!(doc.revision(), 0);

        // Move cursor to end before inserting.
        doc.set_cursor(doc.cluster_count()).unwrap();
        doc.insert_text("b").unwrap();
        assert_eq!(doc.revision(), 1);
        assert_eq!(doc.snapshot().text, "ab");

        doc.insert_text("c").unwrap();
        assert_eq!(doc.revision(), 2);
        assert_eq!(doc.snapshot().text, "abc");
    }

    // ---- Selection replacement regression tests ----

    #[test]
    fn selection_replacement_deletes_selected_range() {
        let mut doc = Document::new("abcde".to_string()).unwrap();
        doc.set_selection(Selection::new(1, 4).unwrap()).unwrap(); // "bcd"
        doc.replace_selection("XY".to_string().as_str()).unwrap();
        assert_eq!(doc.snapshot().text, "aXYe");
        // Cursor sits after inserted text: cluster 1 + 2 inserted clusters = 3
        assert_eq!(doc.cursor(), 3);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn caret_insertion_does_not_delete() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.set_cursor(1).unwrap();
        doc.insert_text("X".to_string().as_str()).unwrap();
        assert_eq!(doc.snapshot().text, "aXb");
        assert_eq!(doc.cursor(), 2); // cursor after inserted X
        assert_eq!(doc.revision(), 1);
    }

    // ---- Backspace / forward delete regression tests ----

    #[test]
    fn backspace_deletes_cluster_before_cursor_at_start() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.set_cursor(1).unwrap(); // cursor between a and b
        doc.delete_backward().unwrap();
        assert_eq!(doc.snapshot().text, "b");
        assert_eq!(doc.cursor(), 0);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn forward_delete_deletes_cluster_at_cursor_start() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.set_cursor(0).unwrap(); // cursor before a
        doc.delete_forward().unwrap();
        assert_eq!(doc.snapshot().text, "b");
        assert_eq!(doc.cursor(), 0);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn forward_delete_with_selection_deletes_selection() {
        let mut doc = Document::new("abcde".to_string()).unwrap();
        doc.set_selection(Selection::new(1, 3).unwrap()).unwrap(); // "bc"
        doc.delete_forward().unwrap();
        assert_eq!(doc.snapshot().text, "ade");
        assert_eq!(doc.cursor(), 1);
        assert_eq!(doc.revision(), 1);
    }

    // ---- Composition lifecycle regression tests ----

    #[test]
    fn commit_composition_clears_composing_region() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.set_cursor(1).unwrap();
        doc.begin_composition("X".to_string());
        assert!(doc.has_composition());

        let committed = doc.commit_composition().unwrap();
        assert_eq!(committed, Some("X".to_string()));
        assert!(!doc.has_composition());
        assert_eq!(doc.snapshot().text, "aXb");
        assert_eq!(doc.revision(), 2); // begin + commit
    }

    #[test]
    fn cancel_composition_clears_composing_region() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.begin_composition("X".to_string());
        assert!(doc.has_composition());

        doc.cancel_composition().unwrap();
        assert!(!doc.has_composition());
        assert_eq!(doc.snapshot().text, "ab"); // unchanged
        // begin (0->1) + cancel (1->2)
        assert_eq!(doc.revision(), 2);
    }

    #[test]
    fn update_composition_replaces_text() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        doc.begin_composition("hello".to_string()); // rev 0->1
        doc.update_composition("world".to_string()); // rev 1->2
        assert_eq!(doc.composition().unwrap().text, "world");
        assert_eq!(doc.revision(), 2);
    }

    #[test]
    fn commit_composition_with_none_returns_none() {
        let mut doc = Document::new("ab".to_string()).unwrap();
        let result = doc.commit_composition().unwrap();
        assert_eq!(result, None);
        assert!(!doc.has_composition());
    }

    // ---- Myanmar / complex-script regression tests ----

    #[test]
    fn myanmar_consonant_with_asat_is_one_cluster() {
        // က (U+101E) + ် (U+103A asat) = 1 grapheme cluster
        let mut doc = Document::new("\u{101E}\u{103A}".to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 1);

        doc.set_cursor(1).unwrap();
        doc.delete_backward().unwrap();
        // Backspace deletes the whole cluster (consonant + asat together)
        assert_eq!(doc.snapshot().text, "");
        assert_eq!(doc.cursor(), 0);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn myanmar_two_clusters_backspace_one() {
        // က + ် + က = 2 clusters
        let mut doc = Document::new("\u{101E}\u{103A}\u{101E}".to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 2);

        doc.set_cursor(2).unwrap(); // cursor at end
        doc.delete_backward().unwrap();
        assert_eq!(doc.cluster_count(), 1);
        assert_eq!(doc.cursor(), 1);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn supplementary_emoji_is_one_cluster() {
        // U+1F600 (grinning face) = 1 grapheme cluster, 4 UTF-8 bytes, 2 UTF-16 units
        let mut doc = Document::new("\u{1F600}".to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 1);

        doc.set_cursor(1).unwrap();
        doc.delete_backward().unwrap();
        assert_eq!(doc.snapshot().text, "");
        assert_eq!(doc.cursor(), 0);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn mixed_myanmar_latin_cluster_count() {
        // က + space + a = 3 clusters (Myanmar consonant, space, Latin)
        let mut doc = Document::new("\u{101E} a".to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 3);

        doc.set_cursor(1).unwrap(); // cursor after Myanmar ka
        doc.delete_backward().unwrap();
        assert_eq!(doc.cluster_count(), 2);
        assert_eq!(doc.snapshot().text, " a");
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn multiline_text_cluster_aware() {
        let mut doc = Document::new("a\nb".to_string()).unwrap();
        assert_eq!(doc.cluster_count(), 3); // a, \n, b

        doc.set_cursor(1).unwrap(); // cursor after a, before \n
        doc.delete_backward().unwrap();
        assert_eq!(doc.snapshot().text, "\nb");
        assert_eq!(doc.cursor(), 0);
        assert_eq!(doc.revision(), 1);
    }

    #[test]
    fn punctuation_and_emoji_clusters() {
        let mut doc = Document::new("hi! \u{1F600}".to_string()).unwrap();
        // h, i, !, space, emoji = 5 clusters
        assert_eq!(doc.cluster_count(), 5);

        doc.set_cursor(5).unwrap(); // cursor at end
        doc.delete_backward().unwrap();
        assert_eq!(doc.cluster_count(), 4);
        assert_eq!(doc.snapshot().text, "hi! ");
        assert_eq!(doc.revision(), 1);
    }
}
