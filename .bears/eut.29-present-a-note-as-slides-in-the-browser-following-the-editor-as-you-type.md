---
id: eut.29
title: Present a note as slides in the browser, following the editor as you type
status: done
priority: P1
created: "2026-12-01T17:04:12.102800179Z"
updated: "2026-12-01T17:29:32.708583675Z"
tags:
  - frontend
depends_on:
  - eut.m5
attempts: 1
---

## Summary

The app side of presentations: a Present button and key in the note view that start the core's presentation server on first use, open the note's slides in the system browser, and push the editor's text to the server while the note is edited, so the slides follow without waiting for a save.

## Acceptance Criteria

- [ ] A new app module `present_ops.rs` is the only place that touches the core's `PresentationServer`: `present(slug)` (starts the server lazily on the tokio runtime of `runtime.rs`, returns the URL), `update(slug, text)`, `close_all()`; `HostOptions::default()` in tests never opens a browser (the URL is still returned so tests can check it)
- [ ] The note top bar has a Present button (notes only, not templates, skills or tasks; disabled while the review is shown) and an action `PresentNote` with a doc comment and a per-OS key constant (suggest `cmd-shift-p` / `ctrl-shift-p`, after checking it is free in `workspace::bind_keys`, `note_view::bind_keys` and zorite-editor's bindings); the shortcuts dialog lists it by itself
- [ ] Presenting opens the URL with GPUI's `cx.open_url`; presenting the same note again opens the same deck
- [ ] While a note is presented, every editor change is pushed after a short debounce (about 150 ms) with the body as the editor shows it (pending edits included, no frontmatter); notes that are not presented cost nothing
- [ ] Opening another cave and an in-place restore close every deck (`close_all` beside `ChatPanel::stop_reply` in the workspace's `before_install` hook / `restore_backup`); a presented note that is renamed or removed closes its deck
- [ ] Tests (`#[gpui::test]`): the button and key present the open note; an edit reaches the server after the debounce (advance the clock); a cave switch closes the deck
- [ ] Docs: a new wiki page `docs/content/wiki/presentations.md` (how to present, slides split on `---`, keys in the browser incl. `f` for fullscreen, speaker notes in HTML comments, templates in `.granit/presentations/` and the `presentation` field, the DOM contract for template authors from the module docs of `markdown/presentation.rs`), links from `notes-and-markdown.md`; `CLAUDE.md` (the GPUI app section, the "no presentation window" statements, GPUI conventions' list of ops modules)

## Implementation Notes

- Read `granit-app/src/note_view/` (`header.rs` for the top bar, `save.rs` for how snapshots of the editor text are taken), `granit-app/src/workspace.rs` (`before_install`, `restore_backup`), `granit-app/src/host.rs` (`HostOptions`), `granit-app/src/runtime.rs`.
- The repo owner is less experienced with GPUI: keep the view changes small and commented where non-obvious. Sizes and buttons come from `ui.rs` (`icon_button`); the icon is a Kit `IconName` or a new `AppIcon`.
- Use the `aphid-content` skill for the wiki page.

## Edge Cases

- No browser could be opened: nothing crashes; the URL is logged.
- The note is switched while presented: the deck stays at its last text (it follows again when that note is open and edited).
- A huge note: the push is debounced and rendering runs off the UI thread.
