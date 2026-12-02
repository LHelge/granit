---
id: duj.v3
title: Put note view and chat helpers on the types that own them and remove their duplicates
status: done
priority: P3
created: "2026-12-02T20:19:57.892042448Z"
updated: "2026-12-02T23:39:23.776775765Z"
tags:
  - editor
  - frontend
depends_on:
  - duj.ca
  - duj.w5
  - duj.g3
attempts: 1
---

## Summary
Rule slips in `granit-app/src/note_view/` and `granit-app/src/chat/` that are not errors or parsers (those have their own tasks).

## Acceptance Criteria
- [ ] **`DocRef`** (`note_view/mod.rs:1351,1364,1385,1399`): `doc_dir`, `load_doc`, `read_body`, `write_snapshot`, free functions that each match on `DocKind`, become `DocRef::dir`, `DocRef::load`, `DocRef::read_body`, `SaveSnapshot::write`; one `NoteSession::doc(&self) -> DocRef` replaces the pair rebuilt by hand at `mod.rs:531,717,787` and `header.rs:188`.
- [ ] `LineKind::sign(self)` (`review.rs:725`) and `DocKind::badge(self)` (from `header.rs:71` `breadcrumb`) are methods.
- [ ] **Find bar** (`find.rs:75-76,269-270,288-289,333-334`): the four copies of "clone matches and active, `set_search`" become `FindBar::show(&self, editor, cx)`; `replace_all_edit` (`:43`) becomes a `FindBar` method.
- [ ] **Chat**: `chat/transcript.rs:258` `escape_markdown` and `chat/wiki_links.rs:121` `escape_punctuation` have identical bodies: keep one; the longest-backtick-run computation (`transcript.rs:247`, `thought.rs:59`) is one function.
- [ ] `chat/tasks.rs:45` `parse_command(&str) -> Option<Command>` becomes `impl FromStr for Command` (callers at `chat/mod.rs:835,852,2053`); `parse_task_invocation`'s anonymous `(String, String)`, which travels through `send_message` and `run_task` (`chat/mod.rs:894-903`), becomes a `TaskInvocation { name, input }` with `TaskInvocation::parse(raw, tasks)`.
- [ ] **Caches** (`note_view/mod.rs:1031-1088`, `images.rs:137,150`, `diagrams.rs:119,136`): both expose a three-step protocol their docs spell out (`request` marks loading, the caller spawns the work, the caller calls `finish`), driven by two near-identical orchestrations. Either the cache owns the round trip (`load_missing(…, on_ready)`), or, in the spirit of the typestate rule, `request` returns a ticket that is the only way to `finish`, so a result cannot be filed for something never requested. Pick the one that reads plainly; lower confidence than the rest, so leave it with a note in the commit body if neither does.
- [ ] `chat/model_picker.rs:40,202,265`: `ModelRows` is `pub` only so the panel can subscribe to the list and must call `sync()` on every render: `ModelPicker::new` takes the confirm/cancel handler and subscribes itself; `ModelRows` is private.
- [ ] `note_view/style.rs:42` `editor_font`, a one-line pass-through to `theme::resolve_font`, either goes or takes over reading `reading_font` from the config, which each caller does by hand (`mod.rs:1208`, `header.rs:894`, `review.rs:644`).
- [ ] `chat/transcript.rs:8`: the `//!` links to `super::SURFACES`, which does not exist (`USER_SURFACE`, `TOOL_SURFACE`, `ERROR_SURFACE`).
- [ ] No behaviour change: `note_view/tests.rs`, `note_view/tests/`, and the chat tests pass.
- [ ] Docs: `architecture/app-note-view.md`, `architecture/app-chat.md`.

## Implementation Notes
- GPUI: the model picker change moves a subscription; follow how other entities in `chat/` own theirs and be explicit in the commit body.