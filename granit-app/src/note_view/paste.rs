//! Pasting an image from the clipboard into a note.
//!
//! zorite-editor pastes text itself and passes its `Paste` action on when the
//! clipboard holds none, so the note view handles it on its root, in the
//! `NoteView` key context: an image on the clipboard ([`clipboard::image_source`];
//! the `arboard` fallback read off the UI thread) is encoded off the UI thread
//! too ([`clipboard::encode_for_saving`]), saved by
//! the core into the cave's images folder or beside the note
//! ([`cave_ops::save_image`]), and its link inserted on a line of its own at
//! the caret ([`NoteView::insert_image_links`], one undo step). A failure
//! shows as the header's error and inserts nothing. Only notes take a pasted
//! image; a template, skill or task refuses it with the header's error.

use std::ops::Range;

use gpui::{AppContext as _, Context, Focusable as _, Window};
use log::warn;

use super::commands::Edit;
use super::save::DocKind;
use super::{Note, NoteView};
use crate::cave_ops;
use crate::clipboard;
use crate::host::Host;

/// Shown when an image is pasted into a template, skill or task.
pub(super) const NOT_A_NOTE: &str = "Images can be pasted into notes only";

/// What reading the clipboard off the UI thread found.
enum Pasted {
    /// No image: nothing happens.
    Nothing,
    /// An image, but the open document is not a note.
    NotANote,
    /// The image as the bytes and extension to save, or why not.
    Encoded(Result<(Vec<u8>, &'static str), String>),
}

/// The edit that puts `lines` (each a whole line, such as `![](a.png)`) in
/// place of `selection`, each on a line of its own with a blank line around
/// it, since the editor draws only a line that holds nothing but an image as
/// the image: a blank line is added before and after where the text there
/// does not already end or start a paragraph, and between the lines. The
/// caret goes to the start of the line after the last one.
pub(super) fn block_lines(text: &str, selection: Range<usize>, lines: &[String]) -> Edit {
    let before = &text[..selection.start];
    let after = &text[selection.end..];
    // A line break is `\n` or `\r\n` (a CRLF note), so a blank line is two
    // of either.
    let prefix = if before.is_empty() || before.ends_with("\n\n") || before.ends_with("\n\r\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let first_break = if after.starts_with("\r\n") {
        2
    } else if after.starts_with('\n') {
        1
    } else {
        0
    };
    let blank_after = first_break > 0 && {
        let rest = &after[first_break..];
        rest.starts_with('\n') || rest.starts_with("\r\n")
    };
    let suffix = if blank_after {
        ""
    } else if after.is_empty() || first_break > 0 {
        // The end of the note, or one line break before what follows: one
        // more ends the last line (and makes the blank line).
        "\n"
    } else {
        "\n\n"
    };
    let block = lines.join("\n\n");
    let inserted = format!("{prefix}{block}{suffix}");
    // The caret goes past the line break that ends the last line: the
    // suffix's first, or the text's own when nothing was added.
    let line_end = if suffix.is_empty() { first_break } else { 1 };
    Edit {
        caret: selection.start + prefix.len() + block.len() + line_end,
        range: selection,
        text: inserted,
    }
}

impl NoteView {
    /// The editor's `Paste` action, passed on because the clipboard holds no
    /// text: paste the clipboard's image, if it holds one.
    pub(super) fn on_paste(
        &mut self,
        _: &zorite_editor::Paste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked.is_some() || self.review.is_some() {
            return;
        }
        // Only a paste into the editor, not one passed on by the header's or
        // the find bar's inputs.
        let in_editor = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window));
        if !in_editor {
            return;
        }
        let Note::Loaded(loaded) = &self.note else {
            return;
        };
        let is_note = loaded.session.kind() == DocKind::Note;
        let Some(source) = clipboard::image_source(cx) else {
            return;
        };
        let generation = self.load_generation;
        // The `arboard` read and the conversion of a large image take a
        // while; the window stays free.
        let reading = cx.background_spawn(async move {
            let Some(image) = source.read() else {
                return Pasted::Nothing;
            };
            if !is_note {
                return Pasted::NotANote;
            }
            Pasted::Encoded(clipboard::encode_for_saving(image))
        });
        cx.spawn_in(window, async move |this, cx| {
            let pasted = reading.await;
            this.update_in(cx, |this, window, cx| {
                this.finish_image_paste(generation, pasted, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Save the encoded image for the open note and insert its link, unless
    /// another document was opened meanwhile (then nothing is saved).
    fn finish_image_paste(
        &mut self,
        generation: u64,
        pasted: Pasted,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.load_generation != generation || self.locked.is_some() {
            return;
        }
        let encoded = match pasted {
            Pasted::Nothing => return,
            Pasted::NotANote => {
                self.show_header_error(NOT_A_NOTE.into(), cx);
                return;
            }
            Pasted::Encoded(encoded) => encoded,
        };
        let Note::Loaded(loaded) = &self.note else {
            return;
        };
        // The open note, under its name now (it may have been renamed).
        let slug = loaded.session.slug().to_string();
        let cave = loaded.cave.clone();
        let saved = encoded.and_then(|(bytes, extension)| {
            if self.review.is_some() {
                return Err("the agent's changes to the note are being reviewed".into());
            }
            if Host::cave_path(cx).as_ref() != Some(&cave) {
                return Err("the note's cave is no longer open".into());
            }
            cave_ops::save_image(&slug, &bytes, extension, cx).map_err(|err| err.to_string())
        });
        match saved {
            Ok(saved) => {
                self.clear_header_error(cx);
                self.insert_image_links(&[saved.link], window, cx);
            }
            Err(err) => {
                warn!("Could not paste an image into {slug}: {err}");
                self.show_header_error(format!("Could not paste the image: {err}").into(), cx);
            }
        }
    }

    /// Insert `![](link)` for each of `links` (as a [`cave_ops::save_image`]
    /// result gives them) in place of the selection, each on a line of its
    /// own ([`block_lines`]), as one undo step, and load the images.
    pub(super) fn insert_image_links(
        &mut self,
        links: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Note::Loaded(loaded) = &self.note else {
            return;
        };
        // A file of that name that failed to load before is read again.
        for link in links {
            if let Some(path) = loaded.images.resolve(link) {
                self.image_cache.forget(&path);
            }
        }
        let Some((selection, _)) = self.selection(window, cx) else {
            return;
        };
        let Some(text) = self.text(cx) else {
            return;
        };
        let lines: Vec<String> = links.iter().map(|link| format!("![]({link})")).collect();
        let edit = block_lines(text, selection, &lines);
        self.apply_edit(edit, window, cx);
        // A presented note's slides show the picture too.
        self.schedule_present_push(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, selection: Range<usize>, lines: &[&str]) -> (String, usize) {
        let lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
        let edit = block_lines(text, selection, &lines);
        let mut out = text.to_string();
        out.replace_range(edit.range.clone(), &edit.text);
        (out, edit.caret)
    }

    #[test]
    fn an_image_line_gets_blank_lines_where_it_needs_them() {
        let img = ["![](a.png)"];
        // An empty note.
        assert_eq!(apply("", 0..0, &img), ("![](a.png)\n".into(), 11));
        // At the end of a line that ends the note.
        assert_eq!(
            apply("Text", 4..4, &img),
            ("Text\n\n![](a.png)\n".into(), 17)
        );
        // In the middle of a line: split around it.
        let (text, caret) = apply("foobar", 3..3, &img);
        assert_eq!(text, "foo\n\n![](a.png)\n\nbar");
        assert_eq!(&text[caret..], "\nbar");
        // On an empty line between paragraphs: nothing to add.
        let (text, caret) = apply("a\n\n\n\nb", 3..3, &img);
        assert_eq!(text, "a\n\n![](a.png)\n\nb");
        assert_eq!(&text[caret..], "\nb");
        // At the start of a line with text after it.
        let (text, _) = apply("a\nb", 2..2, &img);
        assert_eq!(text, "a\n\n![](a.png)\n\nb");
        // At the end of a line followed by another.
        let (text, _) = apply("a\nb", 1..1, &img);
        assert_eq!(text, "a\n\n![](a.png)\n\nb");
        // At the start of the note.
        let (text, caret) = apply("b", 0..0, &img);
        assert_eq!(text, "![](a.png)\n\nb");
        assert_eq!(caret, 11);
    }

    #[test]
    fn crlf_blank_lines_count_as_blank_lines() {
        let img = ["![](a.png)"];
        // On the empty line between two CRLF paragraphs: nothing to add.
        let text = "a\r\n\r\n\r\n\r\nb";
        let (out, caret) = apply(text, 5..5, &img);
        assert_eq!(out, "a\r\n\r\n![](a.png)\r\n\r\nb");
        assert_eq!(&out[caret..], "\r\nb");
        // At the end of a CRLF line followed by another: one line break more.
        let (out, caret) = apply("a\r\nb", 1..1, &img);
        assert_eq!(out, "a\n\n![](a.png)\n\r\nb");
        assert_eq!(&out[caret..], "\r\nb");
        // At the start of a line after a CRLF blank line.
        let (out, _) = apply("a\r\n\r\nb", 5..5, &img);
        assert_eq!(out, "a\r\n\r\n![](a.png)\n\nb");
    }

    #[test]
    fn the_selection_is_replaced_and_several_lines_are_one_block() {
        let (text, caret) = apply("keep DROP keep", 5..9, &["![](a.png)", "![](b.png)"]);
        assert_eq!(text, "keep \n\n![](a.png)\n\n![](b.png)\n\n keep");
        assert_eq!(&text[..caret], "keep \n\n![](a.png)\n\n![](b.png)\n");
    }
}
