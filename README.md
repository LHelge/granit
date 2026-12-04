# Granit

Granit is a minimal, opinionated desktop note-taking app. It manages a local markdown "cave" with a live-preview editor, an explorer sidebar, and an integrated AI agent.

Built for personal use. No plugins, no sync, no bloat.

The documentation lives at <https://granit.lhelge.se>.

## Installation

Prebuilt bundles are published on the [GitHub releases page](https://github.com/LHelge/granit/releases). Quick install:

```sh
# macOS (Apple Silicon) — Homebrew
brew install --cask lhelge/tap/granit

# Linux (x86_64) — install script
curl -fsSL https://granit.lhelge.se/static/install.sh | sh

# Windows — download the installer (granit_<version>_x64-setup.exe) from the releases page
```

See the [installation guide](https://granit.lhelge.se/wiki/installation/) for per-platform notes, automatic updates, and building from source.

## Features

- **Local markdown caves** — any directory of plain `.md` files, with nested folders, cave-local settings, and globally unique note names.
- **Wiki-links, heading anchors, and backlinks** — `[[note]]` links resolve by filename across the cave; renaming a note rewrites the links to it.
- **Live-preview editor** — markdown rendered as you type (alerts, tables, code, math, images), with find and replace, link completion, and autosave.
- **Explorer** — tree, search, todos, tags, favorites, templates, and agent files, with a daily-note calendar.
- **Templates and daily notes** — Tera note templates and a configurable daily-note folder.
- **AI agent** — streaming chat with Ollama, Anthropic, Mistral, or any OpenAI-compatible endpoint; Ask mode with local RAG, Agent mode with tools that edit the cave; an editable system prompt, skills, and tasks.
- **Encrypted backups** — snapshot a cave to a [self-hosted server](backend/README.md), encrypted locally with a passphrase.
- **Themes and automatic updates** — Catppuccin light and dark, following the OS by default; silent updates from GitHub releases.

## Development

The app is a native Rust app built on [GPUI](https://www.gpui.rs); a stable Rust toolchain is all it needs. On Linux it also needs the development packages of its window system's libraries (see the [installation guide](https://granit.lhelge.se/wiki/installation/#building-from-source)). Then:

```sh
cargo run -- ~/notes                 # run the app on a cave
```

[CLAUDE.md](CLAUDE.md) describes the workspace layout and lists every lint and test command CI runs; [architecture/](architecture/) describes each part in detail. The backup server has its own [README](backend/README.md).

### Documentation site

The site is built from `docs/` with [aphid](https://github.com/LHelge/aphid):

```sh
cargo install aphid --locked   # one-time
cd docs
aphid serve                    # live-reload preview on :3000
aphid build                    # build + validate wiki-links
```

The `docs` job of the [release workflow](.github/workflows/release.yml) builds the site into an nginx image and deploys it to hoster ([docs/docs.stack.toml](docs/docs.stack.toml)) on every release tag.

### Releases and auto-updates

Tagging `v*.*.*` runs the release workflow: it generates the changelog from commit messages with `git-cliff`, builds and signs the macOS, Linux and Windows packages with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) (each with its updater signature) and writes the `latest.json` manifest, whose notes become the in-app release notes, publishes the backup server image to GHCR and deploys it to hoster ([backend/backup.stack.toml](backend/backup.stack.toml)), and publishes the GitHub release. The updater signatures need two repository secrets, `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (named after the Tauri app Granit started as), matching the public key in [granit.key.pub](granit.key.pub).

- On Linux only AppImage installs self-update; `.deb` users update manually.
- The update endpoint resolves `releases/latest`, so an update becomes visible only once the release is published.
- Debug builds never update themselves.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
