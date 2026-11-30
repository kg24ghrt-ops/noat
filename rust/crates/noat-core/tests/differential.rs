//! Differential regression tests comparing Rust `noat-core::Document`
//! against the C++ reference implementation (`TextDocument`).
//!
//! This test reads `differential_corpus.json` and applies each operation
//! sequence to a Rust `Document`, then compares the resulting state
//! against the expected values.
//!
//! The same corpus should be run against the C++ `TextDocument`
//! implementation in CI (or manually) to verify behavioral equivalence.
//! Any discrepancies must be documented rather than silently accepted.

use noat_core::{Document, DocumentError, Selection};
use serde::Deserialize;
use std::fs;

/// A single test case from the corpus.
#[derive(Debug, Deserialize)]
struct CorpusCase {
    name: String,
    initial_text: String,
    operations: Vec<Operation>,
    expected: ExpectedState,
}

/// An operation to apply to the document.
#[derive(Debug, Deserialize)]
#[serde(tag = "op")]
enum Operation {
    #[serde(rename = "insert_text")]
    InsertText { text: String },
    #[serde(rename = "delete_backward")]
    DeleteBackward,
    #[serde(rename = "delete_forward")]
    DeleteForward,
    #[serde(rename = "replace_selection")]
    ReplaceSelection { text: String },
    #[serde(rename = "set_selection")]
    SetSelection { start: usize, end: usize },
    #[serde(rename = "move_cursor")]
    MoveCursor { delta: isize },
    #[serde(rename = "select_all")]
    SelectAll,
    #[serde(rename = "enter")]
    Enter,
    #[serde(rename = "begin_composition")]
    BeginComposition { text: String },
    #[serde(rename = "update_composition")]
    UpdateComposition { text: String },
    #[serde(rename = "commit_composition")]
    CommitComposition,
    #[serde(rename = "cancel_composition")]
    CancelComposition,
}

/// Expected final document state.
#[derive(Debug, Deserialize)]
struct ExpectedState {
    text: String,
    cursor: usize,
    selection_start: usize,
    selection_end: usize,
    revision: u64,
    cluster_count: usize,
    has_composition: bool,
}

/// A wrapper for the corpus JSON file.
#[derive(Debug, Deserialize)]
struct CorpusFile {
    test_cases: Vec<CorpusCase>,
}

/// Load the corpus from the JSON file.
fn load_corpus() -> Vec<CorpusCase> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("differential_corpus.json");
    let content =
        fs::read_to_string(&path).unwrap_or_else(|_| panic!("failed to read corpus at {:?}", path));
    let file: CorpusFile = serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("failed to parse corpus JSON: {}", e));
    file.test_cases
}

/// Apply an operation to the document.
fn apply_op(doc: &mut Document, op: &Operation) -> Result<(), DocumentError> {
    match op {
        Operation::InsertText { text } => doc.insert_text(text),
        Operation::DeleteBackward => doc.delete_backward(),
        Operation::DeleteForward => doc.delete_forward(),
        Operation::ReplaceSelection { text } => doc.replace_selection(text),
        Operation::SetSelection { start, end } => doc.set_selection(Selection::new(*start, *end)?),
        Operation::MoveCursor { delta } => doc.move_cursor(*delta),
        Operation::SelectAll => doc.select_all(),
        Operation::Enter => doc.enter(),
        Operation::BeginComposition { text } => {
            doc.begin_composition(text.clone());
            Ok(())
        }
        Operation::UpdateComposition { text } => {
            doc.update_composition(text.clone());
            Ok(())
        }
        Operation::CommitComposition => {
            doc.commit_composition()?;
            Ok(())
        }
        Operation::CancelComposition => doc.cancel_composition(),
    }
}

#[test]
fn differential_corpus_matches_expected() {
    let cases = load_corpus();
    assert!(!cases.is_empty(), "corpus should not be empty");

    for case in &cases {
        let mut doc = Document::new(case.initial_text.clone())
            .unwrap_or_else(|e| panic!("failed to create document for '{}': {}", case.name, e));

        for op in &case.operations {
            apply_op(&mut doc, op).unwrap_or_else(|e| {
                panic!("operation failed in '{}': {}", case.name, e);
            });
        }

        let snapshot = doc.snapshot();

        assert_eq!(
            snapshot.text, case.expected.text,
            "case '{}': text mismatch",
            case.name
        );
        assert_eq!(
            doc.cursor(),
            case.expected.cursor,
            "case '{}': cursor mismatch",
            case.name
        );
        assert_eq!(
            snapshot.selection.start, case.expected.selection_start,
            "case '{}': selection_start mismatch",
            case.name
        );
        assert_eq!(
            snapshot.selection.end, case.expected.selection_end,
            "case '{}': selection_end mismatch",
            case.name
        );
        assert_eq!(
            doc.revision(),
            case.expected.revision,
            "case '{}': revision mismatch",
            case.name
        );
        assert_eq!(
            doc.cluster_count(),
            case.expected.cluster_count,
            "case '{}': cluster_count mismatch",
            case.name
        );
        assert_eq!(
            doc.has_composition(),
            case.expected.has_composition,
            "case '{}': has_composition mismatch",
            case.name
        );
    }
}

#[test]
fn differential_corpus_has_myanmar_case() {
    let cases = load_corpus();
    assert!(
        cases
            .iter()
            .any(|c| c.name.contains("myanmar") || c.name.contains("mynmar")),
        "corpus should include a Myanmar test case"
    );
}

#[test]
fn differential_corpus_has_supplementary_case() {
    let cases = load_corpus();
    assert!(
        cases.iter().any(|c| c.name.contains("supplementary")),
        "corpus should include a supplementary character test case"
    );
}

#[test]
fn differential_corpus_has_composition_case() {
    let cases = load_corpus();
    assert!(
        cases.iter().any(|c| c.name.contains("composition")),
        "corpus should include a composition test case"
    );
}
