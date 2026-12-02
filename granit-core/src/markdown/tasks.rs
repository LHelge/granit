//! The task-line grammar: what one line of markdown must look like to be a
//! task (`- [ ] text`, `1. [x] text`), shared by the todo list
//! (`cave/todos.rs`) and the editor's task toggle.
//!
//! It follows pulldown-cmark's task lists, for a line read on its own:
//! indentation, a bullet (`-`, `*`, `+`) or an ordered marker of one to nine
//! digits and `.` or `)`, one to four spaces or tabs (from five on, the item's
//! text starts after the first, as in CommonMark), then `[ ]`, `[x]` or `[X]`
//! followed by whitespace or the end of the line. A tab counts as one space,
//! where pulldown-cmark expands it to the next tab stop.
//!
//! A line does not know its context: inside a fenced or indented code block,
//! or in frontmatter, a line of this shape is no task. The todo list therefore
//! keeps only the lines [`Markdown::checkbox_source_lines`] reports, and reads
//! each one with this grammar.

use std::ops::Range;

use super::Markdown;

/// A line that is a task: where its checkbox state is, the state, and its
/// text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskLine<'a> {
    /// Byte offset in the line of the state character between the brackets.
    pub(crate) state: usize,
    pub(crate) checked: bool,
    /// The task's text after the checkbox (unstripped markdown).
    pub(crate) text: &'a str,
}

impl<'a> TaskLine<'a> {
    /// Read `line` (without its line ending) as a task, if it is one.
    pub(crate) fn parse(line: &'a str) -> Option<Self> {
        let content = list_item_content(line)?;
        let after = &line[content..];
        let bytes = after.as_bytes();
        let checked = match bytes.get(1) {
            Some(b' ' | b'\t') => false,
            Some(b'x' | b'X') => true,
            _ => return None,
        };
        let closes = bytes.first() == Some(&b'[') && bytes.get(2) == Some(&b']');
        let then_space = bytes.get(3).is_none_or(u8::is_ascii_whitespace);
        if !(closes && then_space) {
            return None;
        }
        let rest = &after[3..];
        Some(Self {
            state: content + 1,
            checked,
            text: rest.strip_prefix([' ', '\t']).unwrap_or(rest),
        })
    }
}

/// The byte offset in `line` where a list item's content starts, after the
/// indentation, the marker and the spaces that follow it; `None` when the
/// line is no list item.
fn list_item_content(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let marker = if rest.starts_with(['-', '*', '+']) {
        1
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&digits) || !rest[digits..].starts_with(['.', ')']) {
            return None;
        }
        digits + 1
    };
    let after_marker = &rest[marker..];
    let spaces = after_marker
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let spaces = match spaces {
        0 => return None,
        1..=4 => spaces,
        // Five or more: the content is indented code, starting after one.
        _ => 1,
    };
    Some(indent + marker + spaces)
}

/// The edit that toggles the task on one line: replace `range` of the line
/// with `insert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskToggle {
    /// Bytes of the line to replace (empty for an insertion).
    pub range: Range<usize>,
    pub insert: &'static str,
}

impl Markdown<'_> {
    /// What the editor's task toggle does to `line` (without its line
    /// ending): a task's `[ ]` and `[x]` flip, a list item gets `[ ] ` after
    /// its marker, any other line becomes `- [ ] `. The result is always a
    /// line the todo list reads as a task, or no longer one when it was.
    ///
    /// Associated rather than a method: it reads one line of the editor's
    /// text, not a document.
    pub fn toggle_task_line(line: &str) -> TaskToggle {
        if let Some(task) = TaskLine::parse(line) {
            return TaskToggle {
                range: task.state..task.state + 1,
                insert: if task.checked { " " } else { "x" },
            };
        }
        match list_item_content(line) {
            Some(content) => TaskToggle {
                range: content..content,
                insert: "[ ] ",
            },
            None => {
                let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
                TaskToggle {
                    range: indent..indent,
                    insert: "- [ ] ",
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toggled(line: &str) -> String {
        let toggle = Markdown::toggle_task_line(line);
        let mut out = line.to_string();
        out.replace_range(toggle.range, toggle.insert);
        out
    }

    /// Whether pulldown-cmark finds a task on `line`, read as a document of
    /// its own.
    fn renderer_sees_a_task(line: &str) -> bool {
        Markdown::new(&format!("{line}\n")).checkbox_source_lines() == [1]
    }

    #[test]
    fn parse_reads_markers_state_and_text() {
        for (line, checked, text) in [
            ("- [ ] task", false, "task"),
            ("* [x] task", true, "task"),
            ("+ [X] task", true, "task"),
            ("1. [ ] task", false, "task"),
            ("12) [x] task", true, "task"),
            ("  - [ ] nested", false, "nested"),
            ("-   [ ] spaced", false, "spaced"),
            ("- [ ]", false, ""),
        ] {
            let task = TaskLine::parse(line).unwrap();
            assert_eq!(task.checked, checked, "{line}");
            assert_eq!(task.text, text, "{line}");
            let state = if checked { ["x", "X"] } else { [" ", " "] };
            assert!(state.contains(&&line[task.state..task.state + 1]), "{line}");
        }
    }

    #[test]
    fn parse_refuses_lines_that_are_no_task() {
        for line in [
            "",
            "plain text",
            "- regular list item",
            "1.[ ] no space after marker",
            "1234567890. [ ] too many digits",
            "- [x]task",
            "- [y] other state",
            "-     [ ] five spaces make indented code",
            "[ ] no marker",
        ] {
            assert!(TaskLine::parse(line).is_none(), "{line:?}");
        }
    }

    #[test]
    fn toggle_flips_adds_and_converts() {
        for (line, want) in [
            ("- [ ] open", "- [x] open"),
            ("- [x] done", "- [ ] done"),
            ("  * [X] Done", "  * [ ] Done"),
            ("- item", "- [ ] item"),
            ("1. first", "1. [ ] first"),
            ("plain", "- [ ] plain"),
            ("  indented", "  - [ ] indented"),
            ("", "- [ ] "),
            ("- [ ]", "- [x]"),
            ("-", "- [ ] -"),
            ("1234567890. x", "- [ ] 1234567890. x"),
            ("-     code", "- [ ]     code"),
        ] {
            assert_eq!(toggled(line), want, "{line:?}");
        }
    }

    /// The editor's toggle and the todo list agree on every line, including
    /// those the two grammars used to disagree on (a box at the end of the
    /// line, an over-long ordered marker, several spaces after the marker).
    #[test]
    fn grammar_agrees_with_the_renderer() {
        for line in [
            "- [ ] task",
            "* [x] task",
            "+ [X] task",
            "1. [ ] ordered",
            "123456789) [x] nine digits",
            "1234567890. [ ] ten digits",
            "- [ ]",
            "- [x]",
            "-  [ ] two spaces",
            "-    [ ] four spaces",
            "-     [ ] five spaces",
            "- [x]task",
            "- [\t] tab inside",
            "- item",
            "plain",
            "",
            "-",
        ] {
            let is_task = TaskLine::parse(line).is_some();
            assert_eq!(is_task, renderer_sees_a_task(line), "{line:?}");
            // Toggling a task leaves a task; toggling anything else makes one.
            let after = toggled(line);
            assert!(TaskLine::parse(&after).is_some(), "{line:?} -> {after:?}");
            assert!(renderer_sees_a_task(&after), "{line:?} -> {after:?}");
        }
    }
}
