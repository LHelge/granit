//! Folder/note tree built from the cave's flat note and folder lists.
//!
//! The shape and ordering match the web explorer
//! (`src/app/explorer/tree_view/tree_model.rs`): within each level, folders
//! come first in case-insensitive path order, followed by notes in
//! case-insensitive relative-path order.

use std::collections::HashSet;

use gpui_kit::component::tree::TreeItem;
use granit_core::cave::{same_folder, DocumentMeta};

const FOLDER_ID_PREFIX: &str = "folder:";
const NOTE_ID_PREFIX: &str = "note:";

/// A node in the display tree.
#[derive(Clone, Debug)]
pub enum TreeNode {
    Note(DocumentMeta),
    Folder {
        name: String,
        /// Relative path from the cave root, e.g. `"projects/2026"`.
        path: String,
        children: Vec<TreeNode>,
    },
}

/// Build a display tree from the flat note list and folder paths.
///
/// Each `relative_path` like `"a/b/note.md"` is split on `/` to produce the
/// hierarchy. `folders` makes empty directories appear in the tree too.
pub fn build_tree(notes: Vec<DocumentMeta>, folders: Vec<String>) -> Vec<TreeNode> {
    let mut roots: Vec<TreeNode> = Vec::new();

    let mut sorted_folders = folders;
    sorted_folders.sort_by_key(|a| a.to_lowercase());
    for folder_path in sorted_folders {
        let parts: Vec<&str> = folder_path.split('/').collect();
        ensure_folder(&mut roots, &parts, 0);
    }

    let mut sorted = notes;
    sorted.sort_by(|a, b| {
        a.relative_path
            .to_lowercase()
            .cmp(&b.relative_path.to_lowercase())
    });
    for meta in sorted {
        let relative_path = meta.relative_path.clone();
        let parts: Vec<&str> = relative_path.split('/').collect();
        insert_node(&mut roots, &parts, 0, meta);
    }

    roots
}

/// Ensure a folder path exists in the tree, creating empty folder nodes as needed.
fn ensure_folder(nodes: &mut Vec<TreeNode>, parts: &[&str], depth: usize) {
    if depth >= parts.len() {
        return;
    }
    if let Some(children) = folder_children(nodes, parts, depth) {
        ensure_folder(children, parts, depth + 1);
    }
}

fn insert_node(nodes: &mut Vec<TreeNode>, parts: &[&str], depth: usize, meta: DocumentMeta) {
    if depth == parts.len().saturating_sub(1) {
        nodes.push(TreeNode::Note(meta));
        return;
    }
    if let Some(children) = folder_children(nodes, parts, depth) {
        insert_node(children, parts, depth + 1, meta);
    }
}

/// Return the children of the folder `parts[depth]` at this level, appending
/// a new empty folder node when it does not exist yet. Always `Some`; the
/// `Option` only saves matching the node a second time.
fn folder_children<'a>(
    nodes: &'a mut Vec<TreeNode>,
    parts: &[&str],
    depth: usize,
) -> Option<&'a mut Vec<TreeNode>> {
    let folder_name = parts[depth];
    let is_this_folder =
        |node: &TreeNode| matches!(node, TreeNode::Folder { name, .. } if name == folder_name);
    if !nodes.iter().any(is_this_folder) {
        nodes.push(TreeNode::Folder {
            name: folder_name.to_string(),
            path: parts[0..=depth].join("/"),
            children: Vec::new(),
        });
    }
    nodes.iter_mut().find_map(|node| match node {
        TreeNode::Folder { name, children, .. } if name == folder_name => Some(children),
        _ => None,
    })
}

/// What a tree item id refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind<'a> {
    /// A folder, by its cave-relative path.
    Folder(&'a str),
    /// A note, by its slug.
    Note(&'a str),
}

/// Decode a tree item id produced by [`to_tree_items`].
///
/// Folder and note ids carry a prefix because the Kit tree treats only items
/// with children as folders, so an empty folder is otherwise
/// indistinguishable from a note.
pub fn item_kind(id: &str) -> Option<ItemKind<'_>> {
    if let Some(path) = id.strip_prefix(FOLDER_ID_PREFIX) {
        Some(ItemKind::Folder(path))
    } else {
        id.strip_prefix(NOTE_ID_PREFIX).map(ItemKind::Note)
    }
}

/// The tree item id of the note `slug`.
pub fn note_item_id(slug: &str) -> String {
    format!("{NOTE_ID_PREFIX}{slug}")
}

/// The tree item id of the folder at `path`.
pub fn folder_item_id(path: &str) -> String {
    format!("{FOLDER_ID_PREFIX}{path}")
}

/// Convert the display tree into Kit tree items. Folders whose paths are in
/// `expanded` start expanded, the others collapsed.
pub fn to_tree_items(nodes: &[TreeNode], expanded: &HashSet<String>) -> Vec<TreeItem> {
    nodes
        .iter()
        .map(|node| to_tree_item(node, expanded))
        .collect()
}

fn to_tree_item(node: &TreeNode, expanded: &HashSet<String>) -> TreeItem {
    match node {
        TreeNode::Note(meta) => TreeItem::new(note_item_id(&meta.slug), meta.slug.clone()),
        TreeNode::Folder {
            name,
            path,
            children,
        } => TreeItem::new(folder_item_id(path), name.clone())
            .children(children.iter().map(|child| to_tree_item(child, expanded)))
            .expanded(expanded.contains(path)),
    }
}

/// The slugs of the notes the tree shows, top to bottom: every note that is
/// not inside a collapsed folder (`expanded` holds the open folders' paths).
pub fn visible_note_slugs(nodes: &[TreeNode], expanded: &HashSet<String>) -> Vec<String> {
    let mut slugs = Vec::new();
    collect_visible(nodes, expanded, &mut slugs);
    slugs
}

fn collect_visible(nodes: &[TreeNode], expanded: &HashSet<String>, slugs: &mut Vec<String>) {
    for node in nodes {
        match node {
            TreeNode::Note(meta) => slugs.push(meta.slug.clone()),
            TreeNode::Folder { path, children, .. } => {
                if expanded.contains(path) {
                    collect_visible(children, expanded, slugs);
                }
            }
        }
    }
}

/// The slugs of every note of the tree, top to bottom, collapsed folders
/// included.
pub fn all_note_slugs(nodes: &[TreeNode]) -> Vec<String> {
    let mut slugs = Vec::new();
    for node in nodes {
        match node {
            TreeNode::Note(meta) => slugs.push(meta.slug.clone()),
            TreeNode::Folder { children, .. } => slugs.extend(all_note_slugs(children)),
        }
    }
    slugs
}

/// The folders containing the cave-relative `relative_path`, outermost first:
/// `"a/b/note.md"` gives `["a", "a/b"]`.
pub fn ancestor_folders(relative_path: &str) -> Vec<String> {
    let mut folders = Vec::new();
    let mut end = 0;
    while let Some(ix) = relative_path[end..].find('/') {
        end += ix;
        folders.push(relative_path[..end].to_string());
        end += 1;
    }
    folders
}

/// The role a folder has in the cave's settings, which decides its icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderRole {
    /// An ordinary folder.
    #[default]
    Plain,
    /// The agent's brain folder (`AgentConfig::brain_folder`).
    Brain,
    /// The daily-note folder (`daily_note_folder`).
    Daily,
    /// The images folder (`AppConfig::images_folder`).
    Images,
}

impl FolderRole {
    /// The role's name, as the row's debug selector spells it.
    pub fn name(self) -> &'static str {
        match self {
            FolderRole::Plain => "plain",
            FolderRole::Brain => "brain",
            FolderRole::Daily => "daily",
            FolderRole::Images => "images",
        }
    }
}

/// The configured folders with a role, read once per explorer refresh.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpecialFolders {
    brain: Option<String>,
    daily: String,
    images: Option<String>,
}

impl SpecialFolders {
    /// The roles of the brain folder (`AgentConfig::brain_folder()`, the
    /// normalized setting), the daily-note folder (`daily_note_folder` as
    /// stored) and the images folder (`AppConfig::images_folder()`, the
    /// normalized setting).
    pub fn new(brain: Option<&str>, daily: &str, images: Option<&str>) -> Self {
        Self {
            brain: brain.map(str::to_string),
            daily: daily.to_string(),
            images: images.map(str::to_string),
        }
    }

    /// The role of the folder at the cave-relative `path`: the whole path
    /// must be the configured one ([`granit_core::cave::same_folder`], the
    /// rule the brain's review check uses), so neither a subfolder nor a
    /// nested folder of the same name matches, and blank or the cave root
    /// names none. When settings name the same folder, the brain wins, then
    /// the daily-note folder, then the images folder.
    pub fn role(&self, path: &str) -> FolderRole {
        let is = |folder: Option<&str>| folder.is_some_and(|folder| same_folder(path, folder));
        if is(self.brain.as_deref()) {
            FolderRole::Brain
        } else if is(Some(&self.daily)) {
            FolderRole::Daily
        } else if is(self.images.as_deref()) {
            FolderRole::Images
        } else {
            FolderRole::Plain
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_folders_match_the_whole_normalized_path() {
        let folders = SpecialFolders::new(Some("./Brain/"), "/Journal\\2026/", Some("assets/img"));
        assert_eq!(folders.role("Brain"), FolderRole::Brain);
        assert_eq!(folders.role("brain"), FolderRole::Brain, "any case");
        assert_eq!(folders.role("journal/2026"), FolderRole::Daily);
        assert_eq!(folders.role("Brain/sub"), FolderRole::Plain, "a subfolder");
        assert_eq!(folders.role("work/Brain"), FolderRole::Plain, "nested");
        assert_eq!(folders.role("Brainstorm"), FolderRole::Plain);
        assert_eq!(folders.role("Journal"), FolderRole::Plain, "a parent");
        assert_eq!(folders.role("Assets/IMG"), FolderRole::Images);
        assert_eq!(folders.role("assets"), FolderRole::Plain, "a parent");
        assert_eq!(
            folders.role("assets/img/x"),
            FolderRole::Plain,
            "a subfolder"
        );
        assert_eq!(
            folders.role(" Brain"),
            FolderRole::Plain,
            "a folder name is not trimmed, as in the review check"
        );

        let nested = SpecialFolders::new(Some("work/brain"), "Daily", None);
        assert_eq!(nested.role("work/brain"), FolderRole::Brain);
        assert_eq!(nested.role("brain"), FolderRole::Plain);
    }

    #[test]
    fn the_brain_wins_then_the_daily_notes_and_the_root_is_never_special() {
        let same = SpecialFolders::new(Some("notes"), "Notes/", Some("NOTES"));
        assert_eq!(same.role("notes"), FolderRole::Brain);
        let daily = SpecialFolders::new(None, "Notes/", Some("notes"));
        assert_eq!(daily.role("notes"), FolderRole::Daily);

        let none = SpecialFolders::new(None, "", None);
        assert_eq!(none.role("Daily"), FolderRole::Plain);
        assert_eq!(none.role(""), FolderRole::Plain);
        let root = SpecialFolders::new(Some("/"), ".", Some(""));
        assert_eq!(root.role(""), FolderRole::Plain);
        assert_eq!(root.role("Daily"), FolderRole::Plain);
    }

    fn note(slug: &str, relative_path: &str) -> DocumentMeta {
        DocumentMeta {
            slug: slug.into(),
            relative_path: relative_path.into(),
            icon: None,
            favorite: None,
            description: None,
        }
    }

    fn folder<'a>(nodes: &'a [TreeNode], path: &str) -> &'a [TreeNode] {
        nodes
            .iter()
            .find_map(|node| match node {
                TreeNode::Folder {
                    path: node_path,
                    children,
                    ..
                } if node_path == path => Some(children.as_slice()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing folder: {path}"))
    }

    fn note_slugs(nodes: &[TreeNode]) -> Vec<&str> {
        nodes
            .iter()
            .filter_map(|node| match node {
                TreeNode::Note(meta) => Some(meta.slug.as_str()),
                TreeNode::Folder { .. } => None,
            })
            .collect()
    }

    fn labels(nodes: &[TreeNode]) -> Vec<&str> {
        nodes
            .iter()
            .map(|node| match node {
                TreeNode::Note(meta) => meta.slug.as_str(),
                TreeNode::Folder { name, .. } => name.as_str(),
            })
            .collect()
    }

    #[test]
    fn all_note_slugs_list_every_note_in_tree_order() {
        let nodes = build_tree(
            vec![
                note("z", "z.md"),
                note("b", "sub/b.md"),
                note("c", "sub/deep/c.md"),
            ],
            vec!["empty".into()],
        );
        assert_eq!(all_note_slugs(&nodes), ["b", "c", "z"]);
    }

    #[test]
    fn build_tree_creates_missing_folder_hierarchy_from_notes() {
        let tree = build_tree(
            vec![note("deep-note", "projects/2026/deep-note.md")],
            vec![],
        );
        let children = folder(folder(&tree, "projects"), "projects/2026");
        assert_eq!(note_slugs(children), vec!["deep-note"]);
    }

    #[test]
    fn build_tree_keeps_empty_folders_from_folder_list() {
        let tree = build_tree(vec![], vec!["empty/subfolder".into()]);
        let children = folder(folder(&tree, "empty"), "empty/subfolder");
        assert!(children.is_empty());
    }

    #[test]
    fn build_tree_places_folders_before_notes() {
        let tree = build_tree(
            vec![note("alpha", "alpha.md"), note("child", "zeta/child.md")],
            vec!["zeta".into()],
        );
        assert_eq!(labels(&tree), vec!["zeta", "alpha"]);
    }

    #[test]
    fn build_tree_sorts_folders_case_insensitively() {
        let tree = build_tree(vec![], vec!["beta".into(), "Alpha".into(), "gamma".into()]);
        assert_eq!(labels(&tree), vec!["Alpha", "beta", "gamma"]);
    }

    #[test]
    fn build_tree_sorts_notes_case_insensitively_within_a_folder() {
        let tree = build_tree(
            vec![
                note("Zulu", "projects/Zulu.md"),
                note("alpha", "projects/alpha.md"),
                note("Bravo", "projects/Bravo.md"),
            ],
            vec![],
        );
        assert_eq!(
            note_slugs(folder(&tree, "projects")),
            vec!["alpha", "Bravo", "Zulu"]
        );
    }

    #[test]
    fn build_tree_of_empty_cave_is_empty() {
        assert!(build_tree(vec![], vec![]).is_empty());
    }

    #[test]
    fn tree_items_carry_kind_in_their_ids() {
        let tree = build_tree(
            vec![note("child", "projects/child.md")],
            vec!["projects".into(), "empty".into()],
        );
        let items = to_tree_items(&tree, &HashSet::new());

        let ids: Vec<&str> = items.iter().map(|item| item.id.as_ref()).collect();
        assert_eq!(ids, vec!["folder:empty", "folder:projects"]);
        assert_eq!(
            item_kind(&items[0].id),
            Some(ItemKind::Folder("empty")),
            "an empty folder stays a folder"
        );
        assert!(!items[0].is_expanded());

        let child = &items[1].children[0];
        assert_eq!(child.label.as_ref(), "child");
        assert_eq!(item_kind(&child.id), Some(ItemKind::Note("child")));
    }

    #[test]
    fn tree_items_keep_expanded_folders_expanded() {
        let tree = build_tree(
            vec![note("deep", "a/b/deep.md")],
            vec!["a".into(), "a/b".into()],
        );
        let expanded = HashSet::from(["a".to_string()]);
        let items = to_tree_items(&tree, &expanded);
        assert!(items[0].is_expanded());
        assert!(!items[0].children[0].is_expanded());
    }

    #[test]
    fn item_kind_rejects_unknown_ids() {
        assert_eq!(item_kind("other"), None);
    }

    #[test]
    fn visible_note_slugs_follow_the_tree_and_skip_collapsed_folders() {
        let tree = build_tree(
            vec![
                note("root-note", "root-note.md"),
                note("child", "projects/child.md"),
                note("deep", "projects/2026/deep.md"),
            ],
            vec!["projects".into(), "projects/2026".into()],
        );
        assert_eq!(visible_note_slugs(&tree, &HashSet::new()), ["root-note"]);
        let expanded = HashSet::from(["projects".to_string()]);
        assert_eq!(
            visible_note_slugs(&tree, &expanded),
            ["child", "root-note"],
            "folders come before the notes of their level"
        );
        let expanded = HashSet::from(["projects".to_string(), "projects/2026".to_string()]);
        assert_eq!(
            visible_note_slugs(&tree, &expanded),
            ["deep", "child", "root-note"]
        );
    }

    #[test]
    fn ancestor_folders_lists_every_enclosing_folder() {
        assert_eq!(ancestor_folders("a/b/note.md"), vec!["a", "a/b"]);
        assert!(ancestor_folders("note.md").is_empty());
    }
}
