//! The root view of the main window: the sidebar with the calendar and the
//! explorer or another panel, and the main area with the open note.
//!
//! The workspace owns the open note: it opens what the explorer and the
//! panels ask for, tells the core (for the agent's tools), the explorer
//! (for the selection) and the calendar, and follows renames and deletions
//! announced as [`CaveEvent`]s. An icon rail at the window's left edge
//! switches the sidebar between its [`SidebarTab`]s: the explorer,
//! [`SearchPanel`], [`TodosPanel`], [`TagsPanel`], [`FavoritesPanel`],
//! [`TemplatesPanel`] and [`AgentFilesPanel`] ([`Workspace::show_tab`]; the
//! sidebar shows the [`CalendarPanel`] below the selected one; the search key
//! jumps to the search box). A note template opens in the same editor with
//! [`Workspace::open_template`], an agent skill or task with
//! [`Workspace::open_agent_doc`]. A new sidebar panel becomes a field here, a
//! [`SidebarTab`] and an arm in [`Workspace::render_panel`]; the main area is
//! [`NoteView`], the note editor. Panels open a note with
//! [`Workspace::open_note`], or at a heading, line or offset with
//! [`Workspace::open_note_at`]; a todo is toggled by
//! [`Workspace::toggle_todo`], which writes the open note's pending edits
//! first. The agent chat
//! ([`ChatPanel`]) sits right of the main area while it is shown
//! ([`ToggleChat`]); its visibility is kept in the cave's config
//! (`agent_panel.visible`). The sidebar can be hidden ([`ToggleSidebar`];
//! the rail stays and is the way back) and resized by its right edge
//! ([`PanelResize`]), both kept in the cave's `sidebar` config; its footer
//! counts the cave's notes. The settings ([`SettingsView`],
//! [`ToggleSettings`]) replace the note in the main area while they are
//! open; opening a note or another cave closes them.
//!
//! Restores from a backup run here ([`Workspace::restore_backup`], asked for
//! with [`backup_ops::request_restore`] by the settings' Backup page or the
//! [`DisasterRestore`] view the no-cave screen offers), because they end
//! with opening the restored cave.

use std::path::PathBuf;

use gpui::PromptLevel;
use gpui::{
    div, prelude::FluentBuilder as _, px, App, AppContext as _, Context, Entity, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, WeakEntity, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex,
    resizable::HandleEdge,
    tooltip::Tooltip,
    v_flex, ActiveTheme, Icon, IconName, Sizable,
};
use granit_core::backup::RestoreRequest;
use granit_types::{RestoreTarget, TodoItem};
use log::warn;

use crate::agent_ops;
use crate::assets::{AppIcon, APP_LOGO};
use crate::backup_ops::{self, BackupEvent, BackupOps, RestoreOutcome, Running};
use crate::cave_ops::{self, LeaveError};
use crate::chat::{ChatEvent, ChatPanel};
use crate::chat_ops;
use crate::config_ops::{self, ConfigEvent, ConfigEvents};
use crate::disaster_restore::{DisasterRestore, DisasterRestoreEvent};
use crate::events::{AgentDocKind, CaveEvent, CaveEvents};
use crate::explorer::{Explorer, ExplorerEvent};
use crate::host::Host;
use crate::note_view::{
    DocKind, DocRef, FlushOutcome, NoteView, NoteViewEvent, PresentNote, Reveal,
};
use crate::panels::{
    AgentFilesPanel, CalendarPanel, FavoritesPanel, PanelEvent, SearchPanel, SidebarTab, TagsPanel,
    TemplatesPanel, TodosPanel,
};
use crate::present_ops;
use crate::resize::PanelResize;
use crate::review_ops;
use crate::settings::{SettingsEvent, SettingsView};
use crate::theme;
use crate::ui;

// The first line of each action's doc comment is its description in the
// keyboard-shortcuts dialog (`shortcuts.rs`).
gpui_kit::actions!(
    granit,
    [
        /// Open a cave.
        OpenCave,
        /// Show or hide the agent chat.
        ToggleChat,
        /// Show or hide the sidebar.
        ToggleSidebar,
        /// Open or close the settings.
        ToggleSettings,
        /// Search the notes.
        SearchNotes
    ]
);

/// The narrowest and widest width of the sidebar's panel column.
pub const SIDEBAR_MIN_WIDTH: f32 = 240.;
const SIDEBAR_MAX_WIDTH: f32 = 600.;
/// The width of the icon rail left of the sidebar.
pub const RAIL_WIDTH: f32 = 48.;
/// The least width the main area keeps beside the side panels. A window
/// too narrow for it and the chat collapses the chat, without touching
/// its setting (`Workspace::chat_shown`).
const MIN_MAIN_WIDTH: f32 = 360.;
/// The height of the sidebar's header (and of the other panels' headers).
const HEADER_HEIGHT: gpui::Pixels = px(44.);
/// The height of the sidebar's footer (the note count).
const FOOTER_HEIGHT: gpui::Pixels = px(32.);
/// The height of the sidebar's fixed rows above and below its panel and
/// calendar: the header and the footer. A function, not a constant,
/// because `Pixels` cannot be added in a constant.
pub(crate) fn sidebar_chrome_height() -> gpui::Pixels {
    HEADER_HEIGHT + FOOTER_HEIGHT
}
/// The least height the sidebar's panel keeps above the calendar; it
/// scrolls inside it.
pub(crate) const MIN_PANEL_HEIGHT: gpui::Pixels = px(120.);

/// Why the editor is locked while a restore replaces the open cave.
pub const RESTORE_LOCK_REASON: &str =
    "The cave is being restored from a backup. Editing resumes when the restore is done.";

/// Which cave to open when the window opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupCave {
    /// Open this cave.
    Open(PathBuf),
    /// Ask for a cave with the folder picker (first run).
    Pick,
    /// Start with no cave open.
    None,
}

/// The state of the cave as the window sees it.
enum CaveStatus {
    /// No cave is open (and none is being opened).
    Closed,
    /// A cave is being opened.
    Opening(PathBuf),
    /// The cave at this path is open.
    Open(PathBuf),
}

/// The answers of the dialog that asks about the agent's unreviewed
/// changes before the cave is switched or the app closes.
pub const KEEP_PENDING_ANSWER: &str = "Keep all";
pub const DISCARD_PENDING_ANSWER: &str = "Discard";

/// What the user was doing when the agent's unreviewed changes were asked
/// about, done once they are kept or discarded.
enum AfterReview {
    OpenCave(PathBuf),
    CloseWindow,
    Quit,
}

pub struct Workspace {
    window: gpui::AnyWindowHandle,
    /// The dialog about the agent's unreviewed changes is open.
    asking_about_pending: bool,
    /// The folder picker for a cave is open: a second click on the cave
    /// name (or the key) must not open another one.
    picking_cave: bool,
    status: CaveStatus,
    /// Why the last attempt to open a cave failed. Any cave that was open
    /// stays open.
    open_error: Option<SharedString>,
    explorer: Entity<Explorer>,
    calendar: Entity<CalendarPanel>,
    search: Entity<SearchPanel>,
    todos: Entity<TodosPanel>,
    tags: Entity<TagsPanel>,
    favorites: Entity<FavoritesPanel>,
    templates: Entity<TemplatesPanel>,
    agent_files: Entity<AgentFilesPanel>,
    /// The sidebar's shown tab.
    sidebar_tab: SidebarTab,
    /// Whether the sidebar is shown (the cave's `sidebar.visible`). With no
    /// cave open it is not drawn (see `sidebar_shown`).
    sidebar_visible: bool,
    /// The sidebar's width follows a drag of its right edge.
    sidebar_resize: PanelResize,
    /// Tracks focus inside the sidebar, so hiding it can take the focus
    /// back to the workspace.
    sidebar_focus: FocusHandle,
    /// How many notes the open cave has, for the sidebar's footer.
    note_count: usize,
    /// How many notes have agent changes waiting for review, for the
    /// sidebar's footer.
    review_count: usize,
    note_view: Entity<NoteView>,
    chat: Entity<ChatPanel>,
    /// Whether the chat panel is wanted (the cave's `agent_panel.visible`);
    /// [`Self::chat_shown`] says whether it is drawn.
    chat_visible: bool,
    /// What the last draw decided about the chat, so a change (the window
    /// resized) reaches the note view's chat button.
    chat_drawn: bool,
    /// The window's width at the last draw; `None` before the first.
    viewport_width: Option<f32>,
    /// The settings view, while it replaces the note in the main area, and
    /// its close subscription.
    settings: Option<(Entity<SettingsView>, Subscription)>,
    /// The disaster-restore view, while it replaces the no-cave screen, and
    /// its close subscription.
    disaster: Option<(Entity<DisasterRestore>, Subscription)>,
    /// The open note.
    active: Option<String>,
    /// Keeps the workspace on the key-dispatch path while nothing inside it
    /// has focus, so its actions (`OpenCave`) work from a fresh window.
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(startup: StartupCave, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let explorer = cx.new(Explorer::new);
        let calendar = cx.new(CalendarPanel::new);
        let search = cx.new(|cx| SearchPanel::new(window, cx));
        let todos = cx.new(|cx| TodosPanel::new(window, cx));
        let tags = cx.new(|cx| TagsPanel::new(window, cx));
        let favorites = cx.new(FavoritesPanel::new);
        let templates = cx.new(TemplatesPanel::new);
        let agent_files = cx.new(AgentFilesPanel::new);
        let note_view = cx.new(|cx| NoteView::new(window, cx));
        let chat = cx.new(|cx| ChatPanel::new(window, cx));
        // The agent reads the open note as the editor shows it.
        let open_note = note_view.downgrade();
        chat.update(cx, |chat, _| {
            chat.set_before_send(move |cx| {
                open_note
                    .update(cx, |view, cx| view.save_before_leaving(cx))
                    .unwrap_or(Ok(()))
            })
        });
        // Closing the window writes pending edits first (a failed save
        // keeps it open, with the error shown) and asks about the agent's
        // unreviewed changes.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.may_close(cx))
                .unwrap_or(true)
        });
        let on_panel = |this: &mut Self, event: &PanelEvent, cx: &mut Context<Self>| match event {
            PanelEvent::OpenNote { slug, reveal } => {
                this.open_note_at(slug.clone(), reveal.clone(), cx)
            }
            PanelEvent::ToggleTodo { item, checked } => this.toggle_todo(item, *checked, cx),
            PanelEvent::OpenTemplate(slug) => this.open_template(slug.clone(), cx),
            PanelEvent::OpenAgentDoc { kind, name } => this.open_agent_doc(*kind, name.clone(), cx),
            PanelEvent::RunTask { name } => this.run_task(name, cx),
        };
        let subscriptions = vec![
            cx.subscribe(&calendar, move |this, _, event, cx| {
                on_panel(this, event, cx)
            }),
            cx.subscribe(&search, move |this, _, event, cx| on_panel(this, event, cx)),
            cx.subscribe(&todos, move |this, _, event, cx| on_panel(this, event, cx)),
            cx.subscribe(&tags, move |this, _, event, cx| on_panel(this, event, cx)),
            cx.subscribe(&favorites, move |this, _, event, cx| {
                on_panel(this, event, cx)
            }),
            cx.subscribe(&templates, move |this, _, event, cx| {
                on_panel(this, event, cx)
            }),
            cx.subscribe(&agent_files, move |this, _, event, cx| {
                on_panel(this, event, cx)
            }),
            cx.subscribe_in(
                &chat,
                window,
                |this, _, event: &ChatEvent, window, cx| match event {
                    ChatEvent::OpenNote { slug, anchor } => {
                        let reveal = anchor.clone().map(Reveal::Anchor);
                        this.open_note_at(slug.clone(), reveal, cx)
                    }
                    ChatEvent::AttachActiveNote => this.attach_active_note(window, cx),
                    ChatEvent::ShowPanel => this.show_chat(cx),
                },
            ),
            cx.subscribe_in(
                &note_view,
                window,
                |this, _, event: &NoteViewEvent, window, cx| match event {
                    NoteViewEvent::OpenNote { slug, reveal } => {
                        this.open_note_at(slug.clone(), reveal.clone(), cx)
                    }
                    NoteViewEvent::OpenTag(tag) => this.open_tag(tag, window, cx),
                    NoteViewEvent::ToggleChat => this.toggle_chat(cx),
                    // The no-note screen's actions.
                    NoteViewEvent::NewNote => {
                        this.pick_tab(SidebarTab::Notes, window, cx);
                        this.explorer
                            .update(cx, |explorer, cx| explorer.new_note(None, window, cx));
                    }
                    NoteViewEvent::OpenToday => this
                        .calendar
                        .update(cx, |calendar, cx| calendar.open_today(cx)),
                    NoteViewEvent::SearchNotes => this.focus_search(window, cx),
                },
            ),
            cx.observe_window_appearance(window, |_, window, cx| theme::sync(window, cx)),
            // The theme follows the open cave's setting.
            cx.subscribe_in(
                &ConfigEvents::entity(cx),
                window,
                |_, _, event: &ConfigEvent, window, cx| {
                    if event.theme {
                        theme::sync(window, cx);
                    }
                    ui::sync_sizes(cx);
                },
            ),
            cx.subscribe_in(
                &CaveEvents::entity(cx),
                window,
                |_, _, event: &CaveEvent, window, cx| {
                    if *event == CaveEvent::Opened {
                        theme::sync(window, cx);
                        // The icon and row sizes are the cave's too.
                        ui::sync_sizes(cx);
                    }
                },
            ),
            cx.subscribe(
                &explorer,
                |this, _, event: &ExplorerEvent, cx| match event {
                    ExplorerEvent::OpenNote(slug) => {
                        this.close_settings(cx);
                        this.open_note(Some(slug.clone()), cx)
                    }
                },
            ),
            cx.subscribe_in(
                &CaveEvents::entity(cx),
                window,
                |this, _, event: &CaveEvent, window, cx| {
                    this.on_cave_event(event, cx);
                    // A cave whose sidebar is hidden takes the focus out of it.
                    if *event == CaveEvent::Opened {
                        this.sidebar_shown_changed(window, cx);
                    }
                },
            ),
            cx.subscribe(&BackupOps::entity(cx), |this, _, event, cx| {
                if let BackupEvent::RestoreRequested(request) = event {
                    this.restore_backup(request.clone(), cx);
                }
            }),
        ];
        let mut this = Self {
            window: window.window_handle(),
            asking_about_pending: false,
            picking_cave: false,
            status: CaveStatus::Closed,
            open_error: None,
            explorer,
            calendar,
            search,
            todos,
            tags,
            favorites,
            templates,
            agent_files,
            sidebar_tab: SidebarTab::default(),
            sidebar_visible: true,
            sidebar_resize: PanelResize::new(
                "sidebar-edge",
                HandleEdge::Trailing,
                SIDEBAR_MIN_WIDTH,
                SIDEBAR_MAX_WIDTH,
            ),
            sidebar_focus: cx.focus_handle(),
            note_count: 0,
            review_count: 0,
            note_view,
            chat,
            chat_visible: false,
            chat_drawn: false,
            viewport_width: None,
            settings: None,
            disaster: None,
            active: None,
            focus_handle,
            _subscriptions: subscriptions,
        };
        match startup {
            StartupCave::Open(path) => this.open_cave(path, cx),
            StartupCave::Pick => this.pick_cave(cx),
            StartupCave::None => {}
        }
        this
    }

    /// The open note.
    #[cfg(test)]
    pub fn active_note(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// Why the last attempt to open a cave failed, while that is shown.
    #[cfg(test)]
    pub fn failure(&self) -> Option<SharedString> {
        self.open_error.clone()
    }

    #[cfg(test)]
    pub fn explorer(&self) -> &Entity<Explorer> {
        &self.explorer
    }

    #[cfg(test)]
    pub fn note_view(&self) -> &Entity<NoteView> {
        &self.note_view
    }

    #[cfg(test)]
    pub fn calendar(&self) -> &Entity<CalendarPanel> {
        &self.calendar
    }

    #[cfg(test)]
    pub fn search(&self) -> &Entity<SearchPanel> {
        &self.search
    }

    #[cfg(test)]
    pub fn todos(&self) -> &Entity<TodosPanel> {
        &self.todos
    }

    #[cfg(test)]
    pub fn tags(&self) -> &Entity<TagsPanel> {
        &self.tags
    }

    #[cfg(test)]
    pub fn favorites(&self) -> &Entity<FavoritesPanel> {
        &self.favorites
    }

    #[cfg(test)]
    pub fn templates(&self) -> &Entity<TemplatesPanel> {
        &self.templates
    }

    #[cfg(test)]
    pub fn agent_files(&self) -> &Entity<AgentFilesPanel> {
        &self.agent_files
    }

    /// The sidebar's shown tab.
    #[cfg(test)]
    pub fn sidebar_tab(&self) -> SidebarTab {
        self.sidebar_tab
    }

    /// Show `tab` in the sidebar; the panels learn whether they are shown,
    /// so hidden ones skip their queries.
    pub fn show_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        self.sidebar_tab = tab;
        self.sync_panel_visibility(cx);
        cx.notify();
    }

    /// Tell the list panels whether they are shown: the selected tab's,
    /// while the sidebar is. The calendar is shown under every tab.
    fn sync_panel_visibility(&mut self, cx: &mut Context<Self>) {
        let shown = self.sidebar_shown();
        let tab = self.sidebar_tab;
        self.calendar
            .update(cx, |calendar, cx| calendar.set_visible(shown, cx));
        self.search.update(cx, |panel, cx| {
            panel.set_visible(shown && tab == SidebarTab::Search, cx)
        });
        self.todos.update(cx, |panel, cx| {
            panel.set_visible(shown && tab == SidebarTab::Todos, cx)
        });
        self.tags.update(cx, |panel, cx| {
            panel.set_visible(shown && tab == SidebarTab::Tags, cx)
        });
        self.favorites.update(cx, |panel, cx| {
            panel.set_visible(shown && tab == SidebarTab::Favorites, cx)
        });
    }

    /// Show the search panel with the keyboard in its query box, showing
    /// the sidebar first if it is hidden (an input that is not drawn would
    /// take the keyboard away from the workspace).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sidebar_shown() {
            self.set_sidebar_visible(true, window, cx);
        }
        self.show_tab(SidebarTab::Search, cx);
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn on_search_notes(&mut self, _: &SearchNotes, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.status, CaveStatus::Open(_)) {
            self.focus_search(window, cx);
        }
    }

    /// Toggle a todo listed by the todos panel (`checked`: its listed
    /// state). If its note is open, its pending edits are written first, so
    /// the toggle neither loses them nor is overwritten by them; the editor
    /// then reloads the toggled note. Failures show in the todos panel.
    pub fn toggle_todo(&mut self, item: &TodoItem, checked: bool, cx: &mut Context<Self>) {
        let open = self.note_view.read(cx).slug() == Some(item.slug.as_str());
        if open {
            if let FlushOutcome::Failed(err) = self.note_view.update(cx, |view, cx| view.flush(cx))
            {
                let message = format!("The edits to {} could not be saved: {err}", item.slug);
                self.todos
                    .update(cx, |todos, cx| todos.show_error(message, cx));
                return;
            }
        }
        if let Err(err) = cave_ops::toggle_todo(item, checked, cx) {
            warn!("Could not toggle the todo in {}: {err}", item.slug);
            let message = format!("Could not toggle the todo: {err}");
            self.todos
                .update(cx, |todos, cx| todos.show_error(message, cx));
        }
    }

    #[cfg(test)]
    pub fn chat(&self) -> &Entity<ChatPanel> {
        &self.chat
    }

    /// Whether the chat panel is wanted (its setting), drawn or not.
    #[cfg(test)]
    pub fn chat_visible(&self) -> bool {
        self.chat_visible
    }

    /// Whether the chat panel is drawn: wanted, a cave open, and room for
    /// it beside a main area of [`MIN_MAIN_WIDTH`] in the window as last
    /// drawn. While either panel's edge is dragged it stays, so a drag never
    /// makes it vanish under the pointer.
    pub fn chat_shown(&self, cx: &App) -> bool {
        self.chat_visible && matches!(self.status, CaveStatus::Open(_)) && self.chat_fits(cx)
    }

    /// Whether the chat has room beside the rail, the sidebar (when shown)
    /// and a main area of [`MIN_MAIN_WIDTH`].
    fn chat_fits(&self, cx: &App) -> bool {
        let Some(viewport) = self.viewport_width else {
            return true;
        };
        let chat = self.chat.read(cx);
        if chat.is_resizing() || self.sidebar_resize.is_dragging() {
            return true;
        }
        let sidebar = if self.sidebar_shown() {
            self.sidebar_width(cx)
        } else {
            0.
        };
        viewport - RAIL_WIDTH - sidebar - chat.width(cx) >= MIN_MAIN_WIDTH
    }

    /// Show or hide the chat panel, remembering it in the cave's config. A
    /// chat that is wanted but collapsed for lack of room is shown, as
    /// [`Self::show_chat`] does.
    pub fn toggle_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_visible && !self.chat_shown(cx) {
            return self.show_chat(cx);
        }
        self.set_chat_visible(!self.chat_visible, cx);
        if let Err(err) = agent_ops::set_chat_visible(self.chat_visible, cx) {
            warn!("Could not remember the chat panel: {err}");
        }
    }

    /// Show the chat panel (a delete waiting for an answer, or the toggle).
    /// When the window has no room for it, the sidebar is hidden to make
    /// some, as if the user had hidden it.
    pub fn show_chat(&mut self, cx: &mut Context<Self>) {
        if !self.chat_visible {
            self.set_chat_visible(true, cx);
            if let Err(err) = agent_ops::set_chat_visible(true, cx) {
                warn!("Could not remember the chat panel: {err}");
            }
        }
        if !self.chat_fits(cx) && self.sidebar_shown() {
            // The focus leaves a hidden sidebar at the next draw
            // (`render`), which has the window this needs.
            self.sidebar_visible = false;
            self.sync_panel_visibility(cx);
            if let Err(err) = config_ops::update_config(cx, |config| config.sidebar.visible = false)
            {
                warn!("Could not remember the sidebar: {err}");
            }
        }
        cx.notify();
    }

    /// Run the task `name` in the chat (the agent files panel's run
    /// button): show the chat, then send the task as a typed `/name` would
    /// be (nothing is sent while a reply runs).
    pub fn run_task(&mut self, name: &str, cx: &mut Context<Self>) {
        self.show_chat(cx);
        self.chat.update(cx, |chat, cx| chat.run_task(name, cx));
    }

    fn set_chat_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.chat_visible = visible;
        cx.notify();
    }

    /// The chat's drawn state changed (shown, hidden, or collapsed or
    /// restored by the window's width): tell the note view's chat button,
    /// and let a newly shown chat list its models. Deferred, since it runs
    /// from `render`.
    fn chat_drawn_changed(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.chat_drawn = shown;
        let (note_view, chat) = (self.note_view.clone(), self.chat.clone());
        cx.defer(move |cx| {
            note_view.update(cx, |view, cx| view.set_chat_shown(shown, cx));
            if shown {
                chat.update(cx, |chat, cx| chat.shown(cx));
            }
        });
    }

    /// Attach the open note to the chat's messages: its text as the editor
    /// has it, and the editor's selected text.
    pub fn attach_active_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self
            .note_view
            .update(cx, |view, cx| view.attachment(window, cx))
        else {
            return;
        };
        self.chat.update(cx, |chat, cx| chat.attach(note, cx));
    }

    fn on_toggle_chat(&mut self, _: &ToggleChat, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_chat(cx);
    }

    /// The present key, from anywhere in the window: the note view presents
    /// the open note (it does nothing for a template, skill or task, or
    /// while the agent's changes are reviewed).
    fn on_present_note(&mut self, _: &PresentNote, _: &mut Window, cx: &mut Context<Self>) {
        self.note_view.update(cx, |view, cx| view.present(cx));
    }

    /// Whether the sidebar's panel column is shown beside the rail: as the
    /// cave's config says, and never while no cave is open (the main area's
    /// no-cave screen takes its place).
    pub fn sidebar_shown(&self) -> bool {
        self.sidebar_visible && !matches!(self.status, CaveStatus::Closed)
    }

    /// A click on a panel's rail button: show that panel, and the sidebar
    /// first if it is hidden (remembered in the cave's config).
    pub fn pick_tab(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
        if tab == SidebarTab::Search {
            return self.focus_search(window, cx);
        }
        if !self.sidebar_shown() {
            self.set_sidebar_visible(true, window, cx);
        }
        self.show_tab(tab, cx);
    }

    /// Show the Tags panel with `tag` (as written; normalized here)
    /// expanded and scrolled into view, showing a hidden sidebar first. The
    /// open document's pending edits are written first, so a tag just typed
    /// is listed; if that fails the failure shows in the note's top bar and
    /// the panel still opens (without a selection when no note has the tag).
    pub fn open_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.note_view.update(cx, |view, cx| view.flush(cx));
        self.pick_tab(SidebarTab::Tags, window, cx);
        if let Some(tag) = granit_core::cave::normalize_tag(tag) {
            self.tags.update(cx, |tags, cx| tags.select_tag(tag, cx));
        }
    }

    /// How many notes the sidebar's footer counts.
    #[cfg(test)]
    pub fn note_count(&self) -> usize {
        self.note_count
    }

    /// The sidebar's resize state.
    #[cfg(test)]
    pub fn sidebar_resize(&self) -> &PanelResize {
        &self.sidebar_resize
    }

    /// Show or hide the sidebar, remembering it in the cave's config
    /// (`sidebar.visible`). Needs an open cave (the setting is its config).
    /// Hiding it takes the focus out of it, so the workspace's keys keep
    /// working.
    pub fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.status, CaveStatus::Open(_)) {
            return;
        }
        self.set_sidebar_visible(!self.sidebar_visible, window, cx);
    }

    /// Show or hide the sidebar and remember it in the cave's config.
    fn set_sidebar_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = visible;
        self.sidebar_shown_changed(window, cx);
        if let Err(err) = config_ops::update_config(cx, |config| config.sidebar.visible = visible) {
            warn!("Could not remember the sidebar: {err}");
        }
    }

    /// Whether the sidebar is shown may have changed: a hidden one gives
    /// the focus inside it back to the workspace, so its keys keep working,
    /// and the list panels learn whether they are shown.
    fn sidebar_shown_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sidebar_shown() && self.sidebar_focus.contains_focused(window, cx) {
            window.focus(&self.focus_handle, cx);
        }
        self.sync_panel_visibility(cx);
        cx.notify();
    }

    fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_sidebar(window, cx);
    }

    /// Save the width the sidebar's edge was dragged to.
    fn sidebar_resized(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.round() as u16;
        if let Err(err) = config_ops::update_config(cx, |config| config.sidebar.width = width) {
            warn!("Could not save the sidebar's width: {err}");
        }
    }

    /// The settings view, while it is shown.
    #[cfg(test)]
    pub fn settings(&self) -> Option<&Entity<SettingsView>> {
        self.settings.as_ref().map(|(view, _)| view)
    }

    /// Show the settings in the main area instead of the note, or close
    /// them. Settings need an open cave (they are its config).
    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(cx);
            window.focus(&self.focus_handle, cx);
            return;
        }
        if !matches!(self.status, CaveStatus::Open(_)) {
            return;
        }
        let view = cx.new(|cx| SettingsView::new(window, cx));
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                SettingsEvent::Close => {
                    this.close_settings(cx);
                    window.focus(&this.focus_handle, cx);
                }
            });
        window.focus(&view.focus_handle(cx), cx);
        self.settings = Some((view, subscription));
        cx.notify();
    }

    /// Show the note again in the main area.
    fn close_settings(&mut self, cx: &mut Context<Self>) {
        if let Some((view, _)) = self.settings.take() {
            // Edits still waiting for a typing pause are written now. Field
            // edits that cannot be stay pending, and a cave switch refuses
            // until they are written.
            if let Err(err) = view.update(cx, |view, cx| view.flush(cx)) {
                warn!("Could not save the settings: {err}");
            }
            cx.notify();
        }
    }

    fn on_toggle_settings(
        &mut self,
        _: &ToggleSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_settings(window, cx);
    }

    /// Write what is pending for the open cave: settings edits waiting for a
    /// typing pause, or field edits and a system prompt that failed to save
    /// (kept in `config_ops` once the settings are closed), and the open
    /// note's edits. The chat's saved conversation is written too, so
    /// none of its writes is still on its way when the cave is switched or
    /// restored in place.
    fn save_before_switch(&mut self, cx: &mut Context<Self>) -> Result<(), LeaveError> {
        chat_ops::flush(cx);
        let settings = self.settings.as_ref().map(|(settings, _)| settings);
        save_pending_edits(settings, &self.note_view.downgrade(), cx)
    }

    /// Open the cave at `path`, replacing the open one when it succeeds.
    /// Refused while a restore runs: an in-place restore closes the cave it
    /// replaces, and the restored cave opens when it is done.
    pub fn open_cave(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if matches!(BackupOps::running(cx), Some(Running::Restore(_))) {
            warn!("Not opening {} while a restore runs", path.display());
            let message = format!(
                "Could not open {}: a restore is running; the restored cave opens when it is done",
                path.display()
            );
            match &self.disaster {
                // With no cave open the disaster restore covers the error line.
                Some((disaster, _)) => disaster.update(cx, |view, cx| view.show_error(message, cx)),
                None => self.open_error = Some(message.into()),
            }
            cx.notify();
            return;
        }
        // The agent's staged changes live in memory, with the open cave.
        if review_ops::has_pending(cx) {
            self.ask_about_pending(AfterReview::OpenCave(path), cx);
            return;
        }
        self.open_cave_with_notice(path, None, cx);
    }

    /// Whether the window may close now: pending edits are written, and no
    /// change of the agent waits for review (then the user is asked, and
    /// the window closes once they are kept or discarded).
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        let failed = self
            .note_view
            .update(cx, |view, cx| view.save_before_leaving(cx))
            .is_err();
        if failed {
            return false;
        }
        if review_ops::has_pending(cx) {
            self.ask_about_pending(AfterReview::CloseWindow, cx);
            return false;
        }
        // The conversation is saved with what arrived of a running reply.
        self.chat.update(cx, |chat, cx| chat.leave(cx));
        true
    }

    /// Ask what to do with the agent's unreviewed changes, which do not
    /// outlive the open cave: keep them all, discard them all, or cancel.
    /// `then` runs once they are kept or discarded.
    fn ask_about_pending(&mut self, then: AfterReview, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.asking_about_pending, true) {
            return;
        }
        let notes = review_ops::pending_count(cx);
        let detail = format!(
            "The agent changed {} that you have neither kept nor rejected. Unreviewed changes \
             are not saved: keep them all, or discard them.",
            match notes {
                1 => "1 note".to_string(),
                notes => format!("{notes} notes"),
            }
        );
        let window = self.window;
        cx.spawn(async move |this, cx| {
            // Asked from a task: the window is not at hand while it
            // dispatches the event that got us here.
            let answer = cx.update_window(window, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    "Keep the agent's unreviewed changes?",
                    Some(&detail),
                    &[KEEP_PENDING_ANSWER, DISCARD_PENDING_ANSWER, "Cancel"],
                    cx,
                )
            });
            let answer = match answer {
                Ok(answer) => answer.await.ok(),
                Err(_) => None,
            };
            this.update(cx, |this, cx| this.answer_about_pending(answer, then, cx))
                .ok();
        })
        .detach();
    }

    fn answer_about_pending(
        &mut self,
        answer: Option<usize>,
        then: AfterReview,
        cx: &mut Context<Self>,
    ) {
        self.asking_about_pending = false;
        if matches!(answer, Some(0 | 1)) {
            // A reply still running must not stage more once the answer
            // is acted on: what it staged then would be dropped unasked.
            self.chat.update(cx, |chat, cx| chat.stop_reply(cx));
        }
        match answer {
            Some(0) => {
                // A note that changed on disk cannot be kept: stay, so its
                // review can be looked at.
                if let Some((slug, err)) = review_ops::keep_everything(cx).first() {
                    self.open_error =
                        Some(format!("The agent's changes to {slug} were not kept: {err}").into());
                    cx.notify();
                    return;
                }
            }
            Some(1) => review_ops::reject_everything(cx),
            _ => return,
        }
        match then {
            AfterReview::OpenCave(path) => self.open_cave_with_notice(path, None, cx),
            AfterReview::Quit => cx.quit(),
            AfterReview::CloseWindow => {
                let window = self.window;
                // Once this update is over: the window cannot be reached
                // from inside it.
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, _| window.remove_window())
                        .ok();
                });
            }
        }
    }

    /// [`Self::open_cave`], showing `notice` in the sidebar once it is open
    /// (why a restore reopened the old cave).
    fn open_cave_with_notice(
        &mut self,
        path: PathBuf,
        notice: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        // Pending edits go to the cave they were made in. If they cannot be
        // written, the cave is not switched (like a note switch).
        if let Err(err) = self.save_before_switch(cx) {
            warn!("Not opening {}: {err}", path.display());
            self.open_error = Some(format!("Could not open {}: {err}", path.display()).into());
            cx.notify();
            return;
        }
        self.status = CaveStatus::Opening(path.clone());
        cx.notify();
        // Edits made while the cave is prepared are written right before the
        // core swaps caves. A running reply stops then too: its tools act on
        // whichever cave is installed.
        let note_view = self.note_view.downgrade();
        let chat = self.chat.downgrade();
        let before_install = move |cx: &mut App| {
            // What `config_ops` holds; the hook does not reach the settings
            // view.
            save_pending_edits(None, &note_view, cx)?;
            chat.update(cx, |chat, cx| chat.stop_reply(cx)).ok();
            // The presented notes are this cave's: their pages end.
            present_ops::close_all(cx);
            Ok(())
        };
        let task = cave_ops::open_cave(path.clone(), before_install, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                // On success `CaveEvent::Opened` has already reset the note
                // and the explorer.
                this.open_error = match result {
                    Ok(()) => notice,
                    Err(err) => {
                        // No `Opened` ends a restore's suspended writes.
                        chat_ops::resume(cx);
                        warn!("Could not open the cave at {}: {err}", path.display());
                        Some(format!("Could not open {}: {err}", path.display()).into())
                    }
                };
                this.status = Host::cave_path(cx).map_or(CaveStatus::Closed, CaveStatus::Open);
                // With no cave open, a shown disaster restore covers the
                // main area's error: show it there (a restored cave that
                // does not open).
                if let (CaveStatus::Closed, Some((disaster, _)), Some(error)) =
                    (&this.status, &this.disaster, &this.open_error)
                {
                    let error = error.to_string();
                    disaster.update(cx, |view, cx| view.show_error(error, cx));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Run a restore and open the restored cave. Restoring over the open
    /// cave writes its pending edits first (the restore closes it before
    /// swapping the folders); if they cannot be written, nothing is
    /// restored. The editor is locked while such a restore runs, so nothing
    /// is typed into a cave that is about to be replaced. A failed restore
    /// that had already closed the cave opens it again. Progress and
    /// failures reach the backup views through [`BackupOps`].
    pub fn restore_backup(&mut self, request: RestoreRequest, cx: &mut Context<Self>) {
        let in_place = matches!(request.target, RestoreTarget::CurrentCave);
        // A restore ends with another cave open (or this one replaced),
        // which drops the agent's staged changes: they are decided first.
        if review_ops::has_pending(cx) {
            backup_ops::report_restore_failure(
                "Not restoring: keep or reject the agent's changes that wait for review first"
                    .into(),
                cx,
            );
            return;
        }
        if in_place {
            if let Err(err) = self.save_before_switch(cx) {
                warn!("Not restoring over the open cave: {err}");
                backup_ops::report_restore_failure(format!("Not restoring: {err}"), cx);
                return;
            }
            self.note_view.update(cx, |view, cx| {
                view.lock(Some(RESTORE_LOCK_REASON.into()), cx)
            });
            // The restore closes this cave and swaps its folder: a running
            // reply's tools must not act on it meanwhile, or on what
            // replaces it.
            self.chat.update(cx, |chat, cx| chat.stop_reply(cx));
            // Its presented notes end with it.
            present_ops::close_all(cx);
            // Nor may a late write of the chat's conversation land in the
            // folder moved aside, or over the restored one, until a cave
            // opens again.
            if let Some(cave) = Host::cave_path(cx) {
                chat_ops::suspend(cave, cx);
            }
        }
        let task = backup_ops::restore(request, cx);
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            this.update(cx, |this, cx| this.finish_restore(in_place, outcome, cx))
                .ok();
        })
        .detach();
    }

    /// After a restore: unlock the editor and open the cave the restore
    /// returned. After an in-place restore the open note belongs to the
    /// replaced cave (kept as `<cave>.pre-restore-*`), so it is closed
    /// without writing it: whatever it holds cannot be saved into a cave
    /// that is no longer open, and must not keep the restored one from
    /// opening.
    pub(crate) fn finish_restore(
        &mut self,
        in_place: bool,
        outcome: RestoreOutcome,
        cx: &mut Context<Self>,
    ) {
        self.note_view.update(cx, |view, cx| view.lock(None, cx));
        let Some(path) = outcome.open else {
            // No cave opens: the one the restore was for is still the open
            // one, and its conversation may be saved again.
            chat_ops::resume(cx);
            return;
        };
        if in_place {
            self.note_view.update(cx, |view, cx| view.forget(cx));
        }
        let notice = outcome
            .error
            .map(|err| SharedString::from(format!("The restore failed: {err}")));
        self.open_cave_with_notice(path, notice, cx);
    }

    /// The disaster-restore view, while it is shown.
    #[cfg(test)]
    pub fn disaster_restore(&self) -> Option<&Entity<DisasterRestore>> {
        self.disaster.as_ref().map(|(view, _)| view)
    }

    /// Show the disaster restore in the main area (only with no cave open).
    pub fn show_disaster_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.status, CaveStatus::Closed) || self.disaster.is_some() {
            return;
        }
        let view = cx.new(|cx| DisasterRestore::new(window, cx));
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                DisasterRestoreEvent::Close => {
                    this.disaster = None;
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
            });
        window.focus(&view.focus_handle(cx), cx);
        self.disaster = Some((view, subscription));
        cx.notify();
    }

    /// Ask for a cave folder and open it. One folder picker at a time:
    /// asking again while it is open does nothing.
    pub fn pick_cave(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.picking_cave, true) {
            return;
        }
        let picked = crate::host::pick_folder("Open cave", cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            this.update(cx, |this, cx| {
                this.picking_cave = false;
                if let Some(path) = picked {
                    this.open_cave(path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_open_cave(&mut self, _: &OpenCave, _: &mut Window, cx: &mut Context<Self>) {
        self.pick_cave(cx);
    }

    /// Show `slug` in the main area (`None`: nothing) and make it the
    /// active note. The open note's pending edits are written first; if
    /// that fails, it stays open (and active).
    pub fn open_note(&mut self, slug: Option<String>, cx: &mut Context<Self>) {
        let shown = self
            .note_view
            .update(cx, |view, cx| view.open(slug.as_deref(), cx));
        self.shown(shown, cx);
    }

    /// Show the note template `slug` in the editor, closing the settings.
    /// The open note's (or template's) pending edits are written first; if
    /// that fails, it stays open. While a template is open no note is
    /// active: the core, the explorer and the calendar see none.
    pub fn open_template(&mut self, slug: String, cx: &mut Context<Self>) {
        self.close_settings(cx);
        let shown = self.note_view.update(cx, |view, cx| {
            view.open_doc(Some(DocRef::template(slug)), cx)
        });
        let note = shown.and_then(|doc| (doc.kind == DocKind::Note).then_some(doc.slug));
        self.shown(note, cx);
    }

    /// The open template.
    #[cfg(test)]
    pub fn open_template_slug(&self, cx: &App) -> Option<String> {
        self.note_view.read(cx).template_slug()
    }

    /// Show the agent skill or task `name` in the editor, closing the
    /// settings, like [`Self::open_template`]: the open document's pending
    /// edits are written first (if that fails, it stays open), and while a
    /// skill or task is open no note is active.
    pub fn open_agent_doc(&mut self, kind: AgentDocKind, name: String, cx: &mut Context<Self>) {
        self.close_settings(cx);
        let shown = self.note_view.update(cx, |view, cx| {
            view.open_doc(Some(DocRef::agent(kind, name)), cx)
        });
        let note = shown.and_then(|doc| (doc.kind == DocKind::Note).then_some(doc.slug));
        self.shown(note, cx);
    }

    /// The open skill or task.
    #[cfg(test)]
    pub fn open_agent_doc_name(&self, cx: &App) -> Option<(AgentDocKind, String)> {
        self.note_view.read(cx).agent_doc()
    }

    /// The main area now shows the note `shown` (`None`: no note, maybe a
    /// template, skill or task): tell the core and the sidebar.
    fn shown(&mut self, shown: Option<String>, cx: &mut Context<Self>) {
        let template = self.note_view.read(cx).template_slug();
        self.templates
            .update(cx, |templates, cx| templates.set_active(template, cx));
        let agent_doc = self.note_view.read(cx).agent_doc();
        self.agent_files
            .update(cx, |panel, cx| panel.set_active(agent_doc, cx));
        cave_ops::set_active_note(shown.clone(), cx);
        self.explorer
            .update(cx, |explorer, cx| explorer.set_active(shown.clone(), cx));
        self.calendar
            .update(cx, |calendar, cx| calendar.set_active(shown.clone(), cx));
        self.favorites
            .update(cx, |favorites, cx| favorites.set_active(shown.clone(), cx));
        self.chat
            .update(cx, |chat, cx| chat.set_active_note(shown.clone(), cx));
        self.active = shown;
        cx.notify();
    }

    /// Open `slug` and put the caret at `reveal` in it (a heading anchor, a
    /// line or an offset), scrolled to the top: for following links and
    /// opening search or todo matches.
    pub fn open_note_at(&mut self, slug: String, reveal: Option<Reveal>, cx: &mut Context<Self>) {
        self.close_settings(cx);
        self.open_note(Some(slug.clone()), cx);
        if let Some(reveal) = reveal {
            if self.active.as_deref() == Some(slug.as_str()) {
                self.note_view
                    .update(cx, |view, cx| view.reveal(reveal, cx));
            }
        }
    }

    /// Open the first note, in the explorer's order, whose agent changes
    /// wait for review (the footer's "N to review").
    pub fn open_first_review(&mut self, cx: &mut Context<Self>) {
        if let Some(slug) = self.explorer.read(cx).first_pending() {
            self.open_note_at(slug, None, cx);
        }
    }

    /// How many notes the footer says wait for review, for tests.
    #[cfg(test)]
    pub fn review_count(&self) -> usize {
        self.review_count
    }

    /// Close the open note without writing it (it no longer exists).
    fn close_removed_note(&mut self, cx: &mut Context<Self>) {
        self.note_view.update(cx, |view, cx| view.forget(cx));
        self.open_note(None, cx);
    }

    fn on_cave_event(&mut self, event: &CaveEvent, cx: &mut Context<Self>) {
        // Every cave event may change the notes the footer counts.
        let note_count = cave_ops::note_count(cx).unwrap_or(0);
        let review_count = review_ops::pending_count(cx);
        if note_count != self.note_count || review_count != self.review_count {
            self.note_count = note_count;
            self.review_count = review_count;
            cx.notify();
        }
        match event {
            CaveEvent::Opened => {
                self.status = Host::cave_path(cx).map_or(CaveStatus::Closed, CaveStatus::Open);
                // The settings were the previous cave's.
                self.close_settings(cx);
                self.disaster = None;
                // The previous cave's note was written before the switch.
                self.close_removed_note(cx);
                let (chat_visible, sidebar_visible) = {
                    let core = Host::core(cx);
                    let config = core.lock_config();
                    (config.agent_panel.visible, config.sidebar.visible)
                };
                self.sidebar_visible = sidebar_visible;
                self.set_chat_visible(chat_visible, cx);
            }
            CaveEvent::NoteRenamed { from, to } if self.active.as_deref() == Some(from) => {
                // Pending edits follow the note to its new name.
                self.note_view
                    .update(cx, |view, cx| view.note_renamed(from, to, cx));
                self.open_note(Some(to.clone()), cx);
                self.note_view.update(cx, |view, cx| view.reload(cx));
            }
            CaveEvent::TemplateRenamed { from, to }
                if self.note_view.read(cx).template_slug().as_deref() == Some(from.as_str()) =>
            {
                // Pending edits follow the template to its new name.
                self.note_view.update(cx, |view, cx| {
                    view.doc_renamed(DocKind::Template, from, to, cx)
                });
                self.shown(None, cx);
            }
            CaveEvent::TemplateRemoved(slug)
                if self.note_view.read(cx).template_slug().as_deref() == Some(slug.as_str()) =>
            {
                self.close_removed_note(cx);
            }
            CaveEvent::AgentDocRenamed { kind, from, to }
                if self.note_view.read(cx).agent_doc() == Some((*kind, from.clone())) =>
            {
                // Pending edits follow the skill or task to its new name; a
                // skill's images resolve from its moved folder.
                self.note_view.update(cx, |view, cx| {
                    view.doc_renamed((*kind).into(), from, to, cx);
                    view.reload(cx);
                });
                self.shown(None, cx);
            }
            CaveEvent::AgentDocRemoved { kind, name }
                if self.note_view.read(cx).agent_doc() == Some((*kind, name.clone())) =>
            {
                self.close_removed_note(cx);
            }
            CaveEvent::NotesRemoved(slugs)
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| slugs.contains(active)) =>
            {
                self.close_removed_note(cx);
            }
            _ => {
                // The active note may have been removed or changed by
                // someone else (an agent tool).
                let exists = self
                    .active
                    .as_deref()
                    .is_some_and(|slug| cave_ops::read_note(slug, cx).is_ok());
                if self.active.is_some() && !exists {
                    self.close_removed_note(cx);
                } else {
                    self.note_view.update(cx, |view, cx| view.reload(cx));
                }
            }
        }
    }

    /// The sidebar's panel column, right of the rail: the header (the cave
    /// name, which opens another cave, the daily note and the hide button),
    /// the selected panel, the calendar and the note count.
    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, danger, border) = (
            ui::surface_panel(theme),
            theme.sidebar_foreground,
            theme.muted_foreground,
            theme.danger,
            theme.sidebar_border,
        );
        let cave_open = matches!(self.status, CaveStatus::Open(_));
        let (cave_name, cave_path) = match &self.status {
            CaveStatus::Open(path) | CaveStatus::Opening(path) => (
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string()),
                path.display().to_string(),
            ),
            CaveStatus::Closed => ("No cave open".to_string(), String::new()),
        };
        // With no cave open the main area shows the error instead.
        let open_error = match self.status {
            CaveStatus::Open(_) => self.open_error.clone(),
            CaveStatus::Closed | CaveStatus::Opening(_) => None,
        };
        let width = self.sidebar_width(cx);
        // The resize handle on the right edge draws the border line.
        let panel = div()
            .id("sidebar")
            .track_focus(&self.sidebar_focus)
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(background)
            .text_color(foreground)
            .text_size(ui::TEXT_UI);
        self.sidebar_resize
            .attach(
                panel,
                |this: &mut Self| &mut this.sidebar_resize,
                Self::sidebar_resized,
                cx,
            )
            .child(
                h_flex()
                    .flex_none()
                    .h(HEADER_HEIGHT)
                    .pl_2()
                    .pr_2()
                    .gap_1()
                    .child(
                        // The cave's name is the button that opens another.
                        div().flex_1().min_w_0().flex().child(
                            Button::new("open-cave")
                                .ghost()
                                .small()
                                .max_w_full()
                                .tooltip(cave_path)
                                .on_click(cx.listener(|this, _, _, cx| this.pick_cave(cx)))
                                .child(
                                    h_flex()
                                        .min_w_0()
                                        .gap_1()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(14.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(cave_name),
                                        )
                                        .child(
                                            Icon::new(IconName::ChevronDown)
                                                .xsmall()
                                                .text_color(muted),
                                        ),
                                ),
                        ),
                    )
                    .when(cave_open, |header| {
                        header
                            .child(
                                ui::icon_button(
                                    "daily-note-header",
                                    AppIcon::Calendar,
                                    "Open today's daily note",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.calendar
                                            .update(cx, |calendar, cx| calendar.open_today(cx))
                                    },
                                )),
                            )
                            .child(
                                ui::icon_button(
                                    "hide-sidebar",
                                    IconName::PanelLeftClose,
                                    "Hide sidebar",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.toggle_sidebar(window, cx),
                                )),
                            )
                    }),
            )
            .children(open_error.map(|error| {
                div()
                    .flex_none()
                    .px_3()
                    .pb_2()
                    .text_color(danger)
                    .child(error)
            }))
            .child(
                div()
                    .flex_1()
                    .min_h(MIN_PANEL_HEIGHT)
                    .overflow_hidden()
                    .child(self.render_panel()),
            )
            // The calendar and the note count under every panel.
            .when(cave_open, |this| this.child(self.calendar.clone()))
            .when(cave_open, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .h(FOOTER_HEIGHT)
                        .px_3()
                        .text_size(ui::TEXT_META)
                        .text_color(muted)
                        .border_t_1()
                        .border_color(border)
                        .child(note_count_label(self.note_count))
                        .child(div().flex_1())
                        // Notes with agent changes waiting for review; a
                        // click opens the first of them.
                        .when(self.review_count > 0, |footer| {
                            footer.child(
                                h_flex()
                                    .id("footer-review")
                                    .debug_selector(|| "footer-review".into())
                                    .flex_none()
                                    .gap_1p5()
                                    .cursor_pointer()
                                    .hover(move |this| this.text_color(foreground))
                                    .child(ui::review_dot("footer-review-dot", cx))
                                    .child(format!("{} to review", self.review_count))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_first_review(cx)),
                                    ),
                            )
                        }),
                )
            })
            .child(self.sidebar_resize.handle())
    }

    /// The icon rail at the window's left edge, on the inset surface: the
    /// sidebar's panels at the top (with a cave open) and the chat toggle,
    /// the keyboard shortcuts, About and the settings at the bottom. It
    /// stays when the sidebar is hidden, so a click on a panel is the way
    /// back.
    fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let cave_open = matches!(self.status, CaveStatus::Open(_));
        let shown = self.sidebar_shown();
        let tabs = SidebarTab::ALL.into_iter().map(|tab| {
            rail_button(
                tab.rail_id(),
                tab.icon(),
                tab.label(),
                shown && tab == self.sidebar_tab,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.pick_tab(tab, window, cx)))
        });
        v_flex()
            .id("sidebar-rail")
            .flex_none()
            .w(px(RAIL_WIDTH))
            .h_full()
            .items_center()
            .gap_1()
            .py_2()
            .bg(ui::surface_inset(theme))
            .when(cave_open, |rail| rail.children(tabs))
            .child(div().flex_1())
            // The chat toggle lives in the bar above the note; while the
            // settings take the note's place, the rail holds it.
            .when(cave_open && self.settings.is_some(), |rail| {
                rail.child(
                    rail_button(
                        "toggle-chat",
                        Icon::new(AppIcon::PanelRight),
                        "Toggle agent chat",
                        self.chat_drawn,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_chat(cx))),
                )
            })
            .child(
                rail_button(
                    "keyboard-shortcuts",
                    Icon::new(AppIcon::Keyboard),
                    "Keyboard shortcuts",
                    false,
                    cx,
                )
                .on_click(|_, window, cx| crate::shortcuts::open(window, cx)),
            )
            .child(
                rail_button("about", Icon::new(AppIcon::Info), "About Granit", false, cx)
                    .on_click(|_, window, cx| crate::about::open(window, cx)),
            )
            .when(cave_open, |rail| {
                rail.child(
                    rail_button(
                        "toggle-settings",
                        Icon::new(AppIcon::Settings),
                        "Settings",
                        self.settings.is_some(),
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_settings(window, cx))),
                )
            })
    }

    /// The sidebar's shown panel.
    fn render_panel(&self) -> gpui::AnyElement {
        match self.sidebar_tab {
            SidebarTab::Notes => self.explorer.clone().into_any_element(),
            SidebarTab::Search => self.search.clone().into_any_element(),
            SidebarTab::Todos => self.todos.clone().into_any_element(),
            SidebarTab::Tags => self.tags.clone().into_any_element(),
            SidebarTab::Favorites => self.favorites.clone().into_any_element(),
            SidebarTab::Templates => self.templates.clone().into_any_element(),
            SidebarTab::Agent => self.agent_files.clone().into_any_element(),
        }
    }

    /// The width the sidebar is drawn at: the saved one, or where its edge
    /// is being dragged.
    fn sidebar_width(&self, cx: &App) -> f32 {
        self.sidebar_resize
            .width(f32::from(Host::core(cx).lock_config().sidebar.width))
    }

    fn render_main(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = cx.theme();
        let message = |text: SharedString, color| {
            div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .gap_3()
                .items_center()
                .justify_center()
                .p_6()
                .child(div().text_color(color).child(text))
        };
        let open_button = || {
            Button::new("open-cave-main")
                .primary()
                .label("Open cave…")
                .on_click(cx.listener(|this, _, _, cx| this.pick_cave(cx)))
        };
        match &self.status {
            CaveStatus::Open(_) => match &self.settings {
                Some((settings, _)) => div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(settings.clone())
                    .into_any_element(),
                None => self.note_view.clone().into_any_element(),
            },
            CaveStatus::Opening(path) => message(
                format!("Opening {}…", path.display()).into(),
                theme.muted_foreground,
            )
            .into_any_element(),
            CaveStatus::Closed => match &self.disaster {
                Some((disaster, _)) => div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(disaster.clone())
                    .into_any_element(),
                // The welcome: what Granit opens, and the two ways in. A
                // cave that failed to open shows its error here.
                None => v_flex()
                    .flex_1()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_6()
                    .child(gpui::img(APP_LOGO).size(px(72.)).rounded(px(16.)))
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(crate::host::PRODUCT_NAME),
                    )
                    .child(
                        div()
                            .max_w(px(360.))
                            .text_center()
                            .text_color(theme.muted_foreground)
                            .child(
                                "A cave is a folder of Markdown notes on this computer. \
                                 Open one to start writing.",
                            ),
                    )
                    .children(self.open_error.clone().map(|error| {
                        div()
                            .max_w(px(420.))
                            .text_center()
                            .text_color(theme.danger)
                            .child(error)
                    }))
                    .child(
                        h_flex()
                            .pt_2()
                            .gap_2()
                            .child(
                                div()
                                    .debug_selector(|| "open-cave-main".into())
                                    .child(open_button()),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "disaster-restore-main".into())
                                    .child(
                                        Button::new("disaster-restore-main")
                                            .outline()
                                            .label("Restore from backup…")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.show_disaster_restore(window, cx)
                                            })),
                                    ),
                            ),
                    )
                    .into_any_element(),
            },
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.viewport_width = Some(f32::from(window.viewport_size().width));
        let chat_shown = self.chat_shown(cx);
        if chat_shown != self.chat_drawn {
            self.chat_drawn_changed(chat_shown, cx);
        }
        // A sidebar hidden without the window (`show_chat`) gives the focus
        // inside it back here.
        if !self.sidebar_shown() && self.sidebar_focus.contains_focused(window, cx) {
            window.focus(&self.focus_handle, cx);
        }
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(ui::surface_page(theme))
            .text_color(theme.foreground)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_open_cave))
            .on_action(cx.listener(Self::on_toggle_chat))
            .on_action(cx.listener(Self::on_present_note))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_settings))
            .on_action(cx.listener(Self::on_search_notes))
            // A click that focused nothing inside (empty space, or after a
            // focused input went away) takes focus back, so the
            // workspace's keys keep working.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if window.focused(cx).is_none() {
                        window.focus(&this.focus_handle, cx);
                    }
                }),
            )
            .child(self.render_rail(cx))
            .when(self.sidebar_shown(), |this| {
                this.child(self.render_sidebar(cx).into_any_element())
            })
            .child(self.render_main(cx))
            .when(chat_shown, |this| this.child(self.chat.clone()))
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Write the open cave's pending edits before another cave replaces it:
/// the settings' (through the settings view when given, which also holds a
/// system prompt still being typed; else what [`config_ops`] keeps), then
/// the open note's. The first failure is returned and the switch refused.
///
/// A free function, not a `Workspace` method, because the cave switch's
/// `before_install` hook runs it with only the app and a weak note view.
fn save_pending_edits(
    settings: Option<&Entity<SettingsView>>,
    note_view: &WeakEntity<NoteView>,
    cx: &mut App,
) -> Result<(), LeaveError> {
    match settings {
        Some(settings) => settings.update(cx, |settings, cx| settings.flush(cx)),
        None => config_ops::flush_all(cx),
    }?;
    note_view
        .update(cx, |view, cx| view.save_before_leaving(cx))
        .unwrap_or(Ok(()))
}

/// A button of the icon rail: an icon with a tooltip, drawn with the accent
/// tint while `selected`. The rail is on the inset surface, which is also
/// the Kit's ghost-button hover colour, so this is a plain element with its
/// own hover (the border colour) instead of a Kit button.
fn rail_button(
    id: &'static str,
    icon: Icon,
    tooltip: &'static str,
    selected: bool,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme();
    let (hover, foreground) = (theme.border, theme.foreground);
    let button = div()
        .id(id)
        .debug_selector(move || format!("rail-{id}"))
        // 8 px around the icon: 32 px by default.
        .size(ui::rail_icon_size() + gpui::px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(ui::RADIUS_CONTROL)
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
        .child(icon.with_size(ui::rail_icon_size()));
    if selected {
        button.bg(ui::accent_tint(theme)).text_color(theme.primary)
    } else {
        button
            .text_color(theme.muted_foreground)
            .hover(move |button| button.bg(hover).text_color(foreground))
    }
}

/// The sidebar footer's count of the cave's notes: "1 note", "N notes".
pub(crate) fn note_count_label(count: usize) -> String {
    format!("{count} {}", if count == 1 { "note" } else { "notes" })
}

/// Bind the app's keys, quitting included. Call once at startup.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new(QUIT_KEY, crate::Quit, None),
        gpui::KeyBinding::new(OPEN_CAVE_KEY, OpenCave, None),
        gpui::KeyBinding::new(TOGGLE_CHAT_KEY, ToggleChat, None),
        gpui::KeyBinding::new(TOGGLE_SIDEBAR_KEY, ToggleSidebar, None),
        gpui::KeyBinding::new(TOGGLE_SETTINGS_KEY, ToggleSettings, None),
        gpui::KeyBinding::new(SEARCH_NOTES_KEY, SearchNotes, None),
    ]);
    crate::note_view::bind_keys(cx);
}

// `KeyBinding::new` rejects GPUI's `secondary-` prefix, so the platform's
// command modifier is spelled out: `cmd-` on macOS, `ctrl-` elsewhere.

/// The key that opens a cave.
#[cfg(target_os = "macos")]
pub const OPEN_CAVE_KEY: &str = "cmd-o";
#[cfg(not(target_os = "macos"))]
pub const OPEN_CAVE_KEY: &str = "ctrl-o";

/// The key that shows or hides the agent chat.
#[cfg(target_os = "macos")]
pub const TOGGLE_CHAT_KEY: &str = "cmd-shift-a";
#[cfg(not(target_os = "macos"))]
pub const TOGGLE_CHAT_KEY: &str = "ctrl-shift-a";

/// The key that shows or hides the sidebar (`cmd-b`, as elsewhere, is the
/// editor's bold).
#[cfg(target_os = "macos")]
pub const TOGGLE_SIDEBAR_KEY: &str = "cmd-shift-e";
#[cfg(not(target_os = "macos"))]
pub const TOGGLE_SIDEBAR_KEY: &str = "ctrl-shift-e";

/// The key that shows or hides the settings.
#[cfg(target_os = "macos")]
pub const TOGGLE_SETTINGS_KEY: &str = "cmd-,";
#[cfg(not(target_os = "macos"))]
pub const TOGGLE_SETTINGS_KEY: &str = "ctrl-,";

/// The key that shows the search panel with the keyboard in its query box.
#[cfg(target_os = "macos")]
pub const SEARCH_NOTES_KEY: &str = "cmd-shift-f";
#[cfg(not(target_os = "macos"))]
pub const SEARCH_NOTES_KEY: &str = "ctrl-shift-f";

/// The key that quits the app.
#[cfg(target_os = "macos")]
pub const QUIT_KEY: &str = "cmd-q";
#[cfg(not(target_os = "macos"))]
pub const QUIT_KEY: &str = "ctrl-q";

/// The main window's workspace, for [`quit`].
struct MainWorkspace(gpui::WeakEntity<Workspace>);

impl gpui::Global for MainWorkspace {}

/// Quit the app. While changes of the agent wait for review the workspace
/// asks first what to do with them, wherever the focus is.
pub fn quit(cx: &mut App) {
    let workspace = cx
        .try_global::<MainWorkspace>()
        .and_then(|main| main.0.upgrade());
    match workspace {
        Some(workspace) if review_ops::has_pending(cx) => workspace.update(cx, |workspace, cx| {
            workspace.ask_about_pending(AfterReview::Quit, cx)
        }),
        _ => cx.quit(),
    }
}

/// Open the main window with the Catppuccin theme installed and a
/// [`Workspace`] as its content (inside GPUI Kit's root, which hosts menus
/// and popovers). Call after [`Host::init`]. The window opens
/// asynchronously: the task resolves once it is open, and dropping it
/// cancels the request.
pub fn open_main_window(
    startup: StartupCave,
    cx: &mut App,
) -> gpui::Task<gpui::Result<(gpui::AnyWindowHandle, Entity<Workspace>)>> {
    let options = gpui::WindowOptions {
        window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
            None,
            gpui::size(px(1100.), px(720.)),
            cx,
        ))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(crate::host::PRODUCT_NAME.into()),
            ..Default::default()
        }),
        app_id: Some(crate::host::APP_ID.into()),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        theme::install(window, cx);
        let workspace = cx.new(|cx| Workspace::new(startup, window, cx));
        cx.set_global(MainWorkspace(workspace.downgrade()));
        workspace
    })
}
