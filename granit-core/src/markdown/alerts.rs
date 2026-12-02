//! GitHub alerts (`> [!NOTE]`, `> [!TIP]`, …): the kinds there are, the
//! box the slide renderer draws for one, and the alert marker being typed
//! at a caret, for an editor that completes it.
//!
//! pulldown-cmark recognizes the markers; [`AlertKind`] is the one list of
//! them the rest of Granit reads, so the editor offers exactly the kinds
//! the renderer draws.

use pulldown_cmark::BlockQuoteKind;

use super::LinkSpans;

/// A kind of GitHub alert, the `TYPE` of `> [!TYPE]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    /// Every kind, in the order GitHub documents them.
    pub const ALL: [AlertKind; 5] = [
        AlertKind::Note,
        AlertKind::Tip,
        AlertKind::Important,
        AlertKind::Warning,
        AlertKind::Caution,
    ];

    /// The type as written in the marker: `NOTE` for `> [!NOTE]`.
    pub fn marker(self) -> &'static str {
        match self {
            AlertKind::Note => "NOTE",
            AlertKind::Tip => "TIP",
            AlertKind::Important => "IMPORTANT",
            AlertKind::Warning => "WARNING",
            AlertKind::Caution => "CAUTION",
        }
    }

    /// What the kind is for, in GitHub's words.
    pub fn purpose(self) -> &'static str {
        match self {
            AlertKind::Note => "Useful information that users should know",
            AlertKind::Tip => "Helpful advice for doing things better or more easily",
            AlertKind::Important => "Key information users need to know to achieve their goal",
            AlertKind::Warning => "Urgent info that needs immediate user attention",
            AlertKind::Caution => "Advises about risks or negative outcomes of certain actions",
        }
    }

    /// The opening HTML of the alert's box: its `div`, and a title line with
    /// an inline SVG icon and the kind's name. The caller closes the `div`.
    pub(super) fn open_html(self) -> String {
        let (class, label, icon) = match self {
            AlertKind::Note => (
                "markdown-alert-note",
                "Note",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/></svg>"#,
            ),
            AlertKind::Tip => (
                "markdown-alert-tip",
                "Tip",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5"/><path d="M9 18h6"/><path d="M10 22h4"/></svg>"#,
            ),
            AlertKind::Important => (
                "markdown-alert-important",
                "Important",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>"#,
            ),
            AlertKind::Warning => (
                "markdown-alert-warning",
                "Warning",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>"#,
            ),
            AlertKind::Caution => (
                "markdown-alert-caution",
                "Caution",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="7.86 2 16.14 2 22 7.86 22 16.14 16.14 22 7.86 22 2 16.14 2 7.86 7.86 2"/><line x1="15" y1="9" x2="9" y2="15"/><line x1="9" y1="9" x2="15" y2="15"/></svg>"#,
            ),
        };
        format!(
            r#"<div class="markdown-alert {class}"><p class="markdown-alert-title">{icon} {label}</p>"#,
        )
    }
}

impl From<BlockQuoteKind> for AlertKind {
    fn from(kind: BlockQuoteKind) -> Self {
        match kind {
            BlockQuoteKind::Note => AlertKind::Note,
            BlockQuoteKind::Tip => AlertKind::Tip,
            BlockQuoteKind::Important => AlertKind::Important,
            BlockQuoteKind::Warning => AlertKind::Warning,
            BlockQuoteKind::Caution => AlertKind::Caution,
        }
    }
}

/// An alert marker being typed: `> [!` and a partial type before the caret
/// ([`LinkSpans::alert_query`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertQuery {
    /// Byte offset of the `[!`.
    pub start: usize,
    /// The type typed so far, between the `[!` and the caret.
    pub typed: String,
}

impl LinkSpans {
    /// The alert marker being typed at `cursor` in `text`, the text these
    /// spans were found in: the caret's line up to the caret is `>`,
    /// optional whitespace, `[!` and word characters, and the `[!` is not in
    /// code or raw HTML. `None` when no marker is being typed, or when the
    /// caret is inside a character.
    pub fn alert_query(&self, text: &str, cursor: usize) -> Option<AlertQuery> {
        let cursor = cursor.min(text.len());
        if !text.is_char_boundary(cursor) {
            return None;
        }
        let line_start = text[..cursor].rfind('\n').map_or(0, |at| at + 1);
        let before = text[line_start..cursor].strip_prefix('>')?;
        let typed = before.trim_start().strip_prefix("[!")?;
        if !typed.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let start = cursor - typed.len() - 2;
        if self.in_code(start) {
            return None;
        }
        Some(AlertQuery {
            start,
            typed: typed.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::markdown::Markdown;

    use super::*;

    fn query(text: &str) -> Option<AlertQuery> {
        Markdown::body_only(text)
            .link_spans()
            .alert_query(text, text.len())
    }

    #[test]
    fn a_marker_after_a_quote_is_found() {
        assert_eq!(
            query("text\n> [!"),
            Some(AlertQuery {
                start: 7,
                typed: String::new()
            })
        );
        assert_eq!(query(">[!wa").unwrap().typed, "wa");
        assert_eq!(query(">  [!NO").unwrap().start, 3);
    }

    #[test]
    fn no_marker_outside_a_quote_or_after_other_text() {
        for text in ["[!", "a > [!", "> x [!", "> [!no te", "  > [!", "> [[!"] {
            assert_eq!(query(text), None, "{text:?}");
        }
    }

    #[test]
    fn no_marker_inside_code() {
        assert_eq!(query("```\n> [!"), None);
        assert_eq!(query("<div>\n> [!"), None, "raw HTML");
    }

    #[test]
    fn a_caret_inside_a_character_finds_no_marker() {
        let text = "> [!å";
        let spans = Markdown::body_only(text).link_spans();
        assert_eq!(spans.alert_query(text, text.len() - 1), None);
    }

    #[test]
    fn every_marker_parses_as_its_own_kind() {
        use pulldown_cmark::{Event, Parser, Tag};

        use crate::markdown::links::link_options;

        for kind in AlertKind::ALL {
            let text = format!("> [!{}]\n> x\n", kind.marker());
            let parsed = Parser::new_ext(&text, link_options()).find_map(|event| match event {
                Event::Start(Tag::BlockQuote(Some(parsed))) => Some(AlertKind::from(parsed)),
                _ => None,
            });
            assert_eq!(parsed, Some(kind), "{text:?}");
        }
    }
}
