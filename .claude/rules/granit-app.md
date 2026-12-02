---
paths:
  - "granit-app/**"
---

# granit-app (GPUI) rules

The repo owner is strong on Rust backend work and less experienced with GPUI and GPUI Kit: be explicit and cautious with UI changes.

- **Logic stays in `granit-core`.** Views may read through `Host::core(cx)` (`with_cave`, `lock_config`), but every write goes through an ops module, which keeps the RAG index current and emits the events views refresh on:
  - `cave_ops`: cave changes (`CaveEvent`s). Code that changes the cave outside it (agent tools) calls `CaveEvents::emit(CaveEvent::NotesChanged, cx)` from the foreground.
  - `config_ops`: config and the system prompt (`ConfigEvent`s).
  - `review_ops`: keeping or rejecting the agent's staged edits.
  - `backup_ops`: backups and restores. `present_ops`: presenting. `chat_ops`: the saved conversation.
- **Keys** are per-OS constants: `#[cfg(target_os = "macos")]` with `cmd-`, `#[cfg(not(target_os = "macos"))]` with `ctrl-` (e.g. `SAVE_KEY`), never GPUI's `secondary-`, which `KeyBinding::new` rejects. Bindings are registered in `workspace::bind_keys` / `note_view::bind_keys`. Give every new action a doc comment: the shortcuts dialog describes it with its first line.
- **Look**: `granit-app/src/ui.rs` is the only place for the chrome's sizes and surfaces. A view takes text sizes (`TEXT_UI`, `TEXT_META`, `TEXT_LABEL`), row and icon sizes (`ui::row_height()`, `ui::icon_size()`, …), radii and the shared builders (`list_row`, `kit_row`, `icon_button`, `panel_header`, `segmented`, `icon_label`, `row_actions`, `review_dot`, …) from there instead of writing its own literals. Depth comes from three surfaces (`surface_page`, `surface_panel`, `surface_inset`) and the border colour, not shadows. Read colours with `cx.theme()`; never derive an accent colour in a view (`ui::accent_tint`, `theme::with_accent`). Detail: `architecture/app-look.md`.
- **Icons** are GPUI Kit's `IconName`, or an `AppIcon` (`assets.rs`) for the few the Kit lacks; always drawn as masks in the text colour, never in brand colours.
- **Async**: tokio work goes through `runtime::spawn` / `runtime::handle()`; await its `JoinHandle` inside `cx.spawn` to come back to the foreground. Never hold the cave lock across an await.
- **Tests** are `#[gpui::test]`s on the headless test platform with the `App` harness of `granit-app/src/tests.rs` (`App::with_cave`, `fixture_cave`); draw render paths with `window.draw(cx)` / `app.draw(cx)`, and advance the clock past debounces (`cx.executor().advance_clock`). `HostOptions::default()` persists nothing and reaches no network.

## Reference for the part you are changing

Read the matching file in `architecture/` before changing a part, and update it in the same change:

| Working in | Read |
| --- | --- |
| `host.rs`, `*_ops.rs`, `events.rs`, `runtime.rs`, `resize.rs`, `shortcuts.rs`, `about.rs` | `app.md` |
| `workspace.rs`, `panels/`, `explorer/` | `app-workspace.md` |
| `note_view/`, `clipboard.rs` | `app-note-view.md` |
| `chat/`, `agent_ops.rs` | `app-chat.md` |
| `settings/`, `theme.rs`, `themes.json` | `app-settings.md` |
| `ui.rs`, `assets.rs` | `app-look.md` |
| `backup_ops.rs`, `disaster_restore.rs`, `updates.rs` | `backup-and-update.md` |
| `Cargo.toml` packager metadata, `icons/`, `resources/` | `packaging.md` |
