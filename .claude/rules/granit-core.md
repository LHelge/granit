---
paths:
  - "granit-core/**"
  - "granit-types/**"
---

# granit-core rules

- **No UI dependency**: `cargo tree -p granit-core -i gpui-pre` must find nothing.
- **Core code returns values.** Announcing a change is the app's job (`CaveEvent`s from `cave_ops`, `ConfigEvent`s from `config_ops`).
- **Errors** use `thiserror`, one enum per module (`CaveError`, `AgentError`, `BackupError`, …). Never `anyhow`.
- **Locks**: reach the cave through `CoreState::with_cave` / `with_shared_cave` (lock, ensure-scan, run a closure). Lock order is cave, then pending edits, never the reverse. Never hold a lock across an await.
- **Indexes**: `Cave` keeps in-memory indexes (notes, backlinks, anchors, templates, skills, tasks, presentations). Anything a mutation changes must be kept in sync in them, and in the staged `PendingEdits` and the RAG index where they apply.
- **Cave invariants**: the filename stem is a note's identity, slug and title, unique across the whole cave and matched case-insensitively; frontmatter never overrides it. Hidden directories and `.granit/` are excluded from note scans. No path leaves the cave.
- **Config** is cave-local (`.granit/config.yml`). New fields need serde defaults so existing caves load; fields only the Tauri app used stay; `active_cave` is never serialized.
- **Frontmatter** is never re-serialized: `Markdown::rebuild` splices only the keys it owns.
- **One parser**: where links, tags, code and anchors are comes from `Markdown::link_spans` and friends, for the reader, the editor, backlinks and the agent alike. Do not add a second way to find them.
- **Agent tools** override `Tool::map_error` with `tools::model_error`, and their error messages hold nothing secret. A new tool gets a `tool_phrase` and a `tool_call_info` entry (a test checks).
- Rendered HTML has raw HTML sanitized. Slide DOM and CSS custom properties are a contract with users' templates: change them deliberately, and update the module docs and the user docs' `presentations.md`.

## Reference for the part you are changing

Read the matching file in `architecture/` before changing a part, and update it in the same change:

| Working in | Read |
| --- | --- |
| `state.rs`, `config.rs`, `open.rs`, `cave/`, `urls.rs`, `calendar.rs`, `granit-types` | `core.md` |
| `markdown/` (rendering, frontmatter, tags, mermaid) | `markdown.md` |
| `markdown/presentation.*`, `markdown/highlight.rs`, `markdown/mermaid/slides.rs`, `present/`, `cave/presentations*` | `presentations.md` |
| `agent/`, `cave/pending.rs`, `cave/agent_docs.rs`, `cave/conversation.rs` | `agent.md` |
| `backup/`, `updater/` | `backup-and-update.md` |
