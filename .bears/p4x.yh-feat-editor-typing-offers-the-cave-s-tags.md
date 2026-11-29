---
id: p4x.yh
title: "feat(editor): typing # offers the cave's tags"
status: done
priority: P2
created: "2026-11-29T10:12:22.153130142Z"
updated: "2026-11-29T10:48:45.445547842Z"
tags:
  - editor
  - frontend
  - docs
depends_on:
  - p4x.nc
  - p4x.xz
attempts: 1
---

## Summary

Typing `#` and the start of a tag opens the note view's completion popup (the one `[[` and `> [!` use) with the cave's tags that match, most used first; accepting completes the tag. No zorite-editor change: the popup is the app's own.

## Acceptance Criteria

- [ ] A `#` where a tag may start (not glued to a word character, not in code or raw HTML per the core's spans, not a heading's `# `) followed by tag characters opens completion of `Cave::tag_counts` entries matching the typed prefix (case-insensitive), ranked by prefix match then count, each row showing the count
- [ ] Up/Down/Enter/Tab/Escape as for `[[` (`CandidateKind::Tag`, beside `Alert`); accepting replaces the typed name with the tag; typing a space or another non-tag character closes it
- [ ] A bare `#` with nothing typed yet offers the most used tags; `# ` (heading) closes it
- [ ] Offered in notes, templates, skills and tasks
- [ ] Tests: `#wo` offers `work`, Enter completes it; no popup in a code span or after `word#`; `# ` closes it
- [ ] Docs: `docs/content/wiki/notes-and-markdown.md` (typed triggers), the shortcuts dialog's `TYPED` list (`shortcuts.rs`); `CLAUDE.md` note_view section

## Implementation Notes

- Completion lives in granit-app/src/note_view/links.rs (`update_completion`, `LinkCompletion`, `CompletionKind`) and wiki_links.rs (`link_query`, `Candidate`, `rank`); alerts (`alerts.rs`) show how a second trigger was added.
- Tag counts: read `Cave::tag_counts()` when the popup opens (cached per open like `LinkIndex`), refreshed on `CaveEvent`s.

## Edge Cases

- Serialized after the click task only because both edit `note_view/links.rs`; no logical dependency.
