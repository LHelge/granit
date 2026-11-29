---
id: p4x
title: "Epic: Inline #tags are real tags"
type: epic
status: open
priority: P2
created: "2026-11-29T10:11:52.904506168Z"
updated: "2026-11-29T10:11:52.904506168Z"
tags:
  - backend
  - agent
  - editor
  - docs
---

## Summary

A `#tag` written in a note's text counts as one of the note's tags, as in Obsidian, alongside the frontmatter `tags:` list. Today only frontmatter tags exist: the editor (zorite-editor) colours `#word` on its own, but the core never indexes it, clicking one does nothing, and typing one offers nothing.

## Scope

- The core finds inline tags in a body with the same pulldown-cmark pass as wiki-links (`Markdown::link_spans`), so code, raw HTML, links and URLs never yield a tag, and the rule for what a tag is matches what the editor colours.
- Everything that lists or filters tags sees inline tags too: the Tags panel, the agent's `list_tags`, `list_notes(tag)` and the `tags` in tool output.
- Clicking an inline `#tag` in the editor, or a tag pill in the note header, opens the Tags panel on that tag.
- Typing `#` offers the cave's tags, in the app's own popup like `[[` completion (no zorite-editor change).

Not in scope: renaming a tag across the cave; showing inline tags in the note header (the header keeps editing the frontmatter list, see the first task).

## Acceptance Criteria

- [ ] A note with `#work` in its text and none in frontmatter is listed under `work` in the Tags panel and by the agent's `list_notes(tag: "work")`
- [ ] Clicking that `#work`, or a `work` pill in a note's header, opens the Tags panel with `work` selected
- [ ] Typing `#wo` offers `work`; accepting completes it
- [ ] `CLAUDE.md` and `docs/content/wiki/` describe inline tags (notes-and-markdown, explorer, agent-tools-and-rag)
