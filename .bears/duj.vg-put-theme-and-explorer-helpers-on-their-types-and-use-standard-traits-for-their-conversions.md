---
id: duj.vg
title: Put theme and explorer helpers on their types and use standard traits for their conversions
status: done
priority: P3
created: "2026-12-02T20:20:26.251636686Z"
updated: "2026-12-02T23:18:10.331082398Z"
tags:
  - frontend
depends_on:
  - duj.mh
  - duj.xh
attempts: 1
---

## Summary
Free functions over app-owned types and named conversions in `granit-app/src/theme.rs`, `explorer/` and a few small places. A code refactor only: no colour, size or layout changes.

## Acceptance Criteria
- [ ] **`Flavour`** (`theme.rs:45,148,169,209,218`): `flavour_colors(flavour)`, `accent_rgb(accent, flavour)`, `accent_color(accent, flavour)`, `accent_foreground_rgb(accent, flavour)` become `Flavour::colors()`, `accent_rgb(accent)`, `accent(accent) -> Hsla`, `accent_foreground_rgb(accent)`, in one `impl` block (there are two today, lines 79 and 188). `Flavour::theme_config()` replaces the "Latte → `light_theme()`, Dark(d) → `dark_theme(d)`" match written three times (`theme.rs:170-173`, `:466-471`, `ui.rs:398-407`); `dark_theme_name` becomes its private detail. Callers: `settings/fields.rs:752-753,870`, tests.
- [ ] **Explorer ids** (`explorer/tree_model.rs:117-133,137-155`, `explorer/mod.rs:82-95`): `Entry` (owned) and `ItemKind<'a>` (borrowed) are the same two-variant enum twice, with `item_kind(id)` as a parse function and `note_item_id`/`folder_item_id` as its inverse. Keep one type: `impl Display for Entry` writes the prefixed id, `impl FromStr for Entry` parses it. `to_tree_item(node, expanded)` becomes `TreeNode::to_tree_item(&self, expanded)`. This is a newtype-rule case too: an item id is no longer a bare `String` assembled by hand.
- [ ] Small conversions: `ClickKind::from_modifiers` (`explorer/mod.rs:62`) → `impl From<Modifiers>`; `note_decoration` (`explorer/row.rs:61`) → `impl From<Option<&DocumentMeta>> for NoteDecoration`; `folder_choices` (`settings/fields.rs:913`) → `FolderChoices::new`; `section(kind)` (`panels/agent_files.rs:81`) → `impl From<AgentDocKind> for Section`; `new_agent_doc_name(kind)` (`cave_ops.rs:338`, `pub`, one caller) → private `AgentDocKind::new_doc_name` beside `noun()` in `events.rs`; `encode_for_saving(image)` (`clipboard.rs:228`) → `ClipboardImage::encode_for_saving(self)`.
- [ ] **Byte size** (newtype rule): `backup_ops.rs:343` `format_size(u64)`, user-facing text of a value with three callers, becomes a `ByteSize(u64)` newtype with `Display`. `backup_ops.rs:354` `summary(&BackupInfo)` becomes a method or `Display` wrapper, and its `"%Y-%m-%d %H:%M"` format is no longer duplicated at `settings/backup.rs:891`.
- [ ] `settings/fields.rs:696` `segmented_field<T>`, generic with one use (`theme_mode_field` with `ThemeChoice`), is made concrete or folded in.
- [ ] `workspace.rs:112` `SIDEBAR_CHROME_HEIGHT` is `HEADER_HEIGHT + FOOTER_HEIGHT`, not `px(44. + 32.)`; `panels/calendar.rs:54` uses the `HEADER_ROW` size from `ui.rs` instead of repeating `24.`.
- [ ] Rendered output is identical: theme, settings, explorer and sidebar tests pass.
- [ ] Docs: `architecture/app-look.md`, `app-settings.md` (theme entry points), `app-workspace.md` (explorer ids).

## Judged fine, leave alone
`settings/fields.rs:233` `format_number`/`round_number` (private, two primitives, driven by a field option); `backup_ops.rs:123` `run_with_progress` (removes real channel plumbing for two cases).

## Implementation Notes
- Look rule: a view never derives an accent colour itself (`ui::accent_tint`, `theme::with_accent`); the new `Flavour` methods are the theme module's API, not a way around that.