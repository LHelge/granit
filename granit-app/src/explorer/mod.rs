//! The sidebar explorer: the cave's folders and notes as a tree.
//!
//! The tree mirrors the core's note and folder lists and rebuilds itself on
//! every [`CaveEvent`], keeping expanded folders expanded and the open note
//! selected. The lists are read on the background executor
//! ([`cave_ops::list_tree`]), so the tree changes when the read lands, a
//! moment after the event; a newer refresh drops an older one. Selecting a note emits [`ExplorerEvent::OpenNote`]; the
//! workspace opens it and reports the open note back with
//! [`Explorer::set_active`]. Folders and notes are created, renamed
//! (inline), moved (drag and drop) and deleted through [`crate::cave_ops`].
//!
//! Notes can also be selected several at a time, as in the Tauri app
//! ([`Explorer::click_note`]): Ctrl/Cmd-click toggles a note in the
//! selection without opening it, Shift-click selects the range from the
//! last clicked note in the order the tree shows, and a plain click selects
//! just the clicked note. Dragging a note of a multi-selection moves every
//! selected note, and "Delete" on one deletes them all. Folders are not
//! part of the selection.

mod row;
pub mod tree_model;

use std::collections::{HashMap, HashSet};

use gpui::{
    div, App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    Modifiers, ParentElement, Render, SharedString, Styled, Subscription, Task, Window,
};
use gpui_kit::component::{
    input::{InputEvent, InputState},
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    tree::{tree, TreeEntry, TreeEvent, TreeState},
    ActiveTheme, Icon,
};
use granit_core::cave::{ancestor_folders, entry_name, path_below_folder, CaveError, DocumentMeta};
use log::warn;

use crate::assets::{note_icon_path, AppIcon};
use crate::cave_ops;
use crate::config_ops::{ConfigEvent, ConfigEvents};
use crate::events::{CaveEvent, CaveEvents};
use crate::ui;
use tree_model::{
    build_tree, item_kind, note_item_id, to_tree_items, visible_note_slugs, FolderRole, ItemKind,
    SpecialFolders, TreeNode,
};

/// How a click on a note row changes the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClickKind {
    /// A plain click: select only this note (and open it).
    #[default]
    Plain,
    /// Ctrl/Cmd-click: add or remove this note, without opening it.
    Toggle,
    /// Shift-click: select the range from the last clicked note (and open
    /// it).
    Extend,
}

impl ClickKind {
    /// The kind of a click made with `modifiers` held. Ctrl and Cmd both
    /// toggle on every platform, as in the Tauri app.
    pub fn from_modifiers(modifiers: Modifiers) -> Self {
        if modifiers.control || modifiers.platform {
            ClickKind::Toggle
        } else if modifiers.shift {
            ClickKind::Extend
        } else {
            ClickKind::Plain
        }
    }
}

/// What the explorer asks of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExplorerEvent {
    /// The user selected this note.
    OpenNote(String),
}

/// A tree entry that can be renamed, moved or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A note, by slug.
    Note(String),
    /// A folder, by its cave-relative path.
    Folder(String),
}

impl Entry {
    fn from_item_id(id: &str) -> Option<Self> {
        match item_kind(id)? {
            ItemKind::Note(slug) => Some(Entry::Note(slug.to_string())),
            ItemKind::Folder(path) => Some(Entry::Folder(path.to_string())),
        }
    }

    /// The name shown in the tree (and edited by a rename).
    fn name(&self) -> &str {
        match self {
            Entry::Note(slug) => slug,
            Entry::Folder(path) => entry_name(path),
        }
    }
}

/// The entry being renamed inline, with its text input.
struct Rename {
    entry: Entry,
    input: Entity<InputState>,
    _events: Subscription,
}

pub struct Explorer {
    tree: Entity<TreeState>,
    /// The cave's notes by slug, for the row icons and favorite stars.
    notes: HashMap<String, DocumentMeta>,
    /// The notes whose agent changes wait for review, by slug.
    pending: HashSet<String>,
    /// The brain and daily-note folders of the settings, for their icons.
    special: SpecialFolders,
    /// The display tree the rows were built from, for the visible order of
    /// the notes.
    nodes: Vec<TreeNode>,
    /// Paths of the folders shown expanded.
    expanded: HashSet<String>,
    /// The selected notes, by slug.
    selection: HashSet<String>,
    /// The note a Shift-click range starts from: the last one clicked.
    anchor: Option<String>,
    /// The note open in the main area.
    active: Option<String>,
    rename: Option<Rename>,
    /// The last failed operation, shown under the tree.
    error: Option<SharedString>,
    /// Whether a cave is open.
    cave_open: bool,
    /// The refresh in flight; replacing it cancels the older one.
    _refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ExplorerEvent> for Explorer {}

impl Explorer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let subscriptions = vec![
            cx.observe(&tree, |this, tree, cx| this.follow_selection(&tree, cx)),
            cx.subscribe(&tree, |this, _, event: &TreeEvent, _| match event {
                TreeEvent::Expanded(id) | TreeEvent::Collapsed(id) => {
                    if let Some(ItemKind::Folder(path)) = item_kind(id) {
                        if matches!(event, TreeEvent::Expanded(_)) {
                            this.expanded.insert(path.to_string());
                        } else {
                            this.expanded.remove(path);
                        }
                    }
                }
            }),
            cx.subscribe(&CaveEvents::entity(cx), |this, _, event, cx| {
                if *event == CaveEvent::Opened {
                    this.expanded.clear();
                    this.selection.clear();
                    this.anchor = None;
                    this.active = None;
                    this.rename = None;
                    this.error = None;
                }
                this.refresh(cx);
            }),
            // A changed brain, daily-note or images folder moves their icons.
            cx.subscribe(&ConfigEvents::entity(cx), |this, _, _: &ConfigEvent, cx| {
                this.read_special_folders(cx);
            }),
        ];
        let mut this = Self {
            tree,
            notes: HashMap::new(),
            pending: HashSet::new(),
            special: SpecialFolders::default(),
            nodes: Vec::new(),
            expanded: HashSet::new(),
            selection: HashSet::new(),
            anchor: None,
            active: None,
            rename: None,
            error: None,
            cave_open: false,
            _refresh: None,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    /// Reread the cave's notes and folders on the background executor, then
    /// rebuild the tree ([`Self::show_tree`]). Replacing `_refresh` drops
    /// (cancels) a refresh still running, so an older result, a previous
    /// cave's included, never lands after a newer one.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = cave_ops::list_tree(cx);
        self._refresh = Some(cx.spawn(async move |this, cx| {
            let result = query.await;
            this.update(cx, |this, cx| match result {
                Ok(cave_ops::CaveTree { notes, folders }) => this.show_tree(notes, folders, cx),
                Err(CaveError::NoCaveOpen) => this.show_tree(Vec::new(), Vec::new(), cx),
                Err(err) => {
                    // The tree shown stays as it was.
                    warn!("Could not list notes: {err}");
                    this.error = Some(format!("Could not list notes: {err}").into());
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Rebuild the tree from `notes` and `folders`, keeping expansion, the
    /// selection of the open note and an inline rename in progress.
    fn show_tree(
        &mut self,
        notes: Vec<DocumentMeta>,
        folders: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.cave_open = crate::host::Host::cave_path(cx).is_some();
        // Folders that no longer exist stop being expanded.
        self.expanded.retain(|path| folders.contains(path));
        self.notes = notes
            .iter()
            .map(|meta| (meta.slug.clone(), meta.clone()))
            .collect();
        // Notes that are gone leave the selection.
        self.selection.retain(|slug| self.notes.contains_key(slug));
        if self
            .anchor
            .as_ref()
            .is_some_and(|slug| !self.notes.contains_key(slug))
        {
            self.anchor = None;
        }
        self.pending = crate::review_ops::pending_summary(cx)
            .into_iter()
            .map(|entry| entry.slug)
            .collect();
        self.nodes = build_tree(notes, folders);
        let items = to_tree_items(&self.nodes, &self.expanded);
        self.tree.update(cx, |tree, cx| tree.set_items(items, cx));
        self.select_active(cx);
        self.read_special_folders(cx);
    }

    /// Read the brain, daily-note and images folders from the config (once, not per
    /// row) and redraw.
    fn read_special_folders(&mut self, cx: &mut Context<Self>) {
        self.special = {
            let core = crate::host::Host::core(cx);
            let config = core.lock_config();
            SpecialFolders::new(
                config.agent.brain_folder().as_deref(),
                &config.daily_note_folder,
                config.images_folder().as_deref(),
            )
        };
        cx.notify();
    }

    /// The role of the folder at `path`, which picks its icon.
    fn folder_role(&self, path: &str) -> FolderRole {
        self.special.role(path)
    }

    /// The note open in the main area changed: select it, expanding the
    /// folders above it.
    pub fn set_active(&mut self, slug: Option<String>, cx: &mut Context<Self>) {
        // A selection of one note (a plain click) follows the open note; a
        // multi-selection stays until the next plain click.
        if self.selection.len() <= 1 {
            self.selection = slug.iter().cloned().collect();
            self.anchor = slug.clone();
        }
        self.active = slug;
        self.select_active(cx);
        cx.notify();
    }

    /// The selected tree entry.
    #[cfg(test)]
    pub fn selected(&self, cx: &App) -> Option<Entry> {
        let tree = self.tree.read(cx);
        Entry::from_item_id(&tree.selected_item()?.id)
    }

    /// The entry being renamed, and the text typed so far.
    #[cfg(test)]
    pub fn renaming(&self, cx: &App) -> Option<(Entry, SharedString)> {
        let rename = self.rename.as_ref()?;
        Some((rename.entry.clone(), rename.input.read(cx).value()))
    }

    /// The last error, if the last operation failed.
    #[cfg(test)]
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    /// The labels of the visible rows, indented two spaces per level, for
    /// tests.
    #[cfg(test)]
    pub fn visible_rows(&self, cx: &App) -> Vec<String> {
        let tree = self.tree.read(cx);
        (0..)
            .map_while(|ix| tree.entry(ix))
            .map(|entry| format!("{}{}", "  ".repeat(entry.depth()), entry.item().label))
            .collect()
    }

    /// The icon and favorite star each visible note row shows, by slug, for
    /// tests.
    #[cfg(test)]
    pub fn note_decorations(&self, cx: &App) -> Vec<(String, row::NoteDecoration)> {
        let tree = self.tree.read(cx);
        (0..)
            .map_while(|ix| tree.entry(ix))
            .filter_map(|entry| match item_kind(&entry.item().id)? {
                ItemKind::Note(slug) => {
                    Some((slug.to_string(), row::note_decoration(self.notes.get(slug))))
                }
                ItemKind::Folder(_) => None,
            })
            .collect()
    }

    /// Select the visible row `ix`, as a click or the arrow keys do, for
    /// tests.
    #[cfg(test)]
    pub fn select_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.tree
            .update(cx, |tree, cx| tree.set_selected_index(Some(ix), cx));
    }

    fn select_active(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.active.clone() else {
            self.tree
                .update(cx, |tree, cx| tree.set_selected_index(None, cx));
            return;
        };
        if let Some(meta) = self.notes.get(&slug) {
            self.expanded.extend(ancestor_folders(&meta.relative_path));
        }
        let id = SharedString::from(note_item_id(&slug));
        self.tree.update(cx, |tree, cx| {
            tree.reveal_item(&id, gpui::ScrollStrategy::Center, cx);
            let ix = tree.index_of(&id);
            tree.set_selected_index(ix, cx);
        });
    }

    /// A note selected in the tree (click or arrow keys) opens it.
    fn follow_selection(&mut self, tree: &Entity<TreeState>, cx: &mut Context<Self>) {
        let Some(Entry::Note(slug)) = tree
            .read(cx)
            .selected_item()
            .and_then(|item| Entry::from_item_id(&item.id))
        else {
            return;
        };
        if self.active.as_deref() != Some(slug.as_str()) {
            // The arrow keys move a plain selection; a click has already
            // updated the selection in `click_note`.
            if !self.selection.contains(&slug) {
                self.selection = HashSet::from([slug.clone()]);
                self.anchor = Some(slug.clone());
            }
            cx.emit(ExplorerEvent::OpenNote(slug));
        }
    }

    /// Whether the row of `entry` gets the review dot: a note whose agent
    /// changes wait for review, or a collapsed folder with such a note
    /// anywhere below it (an expanded folder shows the notes themselves).
    fn marks_review(&self, entry: &Entry, expanded: bool) -> bool {
        match entry {
            Entry::Note(slug) => self.pending.contains(slug),
            Entry::Folder(path) => {
                !expanded
                    && self.pending.iter().any(|slug| {
                        self.notes.get(slug).is_some_and(|meta| {
                            path_below_folder(&meta.relative_path, path)
                                .is_some_and(|rest| !rest.is_empty())
                        })
                    })
            }
        }
    }

    /// The first note in the tree's order (collapsed folders included)
    /// whose agent changes wait for review.
    pub fn first_pending(&self) -> Option<String> {
        tree_model::all_note_slugs(&self.nodes)
            .into_iter()
            .find(|slug| self.pending.contains(slug))
    }

    /// The notes of the tree in the order it shows them, leaving out those
    /// in collapsed folders.
    fn visible_notes(&self) -> Vec<String> {
        visible_note_slugs(&self.nodes, &self.expanded)
    }

    /// Apply a click of `kind` on the note `slug` to the selection, and say
    /// whether the click goes on to open the note: a plain or Shift-click
    /// does, a Ctrl/Cmd-click only toggles the note in the selection.
    pub fn click_note(&mut self, slug: &str, kind: ClickKind, cx: &mut Context<Self>) -> bool {
        cx.notify();
        match kind {
            ClickKind::Toggle => {
                if !self.selection.remove(slug) {
                    self.selection.insert(slug.to_string());
                }
                self.anchor = Some(slug.to_string());
                false
            }
            ClickKind::Extend => {
                let order = self.visible_notes();
                let range = self.anchor.as_ref().and_then(|anchor| {
                    let from = order.iter().position(|s| s == anchor)?;
                    let to = order.iter().position(|s| s == slug)?;
                    Some(from.min(to)..=from.max(to))
                });
                match range {
                    // The anchor stays, so the next Shift-click redraws the
                    // range from the same note.
                    Some(range) => self.selection = order[range].iter().cloned().collect(),
                    // No anchor in view: like a plain click.
                    None => self.select_only(slug),
                }
                true
            }
            ClickKind::Plain => {
                self.select_only(slug);
                true
            }
        }
    }

    fn select_only(&mut self, slug: &str) {
        self.selection = HashSet::from([slug.to_string()]);
        self.anchor = Some(slug.to_string());
    }

    /// Drop a spent multi-selection: only the open note stays selected.
    fn reset_selection(&mut self) {
        self.selection = self.active.iter().cloned().collect();
        self.anchor = self.active.clone();
    }

    /// The selected notes, in the tree's order, for tests.
    #[cfg(test)]
    pub fn selected_notes(&self) -> Vec<String> {
        self.visible_notes()
            .into_iter()
            .filter(|slug| self.selection.contains(slug))
            .collect()
    }

    /// Whether the note `slug` is part of a selection of several notes:
    /// then dragging or deleting it acts on all of them.
    fn in_multi_selection(&self, slug: &str) -> bool {
        self.selection.len() > 1 && self.selection.contains(slug)
    }

    /// The notes an action on the note `slug` applies to: the selected
    /// notes in the tree's order when `slug` is one of several selected,
    /// else just `slug`. Selected notes hidden in a collapsed folder are
    /// left out, as in the Tauri app.
    pub fn notes_for(&self, slug: &str) -> Vec<String> {
        if self.in_multi_selection(slug) {
            self.visible_notes()
                .into_iter()
                .filter(|s| self.selection.contains(s))
                .collect()
        } else {
            vec![slug.to_string()]
        }
    }

    /// What dragging `entry` moves: a folder alone, a note with the rest of
    /// its multi-selection ([`Self::notes_for`]).
    pub fn dragged_entries(&self, entry: &Entry) -> Vec<Entry> {
        match entry {
            Entry::Note(slug) => self.notes_for(slug).into_iter().map(Entry::Note).collect(),
            Entry::Folder(_) => vec![entry.clone()],
        }
    }

    /// Show the result of an operation: clear the error line on success,
    /// show it on failure.
    fn report<T>(&mut self, action: &str, result: Result<T, CaveError>) -> Option<T> {
        match result {
            Ok(value) => {
                self.error = None;
                Some(value)
            }
            Err(err) => {
                warn!("{action} failed: {err}");
                self.error = Some(format!("{action} failed: {err}").into());
                None
            }
        }
    }

    /// Create a note in `folder` (`None`: the cave root), open it and start
    /// renaming it.
    pub fn new_note(
        &mut self,
        folder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_note_from(folder, None, window, cx);
    }

    /// Create a note in `folder` (`None`: the cave root) from the note
    /// template `template` (`None`: empty), open it and start renaming it.
    pub fn new_note_from(
        &mut self,
        folder: Option<String>,
        template: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = cave_ops::create_note(folder.as_deref(), template.as_deref(), cx);
        if let Some(meta) = self.report("Creating the note", result) {
            self.expanded.extend(ancestor_folders(&meta.relative_path));
            cx.emit(ExplorerEvent::OpenNote(meta.slug.clone()));
            self.start_rename(Entry::Note(meta.slug), window, cx);
        }
        cx.notify();
    }

    /// Create a folder in `parent` (`None`: the cave root) and start renaming
    /// it.
    pub fn new_folder(
        &mut self,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = cave_ops::create_folder(parent.as_deref(), cx);
        if let Some(path) = self.report("Creating the folder", result) {
            self.expanded.extend(parent);
            self.refresh(cx);
            self.start_rename(Entry::Folder(path), window, cx);
        }
        cx.notify();
    }

    /// Replace `entry`'s row with a text input holding its name. Enter or
    /// leaving the input renames it, Escape cancels.
    pub fn start_rename(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let name = entry.name().to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_rename(cx);
            }
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.rename = Some(Rename {
            entry,
            input,
            _events: events,
        });
        cx.notify();
    }

    /// Stop renaming without changing anything.
    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.rename = None;
        cx.notify();
    }

    /// Rename the entry to the typed name; an empty or unchanged name
    /// changes nothing.
    pub fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        let new_name = rename.input.read(cx).value().trim().to_string();
        cx.notify();
        if new_name.is_empty() || new_name == rename.entry.name() {
            return;
        }
        match rename.entry {
            Entry::Note(slug) => {
                let result = cave_ops::rename_note(&slug, &new_name, cx);
                self.report("Renaming the note", result);
            }
            Entry::Folder(path) => {
                let result = cave_ops::rename_folder(&path, &new_name, cx);
                if let Some(new_path) = self.report("Renaming the folder", result) {
                    self.follow_folder(&path, &new_path, cx);
                }
            }
        }
    }

    /// Delete `entry` (a folder with everything in it).
    pub fn delete(&mut self, entry: Entry, cx: &mut Context<Self>) {
        match entry {
            Entry::Note(slug) => {
                let result = cave_ops::delete_note(&slug, cx);
                self.report("Deleting the note", result);
            }
            Entry::Folder(path) => {
                let result = cave_ops::delete_folder(&path, cx);
                self.report("Deleting the folder", result);
            }
        }
        cx.notify();
    }

    /// Delete the notes `slugs` (a multi-selection, without asking, like a
    /// single note). The selection is spent.
    pub fn delete_notes(&mut self, slugs: Vec<String>, cx: &mut Context<Self>) {
        if let [slug] = slugs.as_slice() {
            return self.delete(Entry::Note(slug.clone()), cx);
        }
        let result = cave_ops::delete_notes(&slugs, cx);
        self.report("Deleting the notes", result);
        self.reset_selection();
        cx.notify();
    }

    /// Move the dragged `entries` into `folder` (`None`: the cave root):
    /// one note or folder, or the notes of a multi-selection, which is then
    /// spent.
    pub fn move_entries(
        &mut self,
        entries: Vec<Entry>,
        folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let [entry] = entries.as_slice() {
            return self.move_entry(entry.clone(), folder, cx);
        }
        let slugs: Vec<String> = entries
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Note(slug) => Some(slug),
                Entry::Folder(_) => None,
            })
            .collect();
        let result = cave_ops::move_notes(&slugs, folder.as_deref(), cx);
        self.report("Moving the notes", result);
        self.reset_selection();
        self.expanded.extend(folder);
        self.refresh(cx);
    }

    /// Move `entry` into `folder` (`None`: the cave root).
    pub fn move_entry(&mut self, entry: Entry, folder: Option<String>, cx: &mut Context<Self>) {
        match entry {
            Entry::Note(slug) => {
                let result = cave_ops::move_note(&slug, folder.as_deref(), cx);
                if self.report("Moving the note", result).is_some() {
                    self.expanded.extend(folder.clone());
                    self.refresh(cx);
                }
            }
            Entry::Folder(path) => {
                let result = cave_ops::move_folder(&path, folder.as_deref(), cx);
                if let Some(new_path) = self.report("Moving the folder", result) {
                    self.expanded.extend(folder.clone());
                    self.follow_folder(&path, &new_path, cx);
                }
            }
        }
        cx.notify();
    }

    /// Keep a renamed or moved folder (and its subfolders) expanded.
    fn follow_folder(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        let moved: Vec<(String, String)> = self
            .expanded
            .iter()
            .filter_map(|path| {
                let new_path = match path_below_folder(path, old)? {
                    "" => new.to_string(),
                    rest => format!("{new}/{rest}"),
                };
                Some((path.clone(), new_path))
            })
            .collect();
        for (path, new_path) in moved {
            self.expanded.remove(&path);
            self.expanded.insert(new_path);
        }
        self.refresh(cx);
    }

    /// The items of a "New note from template" menu: one per template
    /// offered for new notes ([`cave_ops::templates_for_new_notes`]), each
    /// creating a note from it in `folder` (`None`: the cave root).
    fn template_items(
        this: gpui::WeakEntity<Self>,
        folder: Option<String>,
        menu: PopupMenu,
        cx: &App,
    ) -> PopupMenu {
        let templates = match cave_ops::templates_for_new_notes(cx) {
            Ok(templates) => templates,
            Err(err) => {
                warn!("Could not list the templates: {err}");
                Vec::new()
            }
        };
        if templates.is_empty() {
            return menu.item(PopupMenuItem::new("No templates yet").disabled(true));
        }
        templates.into_iter().fold(menu, |menu, template| {
            let this = this.clone();
            let folder = folder.clone();
            let slug = template.slug.clone();
            menu.item(
                PopupMenuItem::new(template.slug)
                    .icon(Icon::default().path(note_icon_path(template.icon.as_deref())))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| {
                            this.new_note_from(folder.clone(), Some(slug.clone()), window, cx)
                        })
                        .ok();
                    }),
            )
        })
    }

    /// The context menu of a tree entry.
    fn context_menu(
        this: gpui::WeakEntity<Self>,
        entry: &TreeEntry,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let Some(target) = Entry::from_item_id(&entry.item().id) else {
            return menu;
        };
        let action = |f: fn(&mut Self, Entry, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            let target = target.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| f(this, target.clone(), window, cx))
                    .ok();
            }
        };
        let rename = PopupMenuItem::new("Rename").on_click(action(|this, entry, window, cx| {
            this.start_rename(entry, window, cx)
        }));
        match &target {
            Entry::Note(slug) => {
                // On a note of a multi-selection, delete acts on all of it.
                let count = this
                    .upgrade()
                    .map_or(1, |explorer| explorer.read(cx).notes_for(slug).len());
                let label = if count > 1 {
                    format!("Delete {count} notes")
                } else {
                    "Delete note".to_string()
                };
                menu.item(rename)
                    .item(
                        PopupMenuItem::new(label).on_click(action(|this, entry, _, cx| {
                            if let Entry::Note(slug) = entry {
                                let slugs = this.notes_for(&slug);
                                this.delete_notes(slugs, cx);
                            }
                        })),
                    )
            }
            Entry::Folder(path) => menu
                .item(PopupMenuItem::new("New note here").on_click(action(
                    |this, entry, window, cx| {
                        if let Entry::Folder(path) = entry {
                            this.new_note(Some(path), window, cx);
                        }
                    },
                )))
                .item(PopupMenuItem::submenu("New note here from template", {
                    let folder = Some(path.clone());
                    let this = this.clone();
                    PopupMenu::build(window, cx, move |menu, _, cx| {
                        Self::template_items(this.clone(), folder.clone(), menu, cx)
                    })
                }))
                .item(PopupMenuItem::new("New folder here").on_click(action(
                    |this, entry, window, cx| {
                        if let Entry::Folder(path) = entry {
                            this.new_folder(Some(path), window, cx);
                        }
                    },
                )))
                .item(rename)
                .item(
                    PopupMenuItem::new("Delete folder")
                        .on_click(action(|this, entry, _, cx| this.delete(entry, cx))),
                ),
        }
    }

    /// The context menu of the empty space around the tree's rows (the rows
    /// have their own, [`Self::context_menu`]): new notes and folders in the
    /// cave root, as the Tauri app's.
    fn root_menu(
        this: gpui::WeakEntity<Self>,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let action = |f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| f(this, window, cx)).ok();
            }
        };
        menu.item(
            PopupMenuItem::new("New note")
                .on_click(action(|this, window, cx| this.new_note(None, window, cx))),
        )
        .item(PopupMenuItem::submenu("New note from template", {
            let this = this.clone();
            PopupMenu::build(window, cx, move |menu, _, cx| {
                Self::template_items(this.clone(), None, menu, cx)
            })
        }))
        .item(
            PopupMenuItem::new("New folder")
                .on_click(action(|this, window, cx| this.new_folder(None, window, cx))),
        )
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::panel_header("Notes", cx)
            .child(
                ui::icon_button("new-note", AppIcon::FilePlus, "New note")
                    .on_click(cx.listener(|this, _, window, cx| this.new_note(None, window, cx))),
            )
            .child({
                let this = cx.entity().downgrade();
                ui::icon_button(
                    "new-note-from-template",
                    AppIcon::NotepadTextDashed,
                    "New note from template",
                )
                .dropdown_menu(move |menu, _, cx| {
                    Self::template_items(this.clone(), None, menu, cx)
                })
            })
            .child(
                ui::icon_button("new-folder", AppIcon::FolderPlus, "New folder")
                    .on_click(cx.listener(|this, _, window, cx| this.new_folder(None, window, cx))),
            )
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.cave_open {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let danger = theme.danger;
        let this = cx.entity().downgrade();
        let render_row = row::renderer(this.clone());
        let tree = tree(&self.tree, render_row).context_menu({
            let this = this.clone();
            move |_, entry, menu, window, cx| {
                Self::context_menu(this.clone(), entry, menu, window, cx)
            }
        });
        let body = if self.notes.is_empty() && self.tree.read(cx).entry(0).is_none() {
            crate::panels::empty_message("No notes. Create one with the buttons above.", cx)
                .into_any_element()
        } else {
            tree.into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_header(cx))
            .child(
                div()
                    .id("explorer-tree")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    // Dropping on the empty space below the tree moves to
                    // the cave root; rows handle drops onto folders.
                    .on_drop(cx.listener(|this, dragged: &row::DraggedEntry, _, cx| {
                        this.move_entries(dragged.entries.clone(), None, cx);
                    }))
                    .debug_selector(|| "explorer-tree".into())
                    .child(body)
                    // A right-click there offers new notes and folders in
                    // the root; a row's own menu takes its right-clicks.
                    .context_menu(move |menu, window, cx| {
                        Self::root_menu(this.clone(), menu, window, cx)
                    }),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_size(ui::TEXT_UI)
                    .text_color(danger)
                    .child(error)
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
