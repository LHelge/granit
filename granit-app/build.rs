//! Sets `GRANIT_GIT_HASH` and `GRANIT_GIT_DIRTY` for the about dialog and
//! embeds the icon in the Windows executable.

use std::process::Command;

fn main() {
    emit_git_rerun_hints();
    println!("cargo:rustc-env=GRANIT_GIT_HASH={}", git_hash());
    println!("cargo:rustc-env=GRANIT_GIT_DIRTY={}", git_dirty());
    #[cfg(windows)]
    embed_windows_icon();
}

/// Embeds the app icon in the Windows executable as resource 1: the icon
/// Explorer and the taskbar show, and the one GPUI loads for its windows.
#[cfg(windows)]
#[expect(
    clippy::expect_used,
    reason = "a build script reports failure by panicking: the build stops with the message"
)]
fn embed_windows_icon() {
    const ICON: &str = "icons/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    winresource::WindowsResource::new()
        .set_icon_with_id(ICON, "1")
        .compile()
        .expect("failed to embed the Windows icon");
}

/// The current commit hash: `git rev-parse HEAD`, else `GITHUB_SHA` (set in
/// GitHub Actions), else `unknown`.
fn git_hash() -> String {
    git(&["rev-parse", "HEAD"])
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("GITHUB_SHA").ok())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Whether the working tree has staged, unstaged or untracked changes.
fn git_dirty() -> bool {
    git(&["status", "--porcelain"]).is_some_and(|out| !out.is_empty())
}

/// Re-run when the git state changes: checkouts and commits (`HEAD`, the
/// branch ref), staging (`index`) and `git gc` / fetch (`packed-refs`).
fn emit_git_rerun_hints() {
    let Some(git_dir) = git(&["rev-parse", "--absolute-git-dir"]) else {
        return;
    };
    let git_dir = std::path::Path::new(&git_dir);
    for file in ["HEAD", "index", "packed-refs"] {
        println!("cargo:rerun-if-changed={}", git_dir.join(file).display());
    }
    if let Some(branch_ref) = git(&["symbolic-ref", "HEAD"]).filter(|s| !s.is_empty()) {
        println!(
            "cargo:rerun-if-changed={}",
            git_dir.join(branch_ref).display()
        );
    }
}

/// The trimmed output of a successful `git` command.
fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
}
