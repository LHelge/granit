---
title: Download
order: 1
---

Grab the newest build from the [latest release on GitHub](https://github.com/LHelge/granit/releases/latest), or use one of the quick install commands below.

# Quick install

- **macOS (Apple Silicon)** — install with [Homebrew](https://brew.sh):

  ```sh
  brew install --cask lhelge/tap/granit
  ```

- **Linux (x86_64)** — run the install script:

  ```sh
  curl -fsSL https://granit.lhelge.se/static/install.sh | sh
  ```

# Pick your platform

| Platform | Artifact |
|----------|----------|
| macOS (Apple Silicon) | `.dmg` |
| Linux (x86_64) | `.AppImage` or `.deb` |
| Windows (x86_64) | installer |

Download the artifact for your system, then follow the full [[installation]] guide for setup and platform notes.

# Automatic updates

Granit checks GitHub releases on startup and installs a new version in the background; the next launch runs it and shows its release notes. The About dialog has a **Check for updates** button for checking by hand.

Self-update support depends on how you installed it:

- **macOS** (`.dmg` or Homebrew), **Linux `.AppImage`**, and **Windows** installs update themselves.
- **Linux `.deb`** installs do *not* self-update — download the latest package to upgrade.
