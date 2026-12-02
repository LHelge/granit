//! Files the presentation server serves from disk: the requested path
//! checked against its root, and the response headers by file type.

use std::path::{Path, PathBuf};

/// The file `requested` (a decoded, `/`-separated path from the URL) names
/// under `root`, or `None` when it must not be served.
///
/// Refused: an empty path or an empty component (so a leading `/`, an
/// absolute path), `.` and `..`, a component with a backslash, a colon or a
/// NUL (Windows paths and drive letters), a hidden component (starting with
/// `.`, so `.granit/` and `.git/` are never served from the cave root), a
/// path that leaves `root` once symlinks are resolved, and anything but a
/// regular file.
pub(super) fn resolve(root: &Path, requested: &str) -> Option<PathBuf> {
    if requested.is_empty() {
        return None;
    }
    let mut path = root.to_path_buf();
    for component in requested.split('/') {
        let refused = component.is_empty()
            || component.starts_with('.')
            || component.contains(['\\', ':', '\0']);
        if refused {
            return None;
        }
        path.push(component);
    }
    let root = root.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// The `Content-Type` of a served file, by its extension.
pub(super) fn content_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "txt" | "md" => "text/plain; charset=utf-8",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_refuses_escapes_and_hidden_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cave");
        std::fs::create_dir_all(root.join("img")).unwrap();
        std::fs::create_dir_all(root.join(".granit")).unwrap();
        std::fs::write(root.join("img/a.png"), "png").unwrap();
        std::fs::write(root.join(".granit/config.yml"), "x").unwrap();
        std::fs::write(dir.path().join("secret.txt"), "secret").unwrap();

        assert_eq!(
            resolve(&root, "img/a.png"),
            Some(root.join("img/a.png").canonicalize().unwrap())
        );
        for bad in [
            "",
            "img",
            "../secret.txt",
            "img/../../secret.txt",
            "./img/a.png",
            "/img/a.png",
            "img//a.png",
            ".granit/config.yml",
            ".GRANIT/config.yml",
            "img\\..\\..\\secret.txt",
            "C:/secret.txt",
            "missing.png",
        ] {
            assert_eq!(resolve(&root, bad), None, "{bad:?} must be refused");
        }
    }

    #[cfg(unix)]
    #[test]
    fn resolve_refuses_a_symlink_out_of_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cave");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "secret").unwrap();
        std::fs::write(root.join("inside.txt"), "ok").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), root.join("out.txt")).unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("up")).unwrap();
        std::os::unix::fs::symlink(root.join("inside.txt"), root.join("in.txt")).unwrap();

        assert_eq!(resolve(&root, "out.txt"), None);
        assert_eq!(resolve(&root, "up/secret.txt"), None);
        assert!(resolve(&root, "in.txt").is_some());
    }

    #[test]
    fn content_type_follows_the_extension_case_insensitively() {
        assert_eq!(content_type(Path::new("a.CSS")), "text/css; charset=utf-8");
        assert_eq!(content_type(Path::new("a.jpeg")), "image/jpeg");
        assert_eq!(content_type(Path::new("a")), "application/octet-stream");
    }
}
