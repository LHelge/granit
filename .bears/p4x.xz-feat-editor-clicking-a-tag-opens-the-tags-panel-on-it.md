---
id: p4x.xz
title: "feat(editor): clicking a #tag opens the Tags panel on it"
status: done
priority: P2
created: "2026-11-29T10:12:22.133436874Z"
updated: "2026-11-29T10:40:24.665755193Z"
tags:
  - editor
  - frontend
  - docs
depends_on:
  - p4x.nc
attempts: 1
---

## Summary

A click on an inline `#tag` in the editor, or on a tag pill in the note header, shows the Tags panel (showing a hidden sidebar first) with that tag selected and its notes listed. Today zorite-editor reports the click as `EditorEvent::OpenWikiLink("tag")`, and the note view finds no wiki-link there and does nothing.

## Acceptance Criteria

- [ ] `NoteView::follow_wiki_link` (granit-app/src/note_view/links.rs) checks the clicked offset against the core's `LinkSpans::tags` (from the first task) before wiki-links; a tag emits a new `NoteViewEvent::OpenTag(name)`
- [ ] The workspace answers it with `pick_tab(SidebarTab::Tags)` (which shows a hidden sidebar and saves that) and selects the tag in `TagsPanel`, listing its notes, scrolled into view
- [ ] A click on a tag pill in the note header (`header.rs` `render_tags`; its name, not its remove button) does the same through the same `NoteViewEvent::OpenTag`; the pill shows a pointer cursor
- [ ] A click elsewhere (a wiki-link, a URL) works as before; a `#word` the core does not count as a tag (in code) does nothing
- [ ] Works in templates, skills and tasks too (a tag there is still a tag of the cave)
- [ ] Tests: a click on a `#tag` offset opens the Tags tab with it selected; a hidden sidebar is shown; a click on a header pill (`tag-pill-<i>`) does the same and its remove button (`remove-tag-<i>`) still only removes
- [ ] Docs: `docs/content/wiki/notes-and-markdown.md` / `explorer.md`; `CLAUDE.md` note_view wiki-links and panels sections

## Implementation Notes

- `follow_wiki_link` already maps the press position to a byte offset (`last_press`, `character_index_for_point`); use the same offset.
- `TagsPanel` (granit-app/src/panels/) needs a public way to select a tag by name; it runs its query on the background executor while shown, so select after the list is (re)loaded.
- The link-hover style (`style_hovered_link`) treats `#tag` hits as `HoveredLink::Other`; give tags a hover too if it fits (optional).

## Edge Cases

- A tag with no notes listed yet (just typed, not saved): save first, as a link click does, or show the panel without a selection.
