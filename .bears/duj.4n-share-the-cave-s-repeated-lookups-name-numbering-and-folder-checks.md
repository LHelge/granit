---
id: duj.4n
title: Share the cave's repeated lookups, name numbering and folder checks
status: done
priority: P2
created: "2026-12-02T20:19:03.288254770Z"
updated: "2026-12-02T22:09:57.105813502Z"
tags:
  - backend
depends_on:
  - duj.ng
  - duj.z6
attempts: 1
---

## Summary
`granit-core/src/cave/` repeats several small pieces of logic many times, with small differences between the copies, and keeps note-metadata helpers as free functions every caller feeds the same way.

## Acceptance Criteria
- [ ] **Numbered names**: the "untitled, untitled-2, …" loop with `checked_add` and `SlugExhausted`, written five times (`cave/mod.rs:536-546`, `templates.rs:21-32`, `agent_docs.rs:281-291,479-489`, `presentations.rs:149-159`), is one private `numbered_name(base, taken: impl Fn(&str) -> bool) -> Result<String, CaveError>`.
- [ ] **Folder checks**: "validate the folder path, join it, require a directory, check containment", written eight times (`mod.rs:562-569`, `notes.rs:353-364`, `folders.rs:93-98,122-127,187-211,245-252,290-323`, `listing.rs:181-188`) with `NotFound` vs `FolderNotFound` and `exists` vs `is_dir` differences, is one private `Cave::existing_folder(&self, rel: &Path) -> Result<PathBuf, CaveError>`. Where the copies differed, pick the stricter behaviour and name each change in the commit body. `scan_recursive`'s `DuplicateSlug` built twice (`mod.rs:297-318,327-348`) is one `insert_unique`.
- [ ] **Note lookup**: `validate_name(slug)?; self.notes.get(slug).ok_or_else(|| CaveError::NotFound(…))`, spelled out about thirteen times (`notes.rs:79,173,194,297,320,386,472`, `todos.rs:76,94,163,220`, `mod.rs:429`, `images.rs:366`), and seven `TemplateNotFound` lookups in `templates.rs`, become private `Cave::note_path(&self, slug)` and `template_path`, like the existing `skill_md_path`, `task_path`, `presentation_path`.
- [ ] **Note metadata** (`helpers.rs:82,99,125,136`): private `Cave::note_meta(&self, abs)` and `note_meta_with_frontmatter(&self, abs)` replace `note_meta_from_relative_path`/`note_meta_with_frontmatter`, whose ten callers each compute `self.relative_path(abs)` first; `DocumentMeta::new(slug, relative_path)` in `granit-types` replaces the five-field literal repeated at `helpers.rs:113,145` and `agent_docs.rs:55,65`; the forward-slash join of path components (`mod.rs:412`, `helpers.rs:105`, `todos.rs:117`, `listing.rs:119`) is one helper (`Cave::relative_dir` already does it). The template ones may stay free with a doc line saying they need no cave.
- [ ] `relocate_folder` already covers `move_folder` and `rename_folder`: those two become thin wrappers.
- [ ] `images.rs:86` `PendingCopy` is no longer re-exported (`mod.rs:25`): the app only calls `ImageCopy::finish()`.
- [ ] `///` added: `ensure_config`, `save_config` (strips `active_cave`), `backlink_slugs`, `backlink_note_metas`, `render_note_template` (which variables a template gets).
- [ ] No behaviour change beyond the named folder-check alignments; all cave tests pass.
- [ ] Docs: `architecture/core.md` only if an invariant's wording changes.

## Edge Cases
- Indexes stay in sync: this task moves lookups, not mutations.
- `DocumentMeta::new` touches `granit-types` (a shared seam): keep it to that one constructor.