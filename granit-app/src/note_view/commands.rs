//! The web editor's own shortcuts on top of zorite-editor's formatting
//! keys: insert a link (`Mod-k`), toggle a task checkbox (`Mod-l`) and
//! select the next occurrence (`Mod-d`); and one the web editor did not
//! have, a link to today's daily note (`Mod-Shift-k`). Bold, italic and the rest come with
//! the editor. Also "Copy note" as rich text.

use std::ops::Range;
use std::time::Duration;

use gpui::{Context, EntityInputHandler, Window};
use granit_core::markdown::Markdown;

use super::wiki_links::byte_offset_from_utf16;
use super::{InsertLink, InsertTodayLink, NoteView, SelectNext, ToggleTask};
use crate::external_links;

/// How long the copy button shows its check mark.
const COPIED_FEEDBACK: Duration = Duration::from_millis(1500);

/// One edit of the document: replace `range` with `text`, then put the caret
/// at `caret`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub caret: usize,
}

/// Wrap the selection as a link, like the web editor: plain text becomes a
/// wiki-link, a selected URL a markdown link with the caret in its empty
/// label, and an empty selection inserts `[[]]` with the caret inside. A
/// URL is what [`external_links::is_external_url`] would let the editor
/// open, so a linked URL is always one a click opens.
/// Returns the edit and whether to open link completion.
fn insert_link(text: &str, selection: Range<usize>) -> (Edit, bool) {
    let selected = &text[selection.clone()];
    if selected.is_empty() {
        let edit = Edit {
            caret: selection.start + 2,
            range: selection,
            text: "[[]]".into(),
        };
        return (edit, true);
    }
    let edit = if external_links::is_external_url(selected) {
        Edit {
            text: format!("[]({selected})"),
            caret: selection.start + 1,
            range: selection,
        }
    } else {
        Edit {
            text: format!("[[{selected}]]"),
            caret: selection.end + 4,
            range: selection,
        }
    };
    (edit, false)
}

/// Replace the selection with a wiki-link to the note `slug`, the caret
/// after it.
fn link_to(slug: &str, selection: Range<usize>) -> Edit {
    let text = format!("[[{slug}]]");
    Edit {
        caret: selection.start + text.len(),
        range: selection,
        text,
    }
}

/// Toggle the task checkbox on every line the selection touches, like the
/// web editor: `[ ]` and `[x]` flip, a list item gets `[ ] `, any other line
/// becomes `- [ ] `. What each line becomes is the core's
/// [`Markdown::toggle_task_line`], so the Todos panel lists exactly the lines
/// this makes tasks; here only the edits are joined and the caret kept on
/// its text.
fn toggle_tasks(text: &str, selection: Range<usize>, caret: usize) -> Edit {
    let start = text[..selection.start].rfind('\n').map_or(0, |at| at + 1);
    let end = text[selection.end..]
        .find('\n')
        .map_or(text.len(), |at| selection.end + at);
    let mut out = String::with_capacity(end - start + 8);
    let mut new_caret = caret;
    let mut line_start = start;
    for (ix, line) in text[start..end].split('\n').enumerate() {
        if ix > 0 {
            out.push('\n');
        }
        // Replace `removed` bytes at offset `at` of the line with `insert`.
        let toggle = Markdown::toggle_task_line(line);
        let (at, removed, insert) = (toggle.range.start, toggle.range.len(), toggle.insert);
        out.push_str(&line[..at]);
        out.push_str(insert);
        out.push_str(&line[at + removed..]);
        let edit_at = line_start + at;
        if caret > edit_at || (caret == edit_at && removed == 0) {
            new_caret = (new_caret + insert.len()).saturating_sub(removed);
        }
        line_start += line.len() + 1;
    }
    Edit {
        range: start..end,
        text: out,
        caret: new_caret,
    }
}

/// Whether `c` belongs to a word, for selecting the word at the caret.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word around `offset` (touching it on either side), if there is one.
fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(offset, |(at, _)| at);
    let end = text[offset..]
        .char_indices()
        .find(|(_, c)| !is_word_char(*c))
        .map_or(text.len(), |(at, _)| offset + at);
    (start < end).then_some(start..end)
}

/// What select-next selects, like the web editor's `Mod-d`: with nothing
/// selected the word at the caret, else the next occurrence of the selected
/// text after the selection (matching case), wrapping to the top. `None`
/// when there is no word or no other occurrence.
///
/// The web editor adds the occurrence as another selection; zorite-editor
/// has a single selection, so here the selection moves to it.
pub(super) fn select_next(text: &str, selection: Range<usize>) -> Option<Range<usize>> {
    if selection.is_empty() {
        return word_at(text, selection.start);
    }
    let needle = &text[selection.clone()];
    let start = text[selection.end..]
        .find(needle)
        .map(|at| selection.end + at)
        .or_else(|| text.find(needle).filter(|at| *at != selection.start))?;
    Some(start..start + needle.len())
}

impl NoteView {
    /// The editor's selection as a byte range, and its caret.
    pub(super) fn selection(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, usize)> {
        let editor = self.editor.clone()?;
        editor.update(cx, |editor, cx| {
            let selection = editor.selected_text_range(false, window, cx)?;
            let text = editor.text();
            let range = byte_offset_from_utf16(text, selection.range.start)
                ..byte_offset_from_utf16(text, selection.range.end);
            Some((range, editor.cursor()))
        })
    }

    /// Apply `edit` as one undoable editor step and record it as a user
    /// edit.
    pub(super) fn apply_edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.replace_range(edit.range, &edit.text, cx);
            editor.set_cursor(edit.caret, cx);
        });
        // `replace_range` does not emit `Changed`.
        self.note_edited(window, cx);
        self.mark_broken_links(cx);
        self.request_images(cx);
        if let Some(find) = &mut self.find {
            find.refresh(self.editor.as_ref(), cx);
        }
    }

    /// Select the byte `range` of the editor's text.
    ///
    /// zorite-editor has no selection setter, only `set_cursor`, so this
    /// goes through the input handler: the range is "composed" with its own
    /// text and the given selection, then the composition is ended. The text
    /// and undo history stay as they are; the `Changed` event that sends is
    /// ignored (`selection_echo`).
    pub(super) fn select_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        self.selection_echo = true;
        editor.update(cx, |editor, cx| {
            let text = editor.text();
            let start: usize = text[..range.start].encode_utf16().count();
            let selected = text[range].to_string();
            let len = selected.encode_utf16().count();
            editor.replace_and_mark_text_in_range(
                Some(start..start + len),
                &selected,
                Some(0..len),
                window,
                cx,
            );
            editor.unmark_text(window, cx);
        });
        self.follow_caret(window, cx);
        cx.notify();
    }

    pub(super) fn on_select_next(
        &mut self,
        _: &SelectNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((selection, _)) = self.selection(window, cx) else {
            return;
        };
        let Some(text) = self.text(cx) else {
            return;
        };
        if let Some(next) = select_next(text, selection) {
            self.select_range(next, window, cx);
        }
    }

    /// Whether the copy button shows its check mark.
    pub(super) fn just_copied(&self) -> bool {
        self.copied.is_some()
    }

    /// Put the open document on the clipboard as rich text (HTML rendered
    /// for use outside the app, like the Tauri app's `copy_note_html`), with
    /// the markdown body as the plain-text alternative. Pending edits are
    /// included; the frontmatter is not.
    pub fn copy_as_html(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.text(cx) else {
            return;
        };
        let plain = text.to_string();
        let html = Markdown::new(&plain).render_for_export();
        crate::clipboard::write_html(&html, &plain, cx);
        self.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FEEDBACK).await;
            this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(super) fn on_insert_link(
        &mut self,
        _: &InsertLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((selection, _)) = self.selection(window, cx) else {
            return;
        };
        let Some(text) = self.text(cx) else {
            return;
        };
        let (edit, complete) = insert_link(text, selection);
        self.apply_edit(edit, window, cx);
        if complete {
            self.update_completion(true, window, cx);
        }
    }

    /// Insert `[[YYYY-MM-DD]]` for today in place of the selection. Only
    /// text: the note is created by a click on the link, like any broken
    /// link's, and completion is not opened (the link is already closed).
    pub(super) fn on_insert_today_link(
        &mut self,
        _: &InsertTodayLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((selection, _)) = self.selection(window, cx) else {
            return;
        };
        let edit = link_to(&granit_core::calendar::today_slug(), selection);
        self.apply_edit(edit, window, cx);
    }

    pub(super) fn on_toggle_task(
        &mut self,
        _: &ToggleTask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((selection, caret)) = self.selection(window, cx) else {
            return;
        };
        let Some(text) = self.text(cx) else {
            return;
        };
        let edit = toggle_tasks(text, selection, caret);
        self.apply_edit(edit, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, edit: &Edit) -> String {
        let mut out = text.to_string();
        out.replace_range(edit.range.clone(), &edit.text);
        out
    }

    #[test]
    fn insert_link_wraps_text_urls_and_nothing() {
        let (edit, complete) = insert_link("see Volvo now", 4..9);
        assert_eq!(apply("see Volvo now", &edit), "see [[Volvo]] now");
        assert_eq!(edit.caret, 13);
        assert!(!complete);

        let text = "go https://x.se now";
        let (edit, _) = insert_link(text, 3..15);
        assert_eq!(apply(text, &edit), "go [](https://x.se) now");
        assert_eq!(edit.caret, 4);

        let (edit, complete) = insert_link("ab", 1..1);
        assert_eq!(apply("ab", &edit), "a[[]]b");
        assert_eq!(edit.caret, 3);
        assert!(complete);
    }

    #[test]
    fn link_to_replaces_the_selection_and_puts_the_caret_after() {
        let edit = link_to("2024-02-29", 4..9);
        assert_eq!(apply("see Volvo now", &edit), "see [[2024-02-29]] now");
        assert_eq!(edit.caret, 18);

        let edit = link_to("2024-02-29", 1..1);
        assert_eq!(apply("ab", &edit), "a[[2024-02-29]]b");
        assert_eq!(edit.caret, 15);
    }

    #[test]
    fn insert_link_treats_only_openable_urls_as_urls() {
        let text = "HTTPS://x.se";
        let (edit, _) = insert_link(text, 0..text.len());
        assert_eq!(apply(text, &edit), "[](HTTPS://x.se)");

        // A click would not open it, so it is not linked as a URL.
        let text = "file:///etc/passwd";
        let (edit, _) = insert_link(text, 0..text.len());
        assert_eq!(apply(text, &edit), "[[file:///etc/passwd]]");
    }

    #[test]
    fn toggle_tasks_flips_adds_and_converts() {
        let cases = [
            ("- [ ] open", "- [x] open"),
            ("- [x] done", "- [ ] done"),
            ("  * [X] Done", "  * [ ] Done"),
            ("- item", "- [ ] item"),
            ("1. first", "1. [ ] first"),
            ("plain", "- [ ] plain"),
            ("  indented", "  - [ ] indented"),
            ("", "- [ ] "),
            ("- [ ]", "- [x]"),
        ];
        for (line, want) in cases {
            let edit = toggle_tasks(line, 0..0, 0);
            assert_eq!(apply(line, &edit), want, "{line:?}");
        }
    }

    #[test]
    fn toggle_tasks_covers_the_selected_lines_and_keeps_the_caret() {
        let text = "a\n- b\n- [x] c\nd";
        let edit = toggle_tasks(text, 3..10, 10);
        assert_eq!(apply(text, &edit), "a\n- [ ] b\n- [ ] c\nd");
        assert_eq!(edit.range, 2..13);

        // The caret after the inserted prefix moves with its text.
        let text = "word";
        let edit = toggle_tasks(text, 2..2, 2);
        assert_eq!(edit.caret, 8);
        assert_eq!(&apply(text, &edit)[edit.caret..], "rd");
        // A flipped box keeps the caret.
        let text = "- [ ] x";
        assert_eq!(toggle_tasks(text, 7..7, 7).caret, 7);
    }
}
