//! The main area: the open note in the live-preview editor (`zorite-editor`).
//! The editor also holds note templates and the agent's skills and tasks
//! ([`DocKind`]); the header edits a skill's or task's description.
//!
//! The workspace drives the view with [`NoteView::open`] (which writes the
//! current note's pending edits first), [`NoteView::reveal`] (scroll to a
//! heading anchor, a line or an offset), [`NoteView::reload`] after a cave
//! change, and [`NoteView::flush`] before the cave is replaced. The view asks
//! the workspace to follow a wiki-link with [`NoteViewEvent::OpenNote`], and
//! to show a clicked `#tag` with [`NoteViewEvent::OpenTag`].
//!
//! Saving: an edit starts a [`save::AUTOSAVE_DELAY`] holdoff; the save key
//! writes at once, and so do a note switch, the editor losing focus, a cave
//! switch, closing the window and quitting. Every write goes through a
//! [`save::SaveSnapshot`] of (slug, text) taken at that moment, and an
//! unedited note is never written.
//!
//! Each opened note gets a fresh [`EditorState`]: the editor maps mouse
//! positions through the layout of its last paint, so a reused editor could
//! act on stale rows after loading a shorter note. One [`CodeHighlighter`],
//! one [`ImageCache`] and one [`DiagramCache`] are shared by all of them.
//!
//! Submodules: [`header`] (icon, favorite, title, tags, dates and
//! backlinks above the editor), [`save`] (save bookkeeping), [`wiki_links`]
//! (link parsing and completion ranking), [`links`] (navigation and the
//! `[[` popup), [`alerts`] (`> [!` alert completion in the same popup),
//! [`tags`] (`#tag` completion in the same popup),
//! [`find`] (the find and replace bar), [`review`] (the agent's staged
//! changes, shown instead of the editor), [`images`], [`diagrams`]
//! (mermaid blocks drawn as their diagrams), [`style`] and
//! [`commands`] (link, task and select-next shortcuts, copy as HTML),
//! [`present`] (presenting the note as slides, following the editor) and
//! [`paste`] (an image pasted from the clipboard).

mod alerts;
mod commands;
mod diagrams;
mod find;
mod header;
mod images;
mod links;
mod paste;
mod present;
mod review;
mod save;
mod style;
mod tags;
mod wiki_links;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    div, prelude::FluentBuilder as _, px, AnyWindowHandle, App, AppContext as _, Context, Entity,
    EventEmitter, ExternalPaths, Focusable, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, Window,
};
use gpui_kit::component::{kbd::Kbd, v_flex, ActiveTheme, Icon, IconName, Sizable as _, Theme};

use log::warn;
use zorite_editor::{EditorEvent, EditorState};

use crate::assets::AppIcon;
use crate::cave_ops::{self, LeaveError};
use crate::config_ops::{ConfigEvent, ConfigEvents};
use crate::events::{AgentDocKind, CaveEvent, CaveEvents};
use crate::external_links;
use crate::host::Host;
use crate::ui;
use diagrams::DiagramCache;
use find::FindBar;
use granit_core::cave::{Cave, CaveError};
use granit_core::markdown::Markdown;
use granit_types::AttachedNote;
use images::{ImageBase, ImageCache};
use links::LinkCompletion;
#[cfg(test)]
use save::SaveStatus;
pub use save::{DocKind, FlushOutcome, SaveError, AUTOSAVE_DELAY};
use save::{NoteSession, SaveSnapshot};
use style::CodeHighlighter;
use wiki_links::{LinkIndex, SpanCache};

gpui_kit::actions!(
    note_view,
    [
        /// Write the open note now.
        SaveNote,
        /// Open (or focus) the find bar.
        FindInNote,
        /// Wrap the selection as a link, or insert `[[]]`.
        InsertLink,
        /// Insert a link to today's daily note.
        ///
        /// Puts `[[YYYY-MM-DD]]` at the caret, in place of the selection. The
        /// note is not created, and link completion stays closed.
        InsertTodayLink,
        /// Toggle the task checkbox of the selected lines.
        ToggleTask,
        /// Find next.
        ///
        /// Make the next find match current (opening the find bar if needed).
        FindNext,
        /// Find previous.
        ///
        /// Make the previous find match current (opening the find bar if
        /// needed).
        FindPrevious,
        /// Select next occurrence.
        ///
        /// Select the word at the caret, or the next occurrence of the
        /// selection.
        SelectNext,
        /// Next agent change.
        ///
        /// Make the next of the agent's changes current, while reviewing.
        NextChange,
        /// Previous agent change.
        ///
        /// Make the previous of the agent's changes current, while reviewing.
        PreviousChange,
        /// Keep the agent's change.
        ///
        /// Write the current change of the agent to the note.
        KeepChange,
        /// Reject the agent's change.
        ///
        /// Drop the current change of the agent.
        RejectChange,
        /// Present the open note as slides in the browser.
        PresentNote,
    ]
);

/// The key context of the note view; its bindings apply while focus is in
/// the editor or the find bar.
pub const KEY_CONTEXT: &str = "NoteView";

// `KeyBinding::new` rejects GPUI's `secondary-` prefix, so the platform's
// command modifier is spelled out: `cmd-` on macOS, `ctrl-` elsewhere.

/// Save the open note now.
#[cfg(target_os = "macos")]
pub const SAVE_KEY: &str = "cmd-s";
#[cfg(not(target_os = "macos"))]
pub const SAVE_KEY: &str = "ctrl-s";

/// Find in the open note.
#[cfg(target_os = "macos")]
pub const FIND_KEY: &str = "cmd-f";
#[cfg(not(target_os = "macos"))]
pub const FIND_KEY: &str = "ctrl-f";

/// Insert a wiki-link (the web editor's `Mod-k`).
#[cfg(target_os = "macos")]
pub const INSERT_LINK_KEY: &str = "cmd-k";
#[cfg(not(target_os = "macos"))]
pub const INSERT_LINK_KEY: &str = "ctrl-k";

/// Insert a link to today's daily note: [`INSERT_LINK_KEY`] with Shift, the
/// link key's "today" variant. Free in zorite-editor and the workspace.
#[cfg(target_os = "macos")]
pub const TODAY_LINK_KEY: &str = "cmd-shift-k";
#[cfg(not(target_os = "macos"))]
pub const TODAY_LINK_KEY: &str = "ctrl-shift-k";

/// Toggle a task checkbox (the web editor's `Mod-l`).
#[cfg(target_os = "macos")]
pub const TOGGLE_TASK_KEY: &str = "cmd-l";
#[cfg(not(target_os = "macos"))]
pub const TOGGLE_TASK_KEY: &str = "ctrl-l";

/// Next find match (the web editor's `Mod-g`), also from the find field.
#[cfg(target_os = "macos")]
pub const FIND_NEXT_KEY: &str = "cmd-g";
#[cfg(not(target_os = "macos"))]
pub const FIND_NEXT_KEY: &str = "ctrl-g";

/// Previous find match (the web editor's `Shift-Mod-g`).
#[cfg(target_os = "macos")]
pub const FIND_PREVIOUS_KEY: &str = "cmd-shift-g";
#[cfg(not(target_os = "macos"))]
pub const FIND_PREVIOUS_KEY: &str = "ctrl-shift-g";

/// Select the word at the caret, then its next occurrence (the web editor's
/// `Mod-d`). Bound over zorite-editor's Duplicate on the same key; duplicating
/// lines stays on `Mod-Shift-d`.
#[cfg(target_os = "macos")]
pub const SELECT_NEXT_KEY: &str = "cmd-d";
#[cfg(not(target_os = "macos"))]
pub const SELECT_NEXT_KEY: &str = "ctrl-d";

/// Present the open note as slides in the browser. Bound app-wide (the
/// workspace handles it), so it works wherever the focus is.
#[cfg(target_os = "macos")]
pub const PRESENT_NOTE_KEY: &str = "cmd-shift-p";
#[cfg(not(target_os = "macos"))]
pub const PRESENT_NOTE_KEY: &str = "ctrl-shift-p";

/// The next of the agent's changes, while its review is shown.
#[cfg(target_os = "macos")]
pub const NEXT_CHANGE_KEY: &str = "cmd-down";
#[cfg(not(target_os = "macos"))]
pub const NEXT_CHANGE_KEY: &str = "ctrl-down";

/// The previous of the agent's changes.
#[cfg(target_os = "macos")]
pub const PREVIOUS_CHANGE_KEY: &str = "cmd-up";
#[cfg(not(target_os = "macos"))]
pub const PREVIOUS_CHANGE_KEY: &str = "ctrl-up";

/// Keep the current change of the agent.
#[cfg(target_os = "macos")]
pub const KEEP_CHANGE_KEY: &str = "cmd-enter";
#[cfg(not(target_os = "macos"))]
pub const KEEP_CHANGE_KEY: &str = "ctrl-enter";

/// Reject the current change of the agent.
#[cfg(target_os = "macos")]
pub const REJECT_CHANGE_KEY: &str = "cmd-backspace";
#[cfg(not(target_os = "macos"))]
pub const REJECT_CHANGE_KEY: &str = "ctrl-backspace";

/// The editor inside the note view. zorite-editor's own bindings live in its
/// `Editor` context, one level deeper than [`KEY_CONTEXT`], so a key that
/// replaces one of them is bound here: at the same depth, the later binding
/// wins.
const EDITOR_KEY_CONTEXT: &str = "NoteView > Editor";

/// Bind the editor's keys and the note view's shortcuts. Call once at
/// startup.
pub fn bind_keys(cx: &mut App) {
    zorite_editor::bind_keys(cx);
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        gpui::KeyBinding::new(SAVE_KEY, SaveNote, context),
        gpui::KeyBinding::new(FIND_KEY, FindInNote, context),
        gpui::KeyBinding::new(FIND_NEXT_KEY, FindNext, context),
        gpui::KeyBinding::new(FIND_PREVIOUS_KEY, FindPrevious, context),
        gpui::KeyBinding::new(INSERT_LINK_KEY, InsertLink, context),
        gpui::KeyBinding::new(TODAY_LINK_KEY, InsertTodayLink, context),
        gpui::KeyBinding::new(TOGGLE_TASK_KEY, ToggleTask, context),
        gpui::KeyBinding::new(SELECT_NEXT_KEY, SelectNext, Some(EDITOR_KEY_CONTEXT)),
        // No context: the workspace's root handles it, whatever has focus.
        gpui::KeyBinding::new(PRESENT_NOTE_KEY, PresentNote, None),
    ]);
    let review = Some(review::REVIEW_KEY_CONTEXT);
    cx.bind_keys([
        gpui::KeyBinding::new(NEXT_CHANGE_KEY, NextChange, review),
        gpui::KeyBinding::new(PREVIOUS_CHANGE_KEY, PreviousChange, review),
        gpui::KeyBinding::new(KEEP_CHANGE_KEY, KeepChange, review),
        gpui::KeyBinding::new(REJECT_CHANGE_KEY, RejectChange, review),
    ]);
}

/// Where to put the caret (and the viewport) in a note.
///
/// Links reveal anchors; `Line` is for the panels that open a note at a
/// match (search, todos).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// The heading that declares `{#id}`.
    Anchor(String),
    /// The start of a 0-based line.
    Line(usize),
}

impl Reveal {
    /// The byte offset in `text` this points at; `None` for an anchor the
    /// note does not declare.
    fn offset_in(&self, text: &str) -> Option<usize> {
        match self {
            Reveal::Anchor(id) => Markdown::body_only(text).link_spans().anchor_offset(id),
            Reveal::Line(line) => Some(wiki_links::line_offset(text, *line)),
        }
    }
}

/// What the note view asks of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteViewEvent {
    /// Open `slug` (a followed wiki-link), then reveal `reveal` in it.
    OpenNote {
        slug: String,
        reveal: Option<Reveal>,
    },
    /// Show the Tags panel on this tag (a clicked inline `#tag` or header
    /// pill), as written: the workspace normalizes it.
    OpenTag(String),
    /// Show or hide the agent chat (the top bar's button).
    ToggleChat,
    /// The no-note screen's actions: a new note in the cave root, today's
    /// daily note, and the search panel.
    NewNote,
    OpenToday,
    SearchNotes,
}

/// A document the editor can open: a note or a note template, by slug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocRef {
    pub kind: DocKind,
    pub slug: String,
}

impl DocRef {
    pub fn note(slug: impl Into<String>) -> Self {
        Self {
            kind: DocKind::Note,
            slug: slug.into(),
        }
    }

    pub fn template(slug: impl Into<String>) -> Self {
        Self {
            kind: DocKind::Template,
            slug: slug.into(),
        }
    }

    /// An agent skill or task.
    pub fn agent(kind: AgentDocKind, name: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            slug: name.into(),
        }
    }

    /// The slug, when this is a note.
    fn note_slug(&self) -> Option<&str> {
        (self.kind == DocKind::Note).then_some(self.slug.as_str())
    }

    /// The cave-relative directory the document's relative images resolve
    /// from: a note's folder, `.granit/templates/` for a template (as the
    /// Tauri app's template preview did), a skill's own directory, or the
    /// tasks directory.
    fn dir(&self, cave: &Cave) -> Result<String, CaveError> {
        match self.kind {
            DocKind::Note => cave.note_dir(&self.slug),
            DocKind::Template => Ok(cave.relative_dir(&cave.templates_dir())),
            DocKind::Skill => cave.skill_dir(&self.slug),
            DocKind::Task => cave.task_dir(&self.slug),
        }
    }

    /// Read the document for the editor: its body, without frontmatter.
    fn load(&self, cx: &App) -> Result<Loaded, CaveError> {
        Host::core(cx).with_cave(|cave| {
            let body = match self.kind {
                DocKind::Note => cave.read_note(&self.slug)?.content,
                DocKind::Template => cave.read_template(&self.slug)?.content,
                DocKind::Skill => cave.read_skill(&self.slug)?.content,
                DocKind::Task => cave.read_task(&self.slug)?.content,
            };
            Ok(Loaded {
                session: NoteSession::new(self.slug.clone(), body).of_kind(self.kind),
                cave: cave.path().to_path_buf(),
                images: ImageBase {
                    cave: cave.path().to_path_buf(),
                    note_dir: self.dir(cave)?,
                },
            })
        })
    }

    /// The document's body on disk, without frontmatter.
    fn read_body(&self, cx: &App) -> Result<String, CaveError> {
        match self.kind {
            DocKind::Note => cave_ops::read_note(&self.slug, cx).map(|doc| doc.content),
            DocKind::Template => cave_ops::read_template(&self.slug, cx).map(|doc| doc.content),
            DocKind::Skill => {
                cave_ops::read_agent_doc(AgentDocKind::Skill, &self.slug, cx).map(|doc| doc.content)
            }
            DocKind::Task => {
                cave_ops::read_agent_doc(AgentDocKind::Task, &self.slug, cx).map(|doc| doc.content)
            }
        }
    }
}

// The write lives here rather than in `save`, which stays free of GPUI.
impl SaveSnapshot {
    /// Write the snapshot to `cave`, the cave it was taken in; refused once
    /// another cave is open.
    fn write(&self, cave: &Path, cx: &mut App) -> Result<(), SaveError> {
        if Host::cave_path(cx).as_deref() != Some(cave) {
            return Err(SaveError::CaveClosed { noun: "note" });
        }
        let saved = match self.kind {
            DocKind::Note => cave_ops::save_note(&self.slug, &self.text, cx).map(|_| ()),
            DocKind::Template => cave_ops::save_template(&self.slug, &self.text, cx).map(|_| ()),
            DocKind::Skill => {
                cave_ops::save_agent_doc(AgentDocKind::Skill, &self.slug, &self.text, cx)
            }
            DocKind::Task => {
                cave_ops::save_agent_doc(AgentDocKind::Task, &self.slug, &self.text, cx)
            }
        };
        Ok(saved?)
    }
}

/// The open note (or template).
struct Loaded {
    session: NoteSession,
    /// The cave the note belongs to; a save is refused once another cave is
    /// open.
    cave: PathBuf,
    images: ImageBase,
}

/// What the main area shows.
enum Note {
    /// No note is open.
    Empty,
    Loaded(Loaded),
    /// The note could not be read.
    Failed {
        doc: DocRef,
        message: SharedString,
    },
}

/// The widest the note's text column gets, and the padding beside it.
const PAGE_WIDTH: Pixels = px(680.);
const PAGE_PADDING: Pixels = px(40.);

/// How many frames a reveal waits for the editor to lay out its target.
const REVEAL_ATTEMPTS: u8 = 4;

/// Space kept above a revealed row scrolled to the top of the viewport.
const REVEAL_MARGIN: Pixels = px(16.);

/// How long typing must pause before the edited note's diagrams render.
const DIAGRAM_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

pub struct NoteView {
    /// Whether the agent chat is shown, for the top bar's chat button.
    chat_shown: bool,
    window: AnyWindowHandle,
    note: Note,
    /// The open note's editor, created by [`Self::install_editor`] once the
    /// note is loaded.
    editor: Option<Entity<EditorState>>,
    /// The previous note's editor while the next one is being installed.
    retiring_editor: Option<Entity<EditorState>>,
    /// The loaded body, when the editor's oldest undo step is the text it
    /// normalized on load (see [`load_text`]): an undo from this text would
    /// apply that normalization, so it is refused.
    undo_floor: Option<String>,
    /// The editor's event and blur subscriptions.
    editor_subscriptions: Vec<Subscription>,
    /// Bumped by every load, so a deferred install of an older one is
    /// dropped.
    load_generation: u64,
    /// Where to put the caret once the editor is installed.
    pending_reveal: Option<Reveal>,
    /// Caret and scroll position to keep when the open note is reloaded.
    pending_restore: Option<(usize, Point<Pixels>)>,
    /// A byte offset to scroll to the top once the editor has painted it,
    /// and the frames left to wait for that.
    pending_scroll: Option<(usize, u8)>,
    highlighter: Rc<CodeHighlighter>,
    image_cache: Rc<ImageCache>,
    /// Rendered mermaid diagrams in the current theme (see [`diagrams`]).
    diagrams: Rc<DiagramCache>,
    /// The pending debounced render of the diagrams after an edit.
    diagram_request: Option<Task<()>>,
    links: LinkIndex,
    /// The cave's tags for `#` completion, counted again on the background
    /// executor when a popup needs them after [`Self::refresh_links`].
    tags: links::TagCompletion,
    /// Wiki-links, code and anchors of the editor's text, from granit-core.
    link_spans: SpanCache,
    /// Scroll container around the editor, which grows to its content
    /// height.
    scroll: ScrollHandle,
    /// The pending debounced save; replacing or dropping it cancels it.
    autosave: Option<Task<()>>,
    /// The pending debounced push of the editor's text to the open note's
    /// presentation (only while it is presented; see [`present`]).
    present_push: Option<Task<()>>,
    /// The open `[[` completion popup.
    completion: Option<LinkCompletion>,
    /// Start of a `[[` whose popup was dismissed with Escape; it stays
    /// closed until the caret leaves that link.
    dismissed_link: Option<usize>,
    /// Window position of the last press in the editor area, to tell which
    /// construct a link click came from.
    last_press: Option<Point<Pixels>>,
    find: Option<FindBar>,
    /// The query of the last closed find bar, for the next one.
    last_find_query: SharedString,
    /// The editor's next `Changed` event is the view's own selection change
    /// (see `commands::select_range`), not an edit.
    selection_echo: bool,
    /// Shows the copy button's check mark for a moment after a copy.
    copied: Option<Task<()>>,
    header: header::Header,
    /// Why the note cannot be edited now (a restore replaces the cave);
    /// shown instead of the note while set.
    locked: Option<SharedString>,
    /// The review of the agent's staged changes to the open note, shown
    /// instead of the editor while it has any.
    review: Option<review::Review>,
    /// Focus of the review, for its keys.
    review_focus: gpui::FocusHandle,
    /// A review just began: it takes the focus if the editor had it.
    review_wants_focus: bool,
    /// The font the editor area was last drawn with, for tests.
    #[cfg(test)]
    drawn_font: std::cell::Cell<Option<(SharedString, Pixels)>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NoteViewEvent> for NoteView {}

impl NoteView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            cx.on_app_quit(|this, cx| {
                this.flush(cx);
                async {}
            }),
            // A theme switch (appearance or settings) restyles the editor.
            cx.observe_global::<Theme>(|this, cx| this.apply_theme(cx)),
            // A font setting changes the ambient text style the editor draws with.
            cx.subscribe(
                &ConfigEvents::entity(cx),
                |_, _, event: &ConfigEvent, cx| {
                    if event.fonts {
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(&CaveEvents::entity(cx), |this, _, event, cx| {
                if *event == CaveEvent::Opened {
                    this.image_cache.clear();
                    this.tags.clear();
                }
                // The note's template may have changed on disk (an agent
                // tool's `presentation` argument): a presented note's deck
                // is rendered again, which reads it.
                if *event == CaveEvent::NotesChanged {
                    this.push_loaded_to_presentation(cx);
                }
            }),
        ];
        let header = header::Header::new(window, cx);
        Self {
            window: window.window_handle(),
            note: Note::Empty,
            editor: None,
            retiring_editor: None,
            undo_floor: None,
            editor_subscriptions: Vec::new(),
            load_generation: 0,
            pending_reveal: None,
            pending_restore: None,
            pending_scroll: None,
            highlighter: CodeHighlighter::new(cx.theme().highlight_theme.clone()),
            image_cache: ImageCache::new(),
            diagrams: DiagramCache::new(style::mermaid_theme(cx.theme())),
            diagram_request: None,
            links: LinkIndex::default(),
            tags: links::TagCompletion::default(),
            link_spans: SpanCache::default(),
            scroll: ScrollHandle::new(),
            autosave: None,
            present_push: None,
            completion: None,
            dismissed_link: None,
            last_press: None,
            find: None,
            last_find_query: SharedString::default(),
            selection_echo: false,
            copied: None,
            header,
            locked: None,
            review: None,
            review_focus: cx.focus_handle(),
            review_wants_focus: false,
            chat_shown: false,
            #[cfg(test)]
            drawn_font: Default::default(),
            _subscriptions: subscriptions,
        }
    }

    /// The slug of the shown note; `None` while a template (or nothing) is
    /// shown.
    pub fn slug(&self) -> Option<&str> {
        match &self.note {
            Note::Empty => None,
            Note::Loaded(loaded) => {
                (loaded.session.kind() == DocKind::Note).then(|| loaded.session.slug())
            }
            Note::Failed { doc, .. } => doc.note_slug(),
        }
    }

    /// The shown document, note or template.
    pub fn doc(&self) -> Option<DocRef> {
        match &self.note {
            Note::Empty => None,
            Note::Loaded(loaded) => Some(loaded.session.doc()),
            Note::Failed { doc, .. } => Some(doc.clone()),
        }
    }

    /// The slug of the shown template.
    pub fn template_slug(&self) -> Option<String> {
        self.doc()
            .filter(|doc| doc.kind == DocKind::Template)
            .map(|doc| doc.slug)
    }

    /// The shown agent skill or task, by kind and name.
    pub fn agent_doc(&self) -> Option<(AgentDocKind, String)> {
        let doc = self.doc()?;
        Some((doc.kind.agent()?, doc.slug))
    }

    /// Whether the shown document's wiki-links may be placeholders that are
    /// filled in later (a template's `[[{{ yesterday }}]]`, a task's
    /// `[[{{ active_note }}]]`): then none of them counts as broken. Skills
    /// are never rendered with Tera, so their links are marked like a
    /// note's.
    fn links_are_placeholders(&self) -> bool {
        self.doc()
            .is_some_and(|doc| matches!(doc.kind, DocKind::Template | DocKind::Task))
    }

    /// The text of the open note: the editor's, or the loaded body before
    /// the editor is installed.
    pub fn text<'a>(&'a self, cx: &'a App) -> Option<&'a str> {
        let Note::Loaded(loaded) = &self.note else {
            return None;
        };
        Some(match &self.editor {
            Some(editor) => editor.read(cx).text(),
            None => loaded.session.saved(),
        })
    }

    /// The open note as an attachment to a chat message: its slug, the
    /// editor's text (pending edits included) and the selected text, trimmed
    /// (`None` when nothing but whitespace is selected). `None` while no
    /// note (or a template) is open.
    pub fn attachment(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AttachedNote> {
        let slug = self.slug()?.to_string();
        let selection = self.selection(window, cx).map(|(range, _)| range);
        let content = self.text(cx)?;
        let selected = selection
            .and_then(|range| content.get(range))
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        Some(AttachedNote {
            slug,
            content: content.to_string(),
            selected,
        })
    }

    /// The open note's editor.
    #[cfg(test)]
    pub fn editor(&self) -> Option<&Entity<EditorState>> {
        self.editor.as_ref()
    }

    /// The font family and size the editor area was last drawn with.
    #[cfg(test)]
    pub fn drawn_font(&self) -> Option<(SharedString, Pixels)> {
        let font = self.drawn_font.take();
        self.drawn_font.set(font.clone());
        font
    }

    /// The name of the code-highlight theme the editors were last styled with.
    #[cfg(test)]
    pub fn highlight_theme_name(&self) -> SharedString {
        self.highlighter.theme_name()
    }

    /// The open note's save state.
    #[cfg(test)]
    fn save_status(&self) -> Option<SaveStatus> {
        match &self.note {
            Note::Loaded(loaded) => Some(loaded.session.status().clone()),
            _ => None,
        }
    }

    /// Show the note `slug`, or nothing, writing the current note's pending
    /// edits first. Returns the slug shown afterwards: if those edits could
    /// not be written, the current note stays open (with the error shown)
    /// and its slug is returned instead.
    pub fn open(&mut self, slug: Option<&str>, cx: &mut Context<Self>) -> Option<String> {
        self.open_doc(slug.map(DocRef::note), cx)
            .and_then(|doc| doc.note_slug().map(str::to_string))
    }

    /// Show the document `doc` (a note or a template), or nothing, writing
    /// the current one's pending edits first. Returns the document shown
    /// afterwards, which is the current one if its edits could not be
    /// written.
    pub fn open_doc(&mut self, doc: Option<DocRef>, cx: &mut Context<Self>) -> Option<DocRef> {
        if self.doc() == doc {
            return doc;
        }
        if let FlushOutcome::Failed(_) = self.flush(cx) {
            return self.doc();
        }
        self.load(doc.clone(), cx);
        doc
    }

    /// Close the open note without writing it (it was deleted, or its cave
    /// replaced by a restore).
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        self.load(None, cx);
    }

    /// Lock the view for `reason`, shown instead of the note, or unlock it
    /// with `None`. While locked nothing can be typed into the note (its
    /// editor is not drawn), so it gains no edits that could not be saved.
    /// The caller writes pending edits first.
    pub fn lock(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>) {
        if reason.is_some() {
            self.autosave = None;
            self.completion = None;
        }
        self.locked = reason;
        cx.notify();
    }

    /// Why the view is locked, if it is.
    #[cfg(test)]
    pub fn locked(&self) -> Option<&SharedString> {
        self.locked.as_ref()
    }

    /// Put the caret at `reveal` in the open note and scroll it to the top.
    pub fn reveal(&mut self, reveal: Reveal, cx: &mut Context<Self>) {
        if !matches!(self.note, Note::Loaded(_)) {
            return;
        }
        self.pending_reveal = Some(reveal);
        if self.editor.is_some() {
            self.apply_reveal(cx);
        }
    }

    /// The note `from` was renamed to `to`: keep it open (and its pending
    /// edits) under the new name.
    pub fn note_renamed(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        self.doc_renamed(DocKind::Note, from, to, cx);
    }

    /// The document of `kind` named `from` was renamed to `to`: keep it
    /// open (and its pending edits) under the new name.
    pub fn doc_renamed(&mut self, kind: DocKind, from: &str, to: &str, cx: &mut Context<Self>) {
        if let Note::Loaded(loaded) = &mut self.note {
            if loaded.session.kind() == kind && loaded.session.slug() == from {
                loaded.session.retarget(to);
                cx.notify();
            }
        }
    }

    /// Re-read the open note after a cave change. Unsaved edits win: a note
    /// with pending edits keeps them (the next save writes them over the
    /// change); one without is reloaded when its body changed on disk.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.refresh_links(cx);
        self.follow_note_dir(cx);
        // Frontmatter, dates and backlinks may have changed either way.
        self.refresh_header(cx);
        // The agent may have staged changes to the note, or the last one
        // was kept or rejected.
        self.refresh_review(cx);
        let Note::Loaded(loaded) = &self.note else {
            return;
        };
        if loaded.session.is_dirty() {
            return;
        }
        let doc = loaded.session.doc();
        let changed = match doc.read_body(cx) {
            Ok(body) => body != loaded.session.saved(),
            // Gone or unreadable: the workspace decides what to show.
            Err(_) => false,
        };
        if changed {
            let caret = self.editor.as_ref().map(|editor| editor.read(cx).cursor());
            self.load(Some(doc), cx);
            // Stay where the reader was.
            self.pending_restore = Some((caret.unwrap_or(0), self.scroll.offset()));
        }
    }

    /// Write the open note if it has unsaved edits, and, for a skill or
    /// task, a description typed in the header but not yet committed.
    pub fn flush(&mut self, cx: &mut Context<Self>) -> FlushOutcome {
        let body = self.flush_body(cx);
        let description = self.commit_description(cx);
        match (body, description) {
            (FlushOutcome::Failed(err), _) | (_, FlushOutcome::Failed(err)) => {
                FlushOutcome::Failed(err)
            }
            (FlushOutcome::Saved, _) | (_, FlushOutcome::Saved) => FlushOutcome::Saved,
            (FlushOutcome::Unchanged, FlushOutcome::Unchanged) => FlushOutcome::Unchanged,
        }
    }

    /// Write the open note's body if it has unsaved edits.
    fn flush_body(&mut self, cx: &mut Context<Self>) -> FlushOutcome {
        self.autosave = None;
        let Note::Loaded(loaded) = &mut self.note else {
            return FlushOutcome::Unchanged;
        };
        let Some(editor) = &self.editor else {
            return FlushOutcome::Unchanged;
        };
        let Some(snapshot) = loaded.session.snapshot(editor.read(cx).text()) else {
            return FlushOutcome::Unchanged;
        };
        let cave = loaded.cave.clone();
        let result = snapshot.write(&cave, cx);
        let Note::Loaded(loaded) = &mut self.note else {
            return FlushOutcome::Unchanged;
        };
        let outcome = loaded.session.finish(&snapshot, result);
        match &outcome {
            FlushOutcome::Failed(err) => warn!("Could not save {}: {err}", snapshot.slug),
            // The modified date and word count follow the save.
            FlushOutcome::Saved => self.refresh_header(cx),
            FlushOutcome::Unchanged => {}
        }
        cx.notify();
        outcome
    }

    /// The open note was moved (or its folder renamed or moved), or the
    /// open skill renamed: resolve its relative images from its new
    /// directory.
    fn follow_note_dir(&mut self, cx: &mut Context<Self>) {
        let Note::Loaded(loaded) = &mut self.note else {
            return;
        };
        // Templates and tasks share one directory each.
        if !matches!(loaded.session.kind(), DocKind::Note | DocKind::Skill) {
            return;
        }
        let doc = loaded.session.doc();
        let Ok(note_dir) = Host::core(cx).with_cave(|cave| doc.dir(cave)) else {
            return;
        };
        if note_dir == loaded.images.note_dir {
            return;
        }
        loaded.images.note_dir = note_dir;
        let provider = self.image_cache.provider(loaded.images.clone());
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| {
                editor.set_block_image_provider(provider);
                cx.notify();
            });
        }
        self.request_images(cx);
    }

    /// Write pending edits before the cave is switched (or a message goes to
    /// the agent); the error, naming the note, when they could not be
    /// written.
    pub fn save_before_leaving(&mut self, cx: &mut Context<Self>) -> Result<(), LeaveError> {
        match self.flush(cx) {
            FlushOutcome::Failed(source) => Err(LeaveError::Note {
                slug: self.doc().map(|doc| doc.slug).unwrap_or_default(),
                source,
            }),
            FlushOutcome::Saved | FlushOutcome::Unchanged => Ok(()),
        }
    }

    /// Replace the shown note with `slug` (or nothing), dropping the current
    /// one without writing it. The editor is created once the window is
    /// free (see [`Self::install_editor`]).
    fn load(&mut self, doc: Option<DocRef>, cx: &mut Context<Self>) {
        // The last edits of the note being left still reach its slides.
        self.push_to_presentation_now(cx);
        self.autosave = None;
        self.diagram_request = None;
        self.completion = None;
        self.dismissed_link = None;
        self.pending_reveal = None;
        self.pending_restore = None;
        self.pending_scroll = None;
        self.last_press = None;
        self.undo_floor = None;
        self.selection_echo = false;
        if let Some(find) = &mut self.find {
            find.clear_matches();
        }
        // The old editor stops speaking for (and saving to) the view at
        // once; it is kept until the new one is installed, to hand over
        // focus.
        self.editor_subscriptions.clear();
        if let Some(editor) = self.editor.take() {
            self.retiring_editor = Some(editor);
        }
        self.load_generation += 1;
        self.note = match doc {
            None => Note::Empty,
            Some(doc) => match doc.load(cx) {
                Ok(loaded) => Note::Loaded(loaded),
                Err(err) => Note::Failed {
                    message: format!("Could not open {}: {err}", doc.slug).into(),
                    doc,
                },
            },
        };
        self.refresh_links(cx);
        self.header.reset();
        self.refresh_header(cx);
        self.review = None;
        self.refresh_review(cx);
        if matches!(self.note, Note::Loaded(_)) {
            let generation = self.load_generation;
            let window = self.window;
            let this = cx.weak_entity();
            // `EditorState::new` needs the window, which is not at hand
            // here (and is borrowed while it dispatches the event that got
            // us here), so the editor is installed at the end of the effect
            // cycle, before anything paints.
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| {
                            if this.load_generation == generation {
                                this.install_editor(window, cx);
                            }
                        })
                    })
                    .ok();
            });
        } else {
            self.retiring_editor = None;
        }
        cx.notify();
    }

    /// Create the editor for the loaded note, taking over focus from the
    /// previous one.
    fn install_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Note::Loaded(loaded) = &self.note else {
            return;
        };
        let body = loaded.session.saved().to_string();
        let provider = self.image_cache.provider(loaded.images.clone());
        let had_focus = self
            .retiring_editor
            .take()
            .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window));

        let placeholder = match loaded.session.kind() {
            DocKind::Note => "Empty note",
            DocKind::Template => {
                "Empty template: write the note body, with {{ slug }} or {{ date }}"
            }
            DocKind::Skill => "Empty skill: write the instructions the agent loads with use_skill",
            DocKind::Task => "Empty task: write the prompt, with {{ input }} for the typed text",
        };
        let editor = cx.new(|cx| EditorState::new(window, cx).with_placeholder(placeholder));
        let diagrams = self.diagrams.provider();
        editor.update(cx, |editor, _| {
            editor.set_block_image_provider(provider);
            // A ```mermaid block shows its diagram once rendered (and its
            // source while the caret is in it).
            editor.set_block_mermaid_provider(diagrams);
            // An always-firing, empty auto-replace rule: without one, the
            // editor splits a `$$` that shares a line with words onto its
            // own lines while typing (`normalize_math_at`). Granit does not
            // render math, so that would only rewrite the note.
            editor.set_auto_replace(|_| Some((0..0, String::new())));
            // A click on a code block's language tag picks its language.
            editor.set_code_languages(style::code_languages());
        });
        let restored = editor.update(cx, |editor, cx| load_text(editor, &body, cx));
        self.undo_floor = restored.then_some(body);
        self.header.clear_tag_input(window, cx);
        self.load_description_input(window, cx);
        self.editor_subscriptions = vec![
            cx.subscribe_in(&editor, window, Self::on_editor_event),
            cx.on_blur(&editor.read(cx).focus_handle(cx), window, |this, _, cx| {
                this.flush(cx);
            }),
        ];
        if had_focus {
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
        match self.pending_restore.take() {
            Some((caret, offset)) => {
                editor.update(cx, |editor, cx| editor.set_cursor(caret, cx));
                self.scroll.set_offset(offset);
            }
            None => self.scroll.set_offset(gpui::point(px(0.), px(0.))),
        }
        self.editor = Some(editor);
        self.apply_theme(cx);
        self.mark_broken_links(cx);
        self.request_images(cx);
        self.request_diagrams(cx);
        self.apply_reveal(cx);
        if let Some(find) = &mut self.find {
            find.refresh(self.editor.as_ref(), cx);
        }
        // The loaded body emits no `Changed`: a presented note's slides
        // get it here (a reload after a change on disk).
        self.push_loaded_to_presentation(cx);
        cx.notify();
    }

    /// Place the caret at the pending reveal and scroll it to the top.
    fn apply_reveal(&mut self, cx: &mut Context<Self>) {
        let Some(reveal) = self.pending_reveal.take() else {
            return;
        };
        let Some(editor) = &self.editor else {
            return;
        };
        let Some(offset) = reveal.offset_in(editor.read(cx).text()) else {
            return;
        };
        editor.update(cx, |editor, cx| editor.set_cursor(offset, cx));
        self.pending_scroll = Some((offset, REVEAL_ATTEMPTS));
        cx.notify();
    }

    /// Scroll a pending offset to the top once the editor has painted it.
    /// Runs while rendering, from the last paint's layout.
    fn apply_pending_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((offset, attempts)) = self.pending_scroll else {
            return;
        };
        let top = self
            .editor
            .as_ref()
            .and_then(|editor| editor.read(cx).offset_screen_top(offset));
        match top {
            Some(top) => {
                style::scroll_row_to_top(&self.scroll, top, REVEAL_MARGIN);
                self.pending_scroll = None;
            }
            None if attempts > 0 => {
                self.pending_scroll = Some((offset, attempts - 1));
                // Render again after this frame's paint has laid it out.
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            None => self.pending_scroll = None,
        }
    }

    /// Restyle the editor from the active theme: live-preview colors and
    /// fonts, the broken-link style, plus code-block token colors and the
    /// diagrams, which render again in the new colours.
    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let theme = cx.theme();
        let style = style::markdown_style(theme);
        let diagnostics = style::diagnostic_style(theme);
        self.highlighter.set_theme(theme.highlight_theme.clone());
        if self.diagrams.set_theme(style::mermaid_theme(theme)) {
            self.request_diagrams(cx);
        }
        let hook = self.highlighter.hook();
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| {
                editor.set_code_highlighter(hook);
                editor.set_markdown_style(style, cx);
                editor.set_diagnostic_style(diagnostics, cx);
            });
        }
        cx.notify();
    }

    /// Rebuild the link targets from the cave and re-mark broken links;
    /// the tags are counted again when a `#` popup next needs them.
    fn refresh_links(&mut self, cx: &mut Context<Self>) {
        self.links = Host::core(cx)
            .with_cave(|cave| Ok(LinkIndex::from_cave(cave)))
            .unwrap_or_default();
        self.tags.invalidate();
        self.mark_broken_links(cx);
    }

    /// Start decoding the images the open note shows that are not cached.
    fn request_images(&mut self, cx: &mut Context<Self>) {
        let (Note::Loaded(loaded), Some(editor)) = (&self.note, &self.editor) else {
            return;
        };
        // The spans the links were found in: no second parse per edit.
        let spans = self.link_spans.get(editor.read(cx).text());
        let sources: Vec<&str> = spans
            .images
            .iter()
            .map(|image| image.source.as_str())
            .collect();
        for ticket in self.image_cache.request(&loaded.images, &sources) {
            let svg = cx.svg_renderer();
            let task = cx.background_spawn(async move {
                let result = ticket.load(svg);
                (ticket, result)
            });
            cx.spawn(async move |this, cx| {
                let (ticket, result) = task.await;
                this.update(cx, |this, cx| {
                    this.image_cache.finish(ticket, result);
                    // Repaint with the image.
                    if let Some(editor) = &this.editor {
                        editor.update(cx, |_, cx| cx.notify());
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Start rendering the diagrams the open document shows that are not
    /// cached, each on the background executor.
    fn request_diagrams(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else {
            return;
        };
        let sources = zorite_editor::mermaid_sources(editor.read(cx).text());
        for ticket in self.diagrams.request(&sources) {
            let svg = cx.svg_renderer();
            let task = cx.background_spawn(async move {
                let result = ticket.render(&svg);
                (ticket, result)
            });
            cx.spawn(async move |this, cx| {
                let (ticket, result) = task.await;
                this.update(cx, |this, cx| {
                    this.diagrams.finish(ticket, result);
                    // Repaint with the diagram.
                    if let Some(editor) = &this.editor {
                        editor.update(cx, |_, cx| cx.notify());
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Render the diagrams after an edit once typing pauses
    /// ([`DIAGRAM_DELAY`]), so a block being typed renders once per pause,
    /// not per keystroke.
    fn schedule_diagrams(&mut self, cx: &mut Context<Self>) {
        self.diagram_request = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DIAGRAM_DELAY).await;
            this.update(cx, |this, cx| this.request_diagrams(cx)).ok();
        }));
    }

    fn on_editor_event(
        &mut self,
        emitter: &Entity<EditorState>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only the open note's editor speaks for the view.
        if self.editor.as_ref() != Some(emitter) {
            return;
        }
        match event {
            // The text is unchanged: only the selection moved.
            EditorEvent::Changed if std::mem::take(&mut self.selection_echo) => {
                self.update_completion(false, window, cx);
                self.present_caret(cx);
            }
            EditorEvent::Changed => {
                self.note_edited(window, cx);
                self.schedule_present_push(cx);
                self.mark_broken_links(cx);
                self.request_images(cx);
                self.schedule_diagrams(cx);
                self.update_completion(true, window, cx);
                if let Some(find) = &mut self.find {
                    find.refresh(self.editor.as_ref(), cx);
                }
            }
            EditorEvent::SelectionChanged => {
                self.update_completion(false, window, cx);
                self.follow_caret(window, cx);
                // A presented note's slides show the caret's slide.
                self.present_caret(cx);
            }
            EditorEvent::OpenWikiLink(target) => self.follow_wiki_link(target, window, cx),
            EditorEvent::OpenLink(url) => external_links::open(url, cx),
            EditorEvent::HoverLink(hover) => {
                self.style_hovered_link(hover.as_ref().map(|(hit, _)| hit), cx)
            }
            _ => {}
        }
    }

    /// Record a user edit of the open note: start the debounced save and
    /// keep the caret in view.
    fn note_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Note::Loaded(loaded) = &mut self.note else {
            return;
        };
        let generation = loaded.session.mark_edited();
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            this.update(cx, |this, cx| {
                let latest = matches!(
                    &this.note,
                    Note::Loaded(loaded) if loaded.session.is_latest_edit(generation)
                );
                if latest {
                    this.flush(cx);
                }
            })
            .ok();
        }));
        cx.notify();
        self.follow_caret(window, cx);
    }

    /// After the next paint (when the editor's layout reflects the change),
    /// scroll the caret into view.
    fn follow_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |this, _, cx| {
            // A pending reveal places the viewport itself.
            if this.pending_scroll.is_some() {
                return;
            }
            let Some(caret) = this
                .editor
                .as_ref()
                .and_then(|editor| editor.read(cx).caret_screen_bounds())
            else {
                return;
            };
            if style::scroll_caret_into_view(&this.scroll, caret.top(), caret.bottom()) {
                cx.notify();
            }
        });
    }

    fn on_save(&mut self, _: &SaveNote, _: &mut Window, cx: &mut Context<Self>) {
        self.flush(cx);
    }

    /// Run [`Self::after_paint`] once the editor has painted the current
    /// state. Next-frame callbacks run before that frame's paint, so this
    /// waits one frame more.
    fn schedule_after_paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, _, cx| this.after_paint(cx));
        });
    }

    /// Re-render once the editor's layout reflects the last change, so the
    /// popup follows the caret box.
    fn after_paint(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn render_editor_area(&self, editor: Entity<EditorState>, cx: &mut Context<Self>) -> gpui::Div {
        let (font_family, font_size) = style::editor_font(cx);
        let theme = cx.theme();
        #[cfg(test)]
        self.drawn_font.set(Some((font_family.clone(), font_size)));
        let area = div()
            .flex_1()
            .min_h(px(120.))
            // The editor takes its font and text color from the ambient
            // text style.
            .font_family(font_family)
            .text_size(font_size)
            .text_color(theme.foreground)
            // Runs before the editor's own press handling, so a link click
            // can be traced back to the text under the pointer.
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                this.last_press = Some(event.position);
            }))
            // A press below the text focuses the editor.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if let Some(editor) = &this.editor {
                        let handle = editor.read(cx).focus_handle(cx);
                        if !handle.is_focused(window) {
                            window.focus(&handle, cx);
                        }
                    }
                }),
            )
            // Undo stops at the loaded body (see `undo_floor`).
            .capture_action(cx.listener(|this, _: &zorite_editor::Undo, _, cx| {
                if this.at_undo_floor(cx) {
                    cx.stop_propagation();
                }
            }))
            .child(editor);
        self.intercept_completion_keys(area, cx)
    }

    /// What the main area shows while no note is open: the three ways to
    /// get to one, each an action the app already has, with its key where
    /// one is bound.
    fn render_no_note(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let action = |id: &'static str,
                      icon: Icon,
                      label: &'static str,
                      key: Option<&'static str>,
                      event: NoteViewEvent,
                      cx: &mut Context<Self>| {
            let key = key.and_then(|key| gpui::Keystroke::parse(key).ok());
            ui::list_row(id, false, cx)
                .debug_selector(move || id.to_string())
                .gap_2()
                .child(icon.with_size(ui::row_icon_size()).text_color(muted))
                .child(div().flex_1().child(label))
                .children(key.map(|key| Kbd::new(key).outline()))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        };
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                v_flex()
                    .w(px(280.))
                    .gap_1()
                    .child(
                        div()
                            .pb_2()
                            .text_center()
                            .text_color(muted)
                            .child("No note is open"),
                    )
                    .child(action(
                        "empty-new-note",
                        Icon::new(AppIcon::FilePlus),
                        "New note",
                        None,
                        NoteViewEvent::NewNote,
                        cx,
                    ))
                    .child(action(
                        "empty-daily-note",
                        Icon::new(AppIcon::Calendar),
                        "Today's daily note",
                        None,
                        NoteViewEvent::OpenToday,
                        cx,
                    ))
                    .child(action(
                        "empty-search",
                        Icon::new(IconName::Search),
                        "Search notes",
                        Some(crate::workspace::SEARCH_NOTES_KEY),
                        NoteViewEvent::SearchNotes,
                        cx,
                    )),
            )
    }

    /// Tell the view whether the agent chat is shown.
    pub fn set_chat_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.chat_shown != shown {
            self.chat_shown = shown;
            cx.notify();
        }
    }

    /// Whether the top bar's chat button shows the chat as shown.
    #[cfg(test)]
    pub fn chat_shown(&self) -> bool {
        self.chat_shown
    }

    /// What the top bar's breadcrumb shows, for tests.
    #[cfg(test)]
    pub(super) fn breadcrumb(&self) -> Option<(Option<&'static str>, Vec<String>)> {
        match &self.note {
            Note::Loaded(loaded) => Some(header::breadcrumb(
                loaded.session.kind(),
                &loaded.images.note_dir,
            )),
            _ => None,
        }
    }

    /// Whether an undo now would step back past the loaded body into the
    /// text the editor normalized on load.
    fn at_undo_floor(&self, cx: &App) -> bool {
        match (&self.undo_floor, &self.editor) {
            (Some(floor), Some(editor)) => editor.read(cx).text() == floor,
            _ => false,
        }
    }
}

/// Load `body` into a fresh `editor` so that `text()` reads it back byte for
/// byte.
///
/// `set_text` canonicalizes the text it loads (`normalize_loaded` in
/// zorite-editor): a `$$` that shares a line with words is split onto its
/// own line. That rewrite would be saved with the first edit anywhere in the
/// note, so the loaded body is put back with `replace_range`, which does not
/// normalize. The editor's undo history then holds the normalized text as
/// its bottom step, so the view refuses an undo from the loaded body (see
/// `NoteView::undo_floor`). Returns whether the body had to be put back.
fn load_text(editor: &mut EditorState, body: &str, cx: &mut Context<EditorState>) -> bool {
    editor.set_text(body, cx);
    if editor.text() == body {
        return false;
    }
    let len = editor.text().len();
    editor.replace_range(0..len, body, cx);
    editor.set_cursor(0, cx);
    true
}

impl Render for NoteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending_scroll(window, cx);
        self.sync_review_focus(window, cx);
        let reviewing = self.review.is_some();
        let theme = cx.theme();
        // Locked: neither the editor, the header nor the find bar is drawn,
        // and the view's actions are not bound, so nothing reaches the note.
        if let Some(reason) = &self.locked {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(reason.clone()),
                )
                .into_any_element();
        }
        let container = div()
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::on_save))
            // While the agent's changes are reviewed the editor is not
            // shown, so nothing finds in it or edits it.
            .when(!reviewing, |container| {
                container
                    .on_action(cx.listener(Self::on_find))
                    .on_action(cx.listener(Self::on_find_next))
                    .on_action(cx.listener(Self::on_find_previous))
                    .on_action(cx.listener(Self::on_insert_link))
                    .on_action(cx.listener(Self::on_insert_today_link))
                    .on_action(cx.listener(Self::on_toggle_task))
                    .on_action(cx.listener(Self::on_select_next))
                    // The editor passes `Paste` on when the clipboard holds
                    // no text: an image is pasted here.
                    .on_action(cx.listener(Self::on_paste))
            })
            .flex_1()
            .min_w_0()
            .h_full()
            // In a window too narrow even for the main area's least width
            // the content is clipped, never drawn over the side panels.
            .overflow_hidden()
            .flex()
            .flex_col();
        let (session, folder) = match &self.note {
            Note::Empty => {
                return container
                    .child(self.render_top_bar(None, "", cx))
                    .child(self.render_no_note(cx))
                    .into_any_element();
            }
            Note::Failed { message, .. } => {
                let (danger, message) = (theme.danger, message.clone());
                return container
                    .child(self.render_top_bar(None, "", cx))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .text_color(danger)
                            .child(message),
                    )
                    .into_any_element();
            }
            Note::Loaded(loaded) => (&loaded.session, loaded.images.note_dir.as_str()),
        };
        let top_bar = self.render_top_bar(Some(session), folder, cx);
        if let Some(review) = self.render_review(cx) {
            return container.child(top_bar).child(review).into_any_element();
        }
        let header = self.render_header(session, cx);
        let find_bar = self.render_find_bar(cx);
        let body = match self.editor.clone() {
            Some(editor) => self.render_editor_area(editor, cx).into_any_element(),
            None => div().into_any_element(),
        };
        let completion = self.render_completion(cx);
        // The page: the header and the editor share one centred column and
        // one scroll container, so the header scrolls away with the note.
        // The editor lays out at its full height and never scrolls itself;
        // caret and reveal scrolling work in window coordinates, so content
        // above the editor does not disturb them.
        let page = div()
            .debug_selector(|| "note-page".into())
            .w_full()
            .max_w(PAGE_WIDTH + PAGE_PADDING * 2.)
            .min_h_full()
            .mx_auto()
            .flex()
            .flex_col()
            .px(PAGE_PADDING)
            .pt_8()
            .pb(px(80.))
            .child(header)
            .child(body);
        container
            .child(top_bar)
            .children(find_bar)
            .child(
                div()
                    .id("note-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // Files dropped from the file manager (zorite-editor
                    // handles no drop): images are added at the caret. The
                    // explorer's drags carry other payload types.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.add_image_files(paths.paths().to_vec(), window, cx)
                    }))
                    .child(page),
            )
            .children(completion)
            .into_any_element()
    }
}
