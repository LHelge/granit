---
id: t8d.57
title: "feat(agent): fewer, clearer note tools: one to list and search, one to move and rename"
status: done
priority: P2
created: "2026-11-29T00:58:29.759427133Z"
updated: "2026-11-29T02:00:56.071848161Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.tz
  - t8d.ch
attempts: 1
---

## Summary
The agent has 26 tools, and several pairs do nearly the same thing, which costs prompt tokens and makes weaker models pick the wrong one. Merge the overlapping pairs (26 → 23) and bound the outputs that grow with the cave.

## Acceptance Criteria
- [ ] `list_notes(query?, folder?, tag?, sort?, limit?)` replaces `search_notes`:
  - `query`: case-insensitive substring of the slug (what `search_notes` did)
  - `folder`: only notes under that folder (recursive); `tag`: only notes with that tag
  - `sort`: `name` (default) or `modified` (newest first), so "what did I work on this week" is one call
  - `limit`: default 200; the output has `total` and `truncated` so the model knows when to narrow
  - each entry: `slug`, `relative_path`, `modified` (date), `tags`
- [ ] `move_note(slug, new_name?, folder?)` replaces `rename_note`: either or both; links are rewritten and staged edits follow as today
- [ ] `move_folder(path, new_name?, parent?)` replaces `rename_folder`
- [ ] `list_tags` returns each tag with its note **count**, not every slug (the notes come from `list_notes(tag)`)
- [ ] `search_content` gets `limit` (default 50 notes) with `truncated`
- [ ] `TOOL_CATALOGUE`, `MUTATING_TOOLS`, `build_toolset`, `enabled_tool_names` and `build_tool_call_info` are updated; the removed names are gone everywhere (default system prompt, tool descriptions that mention them, e.g. `semantic_search`'s)
- [ ] A `disabled_tools` entry naming a removed tool is ignored and does not disable its replacement; the settings' tool list shows only existing tools
- [ ] Tests for every new argument and for the bounds; the existing tests of the removed tools move to their replacements
- [ ] Docs: the tool table in `docs/content/wiki/agent-tools-and-rag.md`, `CLAUDE.md` (Tools)

## Implementation Notes
- `granit-core/src/agent/tools/{mod,navigation,organization}.rs`; the cave side is `granit-core/src/cave/` (add `Cave` methods for the filtered listing rather than filtering in the tool).
- Kept as they are: `read_note`, `create_note`, `update_note`, `edit_note`, `delete_note`, `create_folder`, `delete_folder`, `list_folders`, `open_daily_note`, `list_templates`, `list_todos`, `toggle_todo`, `use_skill`, `read_agent_doc`, `write_agent_doc`, `semantic_search`, `web_fetch`, `web_search`. `list_templates` stays a tool because existing caves' `system.md` would not list templates.

## Edge Cases
- A user's edited `system.md` or a skill may name `search_notes` / `rename_note` / `rename_folder`: nothing can rewrite those; say so in the docs' upgrade note.
- `move_note` with neither `new_name` nor `folder` is an error that tells the model what to pass.
- `list_notes` on a cave of thousands of notes without arguments returns the first 200 by name with `truncated: true`.