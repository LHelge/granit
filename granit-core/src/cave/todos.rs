use super::helpers::validate_name;
use super::{Cave, CaveError};
use crate::markdown::{Markdown, TaskLine};
use granit_types::{TodoItem, TodoList};

/// The todos of a note's raw file: (1-based file line, checked, stripped
/// text), as [`Cave::list_todos`] reports them.
///
/// A todo is a line pulldown-cmark parses a task checkbox on
/// ([`Markdown::checkbox_source_lines`]), so a checkbox in a code block or
/// in frontmatter is none, that reads as a task line ([`TaskLine`]) on its
/// own (a task inside a blockquote is not listed).
fn note_todos(raw: &str) -> Vec<(usize, bool, String)> {
    let mut task_lines = Markdown::new(raw).checkbox_source_lines();
    task_lines.dedup();
    let lines: Vec<&str> = raw.lines().collect();
    task_lines
        .into_iter()
        .filter_map(|line| {
            let task = TaskLine::parse(lines.get(line.checked_sub(1)?)?)?;
            Some((line, task.checked, Markdown::body_only(task.text).strip()))
        })
        .collect()
}

impl Cave {
    /// Find a listed todo again in its note, which may have changed since it
    /// was listed (an edit saved in between moves lines): the 1-based file
    /// `line` if that is still the todo with this `text` and state, else the
    /// nearest such todo in the note. [`CaveError::InvalidTodoLine`] when the
    /// note no longer has it.
    pub fn locate_todo(
        &self,
        slug: &str,
        line: usize,
        text: &str,
        checked: bool,
    ) -> Result<usize, CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .notes
            .get(slug)
            .ok_or_else(|| CaveError::NotFound(slug.to_string()))?;
        let raw = std::fs::read_to_string(abs_path)?;
        note_todos(&raw)
            .into_iter()
            .filter(|(_, state, todo)| *state == checked && todo == text)
            .map(|(found, _, _)| found)
            .min_by_key(|found| found.abs_diff(line))
            .ok_or(CaveError::InvalidTodoLine(line))
    }

    /// The 0-based body line (the text the editor shows, without
    /// frontmatter) of the 1-based file `line` that [`Cave::list_todos`]
    /// reports, for opening a todo where it is. Lines inside the frontmatter
    /// map to the first body line.
    pub fn todo_body_line(&self, slug: &str, line: usize) -> Result<usize, CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .notes
            .get(slug)
            .ok_or_else(|| CaveError::NotFound(slug.to_string()))?;
        let raw = std::fs::read_to_string(abs_path)?;
        let body = Markdown::new(&raw).body();
        let frontmatter_lines = raw[..raw.len() - body.len()].matches('\n').count();
        Ok(line.saturating_sub(1).saturating_sub(frontmatter_lines))
    }

    /// Collect all todo items (`- [ ]` / `- [x]`) across every note in the cave.
    ///
    /// Line numbers count over the whole file, frontmatter included, so they
    /// can be passed to [`Cave::toggle_todo`]. A todo is a task-list item of
    /// any list marker (`-`, `*`, `+`, `1.`, `1)`) at any nesting; a
    /// checkbox inside a code block or the frontmatter is not one.
    ///
    /// Results are split into two sorted lists: incomplete and completed,
    /// each sorted alphabetically by slug then by line number.
    pub fn list_todos(&self) -> Result<TodoList, CaveError> {
        let mut incomplete: Vec<TodoItem> = Vec::new();
        let mut completed: Vec<TodoItem> = Vec::new();

        for (slug, abs_path) in &self.notes {
            let raw = std::fs::read_to_string(abs_path)?;
            let rel = self.relative_path(abs_path);
            let rel_str = rel
                .components()
                .filter_map(|c| {
                    if let std::path::Component::Normal(s) = c {
                        Some(s.to_string_lossy().into_owned())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("/");

            for (line, checked, text) in note_todos(&raw) {
                let item = TodoItem {
                    slug: slug.clone(),
                    relative_path: rel_str.clone(),
                    line,
                    text,
                };
                if checked {
                    completed.push(item);
                } else {
                    incomplete.push(item);
                }
            }
        }

        incomplete.sort_by(|a, b| a.slug.cmp(&b.slug).then(a.line.cmp(&b.line)));
        completed.sort_by(|a, b| a.slug.cmp(&b.slug).then(a.line.cmp(&b.line)));
        Ok(TodoList {
            incomplete,
            completed,
        })
    }

    /// Toggle the todo on a specific line (1-based, counted like
    /// [`Cave::list_todos`]) in a note: `[ ]` → `[x]`, `[x]`/`[X]` → `[ ]`.
    /// Only the state character changes; the rest of the line and its line
    /// ending are kept.
    ///
    /// [`CaveError::InvalidTodoLine`] when the line is not a todo the list
    /// would show, such as a checkbox inside a code block.
    pub fn toggle_todo(&self, slug: &str, line: usize) -> Result<(), CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .notes
            .get(slug)
            .ok_or_else(|| CaveError::NotFound(slug.to_string()))?;

        let raw = std::fs::read_to_string(abs_path)?;
        // Line numbers count over the whole file, like `str::lines`; only
        // body lines can be toggled.
        let line_start: usize = raw
            .split_inclusive('\n')
            .take(line.saturating_sub(1))
            .map(str::len)
            .sum();
        let markdown = Markdown::new(&raw);
        let body = markdown.body();
        let body_start = raw.len() - body.len();
        if line == 0
            || line_start >= raw.len()
            || line_start < body_start
            || !markdown.checkbox_source_lines().contains(&line)
        {
            return Err(CaveError::InvalidTodoLine(line));
        }

        let rest_of_file = &raw[line_start..];
        let target_len = rest_of_file.find('\n').unwrap_or(rest_of_file.len());
        let target = rest_of_file[..target_len].trim_end_matches('\r');
        let Some(task) = TaskLine::parse(target) else {
            return Err(CaveError::InvalidTodoLine(line));
        };
        let new_state = if task.checked { " " } else { "x" };

        // Replace the state character in the body.
        let at = line_start - body_start + task.state;
        let new_body = format!("{}{new_state}{}", &body[..at], &body[at + 1..]);
        let updated = markdown.rebuild(&new_body, None, None, None, None);
        super::helpers::write_atomic(abs_path, updated)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::cave::{Cave, CaveError};

    fn cave_with(content: &str) -> (tempfile::TempDir, Cave) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), content).unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, cave)
    }

    // ── code blocks and frontmatter ────────────────────────────────

    #[test]
    fn list_todos_skips_checkboxes_in_code_blocks_and_frontmatter() {
        let (_dir, cave) = cave_with(
            "---\nnote: |\n  - [ ] in frontmatter\n---\n\
             ```\n- [ ] in a fence\n```\n\n\
             Paragraph.\n\n    - [ ] indented code\n\n\
             - [ ] real\n",
        );
        let todos = cave.list_todos().unwrap();
        let texts: Vec<_> = todos.incomplete.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["real"]);
        assert_eq!(todos.incomplete[0].line, 13);
        assert!(todos.completed.is_empty());
    }

    #[test]
    fn toggle_todo_refuses_a_checkbox_in_a_code_block() {
        let (dir, cave) = cave_with("```\n- [ ] example\n```\n- [ ] real\n");
        assert!(matches!(
            cave.toggle_todo("note", 2),
            Err(CaveError::InvalidTodoLine(2))
        ));
        cave.toggle_todo("note", 4).unwrap();
        let saved = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert_eq!(saved, "```\n- [ ] example\n```\n- [x] real\n");
    }

    #[test]
    fn list_and_toggle_nested_ordered_and_crlf_todos() {
        let (dir, cave) = cave_with("1. [ ] first\r\n   - [x] nested\r\n2. [X] second\r\n");
        let todos = cave.list_todos().unwrap();
        let lines = |items: &[granit_types::TodoItem]| -> Vec<(usize, String)> {
            items.iter().map(|t| (t.line, t.text.clone())).collect()
        };
        assert_eq!(lines(&todos.incomplete), [(1, "first".to_string())]);
        assert_eq!(
            lines(&todos.completed),
            [(2, "nested".to_string()), (3, "second".to_string())]
        );

        cave.toggle_todo("note", 2).unwrap();
        let saved = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert_eq!(
            saved,
            "1. [ ] first\r\n   - [ ] nested\r\n2. [X] second\r\n"
        );
    }

    #[test]
    fn toggle_todo_keeps_the_spacing_of_the_line() {
        let (dir, cave) = cave_with("-  [ ]  two spaces\n- [x]\n");
        cave.toggle_todo("note", 1).unwrap();
        cave.toggle_todo("note", 2).unwrap();
        let saved = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert_eq!(saved, "-  [x]  two spaces\n- [ ]\n");
    }

    #[test]
    fn test_toggle_todo_keeps_line_endings_and_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        let raw = "---\r\n# kept\r\ntags: [a, b]\r\n---\r\n- [ ] one\r\n- [ ] two\r\n";
        std::fs::write(dir.path().join("note.md"), raw).unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.toggle_todo("note", 6).unwrap();
        let saved = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        // The frontmatter is kept and gains only `modified_at`, in CRLF.
        assert!(
            saved.starts_with("---\r\n# kept\r\ntags: [a, b]\r\nmodified_at: \""),
            "{saved:?}"
        );
        assert!(
            saved.ends_with("\"\r\n---\r\n- [ ] one\r\n- [x] two\r\n"),
            "{saved:?}"
        );

        // Frontmatter lines are not toggleable.
        assert!(matches!(
            cave.toggle_todo("note", 3),
            Err(CaveError::InvalidTodoLine(3))
        ));
    }

    #[test]
    fn test_list_todos_finds_checkboxes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("note.md"),
            "- [ ] unchecked\n- [x] checked\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert_eq!(todos.incomplete.len() + todos.completed.len(), 2);
        assert_eq!(todos.incomplete.len(), 1);
        assert_eq!(todos.completed.len(), 1);
    }

    #[test]
    fn test_list_todos_empty_cave() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "# No todos here\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert!(todos.incomplete.is_empty() && todos.completed.is_empty());
    }

    #[test]
    fn test_list_todos_multiple_markers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [ ] a\n* [x] b\n+ [ ] c\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert_eq!(todos.incomplete.len() + todos.completed.len(), 3);
        assert_eq!(todos.incomplete.len(), 2);
        assert_eq!(todos.completed.len(), 1);
    }

    #[test]
    fn test_list_todos_uppercase_x() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [X] done\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert_eq!(todos.completed.len(), 1);
        assert!(todos.incomplete.is_empty());
        assert_eq!(todos.completed[0].text, "done");
    }

    #[test]
    fn test_list_todos_line_numbers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("note.md"),
            "# Title\nSome text\n- [ ] item at line 3\n\n- [x] item at line 5\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert_eq!(todos.incomplete.len(), 1);
        assert_eq!(todos.completed.len(), 1);
        assert_eq!(todos.incomplete[0].line, 3);
        assert_eq!(todos.completed[0].line, 5);
    }

    #[test]
    fn test_list_todos_strips_markdown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("note.md"),
            "- [ ] **bold** and *italic*\n- [x] a `code` [link](http://example.com)\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert_eq!(todos.incomplete[0].text, "bold and italic");
        assert_eq!(todos.completed[0].text, "a code link");
    }

    #[test]
    fn test_list_todos_strips_wikilinks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("note.md"),
            "- [ ] see [[other-note]] for details\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let todos = cave.list_todos().unwrap();
        assert_eq!(todos.incomplete[0].text, "see other-note for details");
    }

    // ── toggle_todo ────────────────────────────────────────────────

    #[test]
    fn test_toggle_todo_unchecked_to_checked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [ ] task\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.toggle_todo("note", 1).unwrap();

        let content = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert!(content.contains("[x]"));
    }

    #[test]
    fn test_toggle_todo_checked_to_unchecked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [x] done\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.toggle_todo("note", 1).unwrap();

        let content = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert!(content.contains("[ ]"));
    }

    #[test]
    fn test_toggle_todo_uppercase_x() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [X] DONE\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.toggle_todo("note", 1).unwrap();

        let content = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert!(content.contains("[ ]"));
    }

    #[test]
    fn test_toggle_todo_invalid_line_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "no checkboxes\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.toggle_todo("note", 1).unwrap_err();
        assert!(matches!(err, CaveError::InvalidTodoLine(1)));
    }

    #[test]
    fn test_toggle_todo_out_of_bounds_line() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [ ] only line\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.toggle_todo("note", 999).unwrap_err();
        assert!(matches!(err, CaveError::InvalidTodoLine(999)));
    }

    // ── locate_todo / todo_body_line ───────────────────────────────

    #[test]
    fn test_locate_todo_follows_a_moved_line() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "- [ ] a\n- [ ] b\n- [x] b\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(cave.locate_todo("note", 2, "b", false).unwrap(), 2);
        // Two lines were inserted above it since it was listed.
        std::fs::write(
            dir.path().join("note.md"),
            "new\n\n- [ ] a\n- [ ] b\n- [x] b\n",
        )
        .unwrap();
        assert_eq!(cave.locate_todo("note", 2, "b", false).unwrap(), 4);
        assert_eq!(cave.locate_todo("note", 3, "b", true).unwrap(), 5);
        assert!(matches!(
            cave.locate_todo("note", 2, "gone", false),
            Err(CaveError::InvalidTodoLine(2))
        ));
    }

    #[test]
    fn test_todo_body_line_skips_the_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("note.md"),
            "---\ntags: [a]\n---\n# T\n- [ ] x\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("plain.md"), "# T\n- [ ] x\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(cave.todo_body_line("note", 5).unwrap(), 1);
        assert_eq!(cave.todo_body_line("plain", 2).unwrap(), 1);
    }
}
