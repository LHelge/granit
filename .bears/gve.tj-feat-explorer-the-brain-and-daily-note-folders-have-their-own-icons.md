---
id: gve.tj
title: "feat(explorer): the brain and daily-note folders have their own icons"
status: done
priority: P3
created: "2026-11-29T13:29:15.456724576Z"
updated: "2026-11-29T15:17:44.814594298Z"
tags:
  - frontend
depends_on:
  - gve.fu
attempts: 1
---

## Summary

In the explorer, the folder set as the agent's brain folder is drawn with a brain icon and the daily-note folder with a calendar icon instead of the plain folder icon, so the two folders with a special role are recognisable at a glance.

## Acceptance Criteria

- [ ] The folder row whose path is the cave's brain folder (`AgentConfig::brain_folder()`, the normalized accessor of the brain-folder task) shows `AppIcon::Brain`; the one whose path is `daily_note_folder` shows `AppIcon::Calendar`. Both icons already exist in `granit-app/src/assets.rs`.
- [ ] Only the folder itself changes, not its subfolders or its notes (a note's own icon is untouched).
- [ ] The icon is the same open and closed (the row's chevron already shows that), same size and colours as the folder icon it replaces (`ui::row_icon_size()`, muted).
- [ ] Paths are compared like the brain-folder check: normalized (no leading/trailing `/`), case-insensitively, whole path (a nested `work/brain` only matches a setting of `work/brain`).
- [ ] The icons follow the settings: changing either folder setting redraws the explorer with the new icons (on the `ConfigEvent`), and a cave with no brain folder, or whose configured folders do not exist, shows only plain folders.
- [ ] If both settings name the same folder, the brain icon wins.
- [ ] `#[gpui::test]`s: a cave with both folders draws both icons (give the icons debug selectors, e.g. `explorer-folder-icon-brain` / `-daily`); a subfolder of each is plain; changing the setting moves the icon.
- [ ] Docs: `CLAUDE.md` (the `explorer/` description), `docs/content/wiki/explorer.md`, and one line each in `daily-notes.md` and the brain-folder section of `ai-agent.md`.

## Implementation Notes

- The folder icon is chosen in `granit-app/src/explorer/row.rs` (`IconName::FolderOpen` / `IconName::Folder`, around the `is_folder` branch). Decide which special folder a path is in one small function (path + the two configured folders → plain / brain / daily), unit-tested without a window.
- Read the two settings once per explorer refresh (`Host::core(cx).lock_config()`), not per row; the explorer already refreshes on cave events, so add a refresh on `ConfigEvent` if it has none.
- `AppIcon`s are drawn like `IconName`s; see how other rows use them (e.g. the alert icons or `ui::icon_label`).
- The repo owner is less experienced with GPUI: keep the change in `explorer/` and say in the commit body what was added where.

## Edge Cases

- A special folder renamed by the user is no longer the configured path and turns plain (the settings are names, not handles).
- `daily_note_folder` blank or the cave root: no folder row matches, nothing to draw.
