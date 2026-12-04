# CLAUDE.md

## What Granit is

Granit is a minimal desktop note-taking app. It opens a local directory (a "cave") of markdown notes and provides a live-preview editor, an explorer sidebar, an integrated streaming AI agent, and encrypted backups to a self-hosted server. Built for personal use — no plugins, no sync, no speculative abstractions.

## Workspace layout

A virtual Cargo workspace of five crates; a clean clone builds, tests and runs with `cargo` alone.

- `granit-core/` — host-agnostic logic with **no UI dependency**: `cave/`, `markdown/`, `agent/`, `backup/`, `present/` (the presentation server), `updater/`, and the shared `CoreState` (`state.rs`). **Single source of truth** for state, file I/O, markdown rendering, cave operations, backups and agent behavior.
- `granit-app/` — the native desktop app (binary `granit`): `gpui-pre` (aliased as `gpui`) with GPUI Kit and the `zorite-editor` live-preview editor. Links the core directly.
- `granit-types/` — shared types (config, document, agent, backup, note icons, app metadata).
- `granit-api/` — wire types of the backup API, shared by the desktop client and the server.
- `granit-server` (`backend/`) — self-hosted backup server: axum, a SQLite catalog via sqlx, archives as files in its data directory. See [backend/README.md](backend/README.md).

Granit was first a Tauri 2 app; the GPUI app replaced it. Installed Tauri apps update to it, which is why the release workflow and the updater still speak the Tauri updater's manifest format, and why config fields only the Tauri app used are kept.

## Build, test, run

```sh
cargo run -- <cave>                  # run the app on a cave (not remembered as the last-open cave)
cargo run                            # the last-open cave, else the folder picker

cargo fmt --all
SQLX_OFFLINE=true cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p granit-core -p granit-app -p granit-types --all-targets -- -D warnings  # without the server
SQLX_OFFLINE=true cargo clippy -p granit-server -p granit-api --all-targets -- -D warnings

cargo test -p granit-core            # cargo test -p granit-core <name> for one
cargo test -p granit-app             # headless gpui::test windows, no display needed
cargo test -p granit-types
cargo test -p granit-api
SQLX_OFFLINE=true cargo test -p granit-server   # SQLite in temp dirs, no service needed

# after changing any sqlx query, against a migrated SQLite file (backend/README.md):
cd backend && DATABASE_URL=sqlite://$PWD/../target/granit-dev.db cargo sqlx database setup
cd backend && DATABASE_URL=sqlite://$PWD/../target/granit-dev.db cargo sqlx prepare -- --all-targets
```

On Linux, `granit-app` needs the GPUI system libraries (the list is in CI's apt step) and a Vulkan driver to run. CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) and the git hooks (`git config core.hooksPath .githooks`) run the commands above.

## Architecture in one paragraph

`granit-core` is authoritative. Derived data and cave, markdown, config and agent logic belong in the core (add a `Cave` method or a core function), and the app only calls it: no second markdown or frontmatter parser in the app, no config write beside `config_ops`, no cave write beside `cave_ops`. Core code returns values; the app's ops modules announce changes as events that views refresh on. Errors are `thiserror` enums, one per module, never `anyhow`.

## Where the detail lives

Nothing below is loaded automatically except the rules.

- **Rules** in `.claude/rules/` load by themselves when a file of their area is read: `rust.md` (every crate: errors, lints, tests), `granit-core.md`, `granit-app.md` (the GPUI conventions), `backend.md`. They hold the invariants and say which reference file to read.
- **Reference** in [architecture/](architecture/), one file per area. Read the file of the area you are about to change; do not read them all.

| File | Covers |
| --- | --- |
| `core.md` | `CoreState`, the cave model, config, saved images, presentation templates |
| `markdown.md` | rendering, frontmatter, tags, Mermaid |
| `presentations.md` | slides, the page script and CSS, the presentation server |
| `agent.md` | providers, tools, reviewed edits, reasoning, approvals, RAG, streaming, history |
| `backup-and-update.md` | backups, restore, self-update, in the core and the app |
| `app.md` | the app's host, `*_ops` modules, events, dialogs |
| `app-workspace.md` | workspace, sidebar panels, explorer |
| `app-note-view.md` | the editor view: save path, review, links, images, find, presenting |
| `app-chat.md` | the chat panel |
| `app-settings.md` | settings view, themes |
| `app-look.md` | `ui.rs` sizes, surfaces and builders; icons |
| `packaging.md` | cargo-packager, the release workflow, the updater manifest |

## Conventions

- All code, comments, and docs in English.
- Build only what is needed now. No plugin system, sync layer, or speculative abstractions (deferred: file watching / external reload, sync).
- **Docs follow the change**, in the same commit: the user docs in `docs/content/wiki/` (built with aphid; see the `aphid-content` skill) for anything a user sees, and the area's file in `architecture/` when its structure, ownership, an invariant or the reason for a non-obvious choice changes. Each fact has one home: rules in `.claude/rules/`, decisions and their reasons in `architecture/`, how a module works in its own `//!` doc comment, what a user sees in the wiki; link instead of repeating. Architecture files are not a second copy of the code: leave out what a reader gets from the source (pixel sizes, debug selectors, full argument lists, measured numbers), and shorten what you find stale. A new binding rule goes in `.claude/rules/`; this file changes only for the workspace layout, the commands or these conventions.
- **Release notes are generated from commit messages**, so each feature lands as one focused commit with a Conventional Commits subject in the user's terms. Don't commit after a first implementation pass — present the result, iterate on feedback, and commit only once the feature is agreed done. Follow-up tweaks in the same session are amended or squashed into the feature commit rather than added as `fix`/`refactor` commits (never amend commits that are already merged or that others may have pulled).
  - **Exception:** under the `implement-epic` skill the user has delegated review to the `task-reviewer` agent, so each Bears task lands as one commit once its review passes, without waiting for the user.
- The repo owner is strong on Rust backend work and less experienced with GPUI and GPUI Kit — be more explicit and cautious for UI changes.
- Before committing, run `cargo fmt` and the clippy and test commands above for the crates you touched.

## Planning

Tasks are tracked with [Bears](https://github.com/LHelge/bea-rs) (`.bears/`), through its MCP tools in the main checkout; agents working in a git worktree use the `bea` CLI instead, because the MCP server writes to the main checkout. Use the `bears-planning` skill to plan epics, and `/implement-epic <id>` to implement one unattended.
