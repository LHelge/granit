---
title: Installation
category: Getting Started
tags: [install, download, updates]
---

Granit is distributed as prebuilt desktop packages from the project's GitHub releases. Pick the one for your operating system below, or build the app from source. Once installed, continue with [[getting-started]] to open your first cave.

# Downloading

All release artifacts are published on the [[download|releases page]] at <https://github.com/LHelge/granit/releases>. Each tagged release lists the packages for every platform; each section below also has a one-line install command where there is one.

# macOS

Granit ships a signed and notarized `.dmg` for Apple Silicon (aarch64).

## Homebrew

The simplest way to install on macOS is the [Homebrew](https://brew.sh) cask:

```sh
brew install --cask lhelge/tap/granit
```

This taps `LHelge/homebrew-tap` and installs the latest signed, notarized build. The app updates itself after that, so Homebrew is only needed for the initial install.

## Manual `.dmg`

Alternatively, download the `.dmg` image from the release assets. Open the downloaded file, then drag the Granit app into your `Applications` folder. Launch it from `Applications` or Spotlight.

# Linux

Granit ships an AppImage and a `.deb` for x86_64 Linux.

## Install script

The quickest way to get started on x86_64 Linux is the install script:

```sh
curl -fsSL https://granit.lhelge.se/static/install.sh | sh
```

This downloads the latest AppImage, installs it to `~/.local/bin/granit`, and sets up desktop integration (an icon and a `.desktop` launcher entry) so Granit appears in your application menu. Re-running the script upgrades an existing install, though the AppImage also updates itself once installed. If `~/.local/bin` is not on your `PATH`, the script prints a hint for adding it.

## Manual packages

Two Linux artifacts are published with each release:

- **AppImage** — a self-contained, portable binary. Make it executable and run it directly:

  ```sh
  chmod +x granit_*_x86_64.AppImage
  ./granit_*_x86_64.AppImage
  ```

- **`.deb`** — for Debian, Ubuntu, and derivatives. Install it with your package manager:

  ```sh
  sudo apt install ./granit_*_amd64.deb
  ```

Granit draws its window with the GPU through Vulkan, so the machine needs a working Vulkan driver (Mesa's drivers cover most Intel and AMD graphics).

# Windows

Granit ships an installer for x86_64 Windows. Download it from the release assets and run it to install.

> [!NOTE]
> The Windows installer is not yet code-signed. The first time you run it, Windows SmartScreen may show a "Windows protected your PC" dialog. Choose **More info**, then **Run anyway** to continue.

# Automatic updates

Updates are silent. On startup Granit checks the latest GitHub release and, when there is a newer version, downloads and installs it in the background. The new version runs from the next launch, which shows the release notes of the version you just received. **Check for updates** in the About dialog (the info button in the sidebar) runs the same check by hand.

> [!IMPORTANT]
> On Linux, only the **AppImage** updates itself. If you installed the `.deb`, update by downloading and installing the new package from the [[download|releases page]]. The macOS app (from the `.dmg` or the Homebrew cask) and the Windows install update themselves.

# Building from source

Granit is a Rust application; building it needs only a stable [Rust](https://rustup.rs) toolchain. On Linux it also needs the development packages of the libraries its window system uses. On Debian or Ubuntu:

```sh
sudo apt install pkg-config libssl-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev
```

Running the app on Linux needs a Vulkan driver, as above. Then, from a clone of the repository, build and start it:

```sh
cargo run --release -p granit-app
```

The binary lands in `target/release/granit`. To open a particular folder as a cave, pass its path; a cave opened this way is not remembered as the last-open one:

```sh
cargo run --release -p granit-app -- ~/notes
```

Granit is dual-licensed under MIT and Apache-2.0.

# Next steps

With Granit installed, head to [[getting-started]] to open your first cave, then read [[cave-rules]] to understand how notes are named and identified.
