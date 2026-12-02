//! Every Rust source file of the workspace opens with a `//!` module doc
//! (`.claude/rules/rust.md`), test files excepted. Lives in the core because
//! its tests run without a display or a database, so the check runs on
//! every `cargo test -p granit-core`.

use std::path::{Path, PathBuf};

/// The source roots of the workspace's crates, relative to its root.
const SOURCE_ROOTS: [&str; 6] = [
    "granit-core/src",
    "granit-app/src",
    "granit-app/build.rs",
    "granit-types/src",
    "granit-api/src",
    "backend/src",
];

/// A test file, which needs no module doc: `tests.rs`, `*_tests.rs`, or
/// anything under a `tests/` directory.
fn is_test_file(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    stem == "tests"
        || stem.ends_with("_tests")
        || path.components().any(|c| c.as_os_str() == "tests")
}

/// Every `.rs` file at or below `path`.
fn rust_files(path: &Path, found: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            rust_files(&entry.unwrap().path(), found);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        found.push(path.to_path_buf());
    }
}

#[test]
fn every_non_test_source_file_opens_with_a_module_doc() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for root in SOURCE_ROOTS {
        rust_files(&workspace.join(root), &mut files);
    }
    assert!(
        files.len() > 100,
        "found only {} source files under {}",
        files.len(),
        workspace.display()
    );

    let undocumented: Vec<String> = files
        .iter()
        .filter(|path| !is_test_file(path.strip_prefix(workspace).unwrap()))
        .filter(|path| {
            !std::fs::read_to_string(path)
                .unwrap()
                .trim_start()
                .starts_with("//!")
        })
        .map(|path| path.strip_prefix(workspace).unwrap().display().to_string())
        .collect();
    assert!(
        undocumented.is_empty(),
        "source files without a leading `//!` module doc: {undocumented:?}"
    );
}

#[test]
fn test_files_are_told_from_source_files() {
    assert!(is_test_file(Path::new("granit-app/src/chat/tests.rs")));
    assert!(is_test_file(Path::new(
        "granit-core/src/agent/web_search_tests.rs"
    )));
    assert!(is_test_file(Path::new(
        "granit-app/src/note_view/tests/paste.rs"
    )));
    assert!(!is_test_file(Path::new("granit-core/src/cave/mod.rs")));
    assert!(!is_test_file(Path::new("granit-app/build.rs")));
}
