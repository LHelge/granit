//! Blockquote alert completion, like the web editor's: typing `> [!` at the
//! start of a line offers the GitHub alert types (`[!NOTE]`, `[!TIP]`, …),
//! and accepting one inserts it with a `> ` continuation line for the alert's
//! text. Kept free of GPUI; the `[[` popup in [`super::links`] shows the
//! entries.
//!
//! The marker being typed ([`granit_core::markdown::LinkSpans::alert_query`])
//! and the kinds there are ([`AlertKind`]) come from the core, so the editor
//! offers exactly the kinds the slides draw.

use std::ops::Range;

use granit_core::markdown::AlertKind;

use super::wiki_links::{Candidate, CandidateKind};

/// The alert types whose name starts with `typed`, ignoring case, as popup
/// entries labelled `[!TYPE]`.
pub fn complete(typed: &str) -> Vec<Candidate> {
    let typed = typed.to_uppercase();
    AlertKind::ALL
        .into_iter()
        .filter(|kind| kind.marker().starts_with(&typed))
        .map(|kind| Candidate {
            label: format!("[!{}]", kind.marker()),
            kind: CandidateKind::Alert {
                detail: kind.purpose(),
            },
        })
        .collect()
}

/// The edit that accepts `label` (`[!NOTE]`) for the marker at `start`:
/// replace the typed `[!…` up to the caret with the label and a new `> `
/// line. The caret belongs at the end of the replacement.
pub fn completion_edit(start: usize, cursor: usize, label: &str) -> (Range<usize>, String) {
    (start..cursor.max(start), format!("{label}\n> "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_filter_by_prefix_ignoring_case() {
        let labels = |typed| {
            complete(typed)
                .into_iter()
                .map(|c| c.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("").len(), 5);
        assert_eq!(labels("wa"), ["[!WARNING]"]);
        assert_eq!(labels("I"), ["[!IMPORTANT]"]);
        assert!(labels("x").is_empty());
    }

    #[test]
    fn accepting_inserts_the_marker_and_a_quote_line() {
        let text = "> [!ti";
        let (range, insert) = completion_edit(2, text.len(), "[!TIP]");
        let mut out = text.to_string();
        out.replace_range(range, &insert);
        assert_eq!(out, "> [!TIP]\n> ");
    }
}
