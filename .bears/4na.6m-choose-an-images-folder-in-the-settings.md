---
id: 4na.6m
title: Choose an images folder in the settings
status: done
priority: P1
created: "2026-12-01T18:28:06.703196558Z"
updated: "2026-12-01T22:31:20.798085971Z"
tags:
  - backend
  - frontend
attempts: 1
---

## Summary

A cave setting that names the folder pasted and dropped images are saved in, picked in the settings like the brain folder and marked with its own icon in the explorer. Groundwork for the paste tasks; on its own it only adds the setting.

## Acceptance Criteria

- [ ] `AppConfig.images_folder: Option<String>` (serde default, not written while unset), read through a normalizing accessor with the brain folder's rules (`AgentConfig::brain_folder()`: split on `/` or `\`, parts trimmed, empty and `.` parts dropped; nothing left is `None`, never the cave root); existing caves load and save unchanged
- [ ] Settings → Notes: an "Images folder" field built like `settings/agent.rs`'s `brain_folder_field` ("None", then `Cave::list_folders`; a configured folder that is not listed kept as an extra choice; saved at once; debug selectors `images-folder`, `images-folder-none`, `images-folder-<folder>`)
- [ ] The explorer draws that folder (whole path only, `cave::same_folder`) with an image icon, like the brain and daily-note folders (`tree_model::SpecialFolders` / `FolderRole`; the brain wins, then the daily-note folder, when one folder has several roles); selector `explorer-folder-icon-images-<path>`
- [ ] A change is not an agent or RAG config change (no agent reset)
- [ ] Tests in `granit-types` (defaults, normalization, round trip without the key), settings and explorer `#[gpui::test]`s
- [ ] Docs: `docs/content/wiki/configuration.md`, `explorer.md`, `CLAUDE.md` (cave model config, settings Notes page, explorer)

## Implementation Notes

- Read `granit-types/src/config.rs`, `granit-app/src/settings/agent.rs` (`brain_folder_field`, `brain_folder_choices`), `granit-app/src/explorer/tree_model.rs`, `granit-app/src/assets.rs` (`AppIcon`).
- If the brain-folder field can be generalized into one shared folder field without churn, do that; otherwise copy its shape.

## Edge Cases

- The setting is a name: renaming the folder does not rewrite it (as for the brain folder).
- A folder that does not exist yet is fine; it is created on the first save.
