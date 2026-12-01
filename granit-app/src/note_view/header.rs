//! The bar above the note and the head of its page.
//!
//! The top bar stays fixed: the folder path and name as a breadcrumb (with a
//! badge for a template, skill or task), the save state, and the find, copy,
//! present (notes only, with its presentation template dropdown), favorite
//! and chat buttons. The header scrolls with the note in the same
//! centred column: the icon picker and the title, which a click turns into
//! a rename input; the tag pills with an "Add tag" pill that becomes an
//! input; one meta line of created/modified dates, word count, reading time
//! and, for notes, the backlink count that folds the linking notes out.
//!
//! What it shows is the core's `Cave::note_header` / `Cave::template_header`
//! of the file on disk, re-read whenever the note is loaded, saved or the
//! cave changes. Every edit changes one owned frontmatter key through
//! `cave_ops::edit_note_header` / `edit_template_header`, after the editor's
//! pending edits are written, so a header edit never drops typed text and
//! the body on disk is the editor's. A title edit renames through
//! `cave_ops::rename_note` / `rename_template`; pending edits follow the
//! document to its new name.
//!
//! A skill or task (whose frontmatter the editor never sees either) shows a
//! "Skill" / "Task" badge in the top bar, the title and a description input instead: Enter,
//! leaving the input, or any flush of the view (a document switch, a cave
//! switch, quitting) writes the typed description through
//! `cave_ops::set_agent_doc_description`, which splices only that key.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    popover::Popover,
    tooltip::Tooltip,
    v_flex, ActiveTheme, Disableable as _, Icon, IconName, Sizable,
};
use granit_core::cave::{DocumentHeader, HeaderEdit};
use granit_types::{search_note_icons, NoteIconEntry};
use log::warn;

use super::save::{NoteSession, SaveStatus};
use super::{DocKind, DocRef, FlushOutcome, Note, NoteView, NoteViewEvent};
use crate::assets::{note_icon_path, AppIcon};
use crate::cave_ops;
use crate::host::Host;
use crate::ui;

/// The height of the bar above the note.
const TOP_BAR_HEIGHT: gpui::Pixels = px(44.);
/// The title's text size and line height.
const TITLE_SIZE: gpui::Pixels = px(30.);
const TITLE_LINE: gpui::Pixels = px(36.);
/// The side of the icon button beside the title.
const ICON_TRIGGER: gpui::Pixels = px(40.);
/// The side of a cell of the icon picker's grid.
const ICON_CELL: gpui::Pixels = px(32.);
/// The height of a tag pill.
const TAG_HEIGHT: gpui::Pixels = px(22.);

/// What the top bar's breadcrumb shows for a document of `kind` in the
/// cave-relative `folder`: the kind's badge (none for a note) and the
/// folders leading to a note (none in the cave root). Templates, skills and
/// tasks live in fixed folders, so only their badge says what they are.
pub(super) fn breadcrumb(kind: DocKind, folder: &str) -> (Option<&'static str>, Vec<String>) {
    let badge = match kind {
        DocKind::Note => None,
        DocKind::Template => Some("Template"),
        DocKind::Skill => Some("Skill"),
        DocKind::Task => Some("Task"),
    };
    let folders = match kind {
        DocKind::Note => folder
            .split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    (badge, folders)
}

/// The header's state, part of [`NoteView`].
pub(super) struct Header {
    /// What the header shows, from the file on disk.
    info: Option<DocumentHeader>,
    /// The last failed header edit.
    error: Option<SharedString>,
    /// The title being edited.
    rename: Option<TextEdit>,
    /// The "Add tag" input; it lives as long as the view.
    tag_input: Entity<InputState>,
    /// Whether the "Add tag" pill has become the input.
    adding_tag: bool,
    /// The tag whose pill the pointer is over: its remove button is laid
    /// out only then (a hover style cannot change the layout).
    hovered_tag: Option<String>,
    /// The height the title was last painted at, kept by the rename input.
    title_height: Rc<Cell<gpui::Pixels>>,
    /// The open icon picker, with its search input.
    icon_picker: Option<TextEdit>,
    /// Whether the backlinks section is folded out.
    backlinks_open: bool,
    /// The description input of a skill or task, created when its editor
    /// is installed.
    description: Option<TextEdit>,
    /// The skill's or task's description on disk.
    description_saved: Option<String>,
    _tag_events: Subscription,
}

/// A text input shown while it is in use, with its event subscription.
struct TextEdit {
    input: Entity<InputState>,
    _events: Subscription,
}

impl Header {
    pub(super) fn new(window: &mut Window, cx: &mut Context<NoteView>) -> Self {
        let tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add tag…"));
        let events = cx.subscribe_in(
            &tag_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.commit_tags(true, window, cx),
                // A typed comma ends a tag, as in the Tauri app.
                InputEvent::Change if input.read(cx).value().contains(',') => {
                    this.commit_tags(false, window, cx)
                }
                // Leaving the input adds what was typed, like Enter; the
                // input goes back to being the pill.
                InputEvent::Blur => {
                    this.commit_tags(true, window, cx);
                    this.header.adding_tag = false;
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            info: None,
            error: None,
            rename: None,
            tag_input,
            adding_tag: false,
            hovered_tag: None,
            title_height: Rc::new(Cell::new(TITLE_LINE)),
            icon_picker: None,
            backlinks_open: false,
            description: None,
            description_saved: None,
            _tag_events: events,
        }
    }

    /// Forget the per-document state when another document is loaded.
    pub(super) fn reset(&mut self) {
        self.info = None;
        self.error = None;
        self.rename = None;
        self.adding_tag = false;
        self.hovered_tag = None;
        self.icon_picker = None;
        self.backlinks_open = false;
        self.description = None;
        self.description_saved = None;
    }

    /// Empty the "Add tag" input (another document was loaded).
    pub(super) fn clear_tag_input(&self, window: &mut Window, cx: &mut Context<NoteView>) {
        if !self.tag_input.read(cx).value().is_empty() {
            self.tag_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }
}

impl NoteView {
    /// The open document, when it loaded.
    fn loaded_doc(&self) -> Option<DocRef> {
        match &self.note {
            Note::Loaded(loaded) => Some(DocRef {
                kind: loaded.session.kind(),
                slug: loaded.session.slug().to_string(),
            }),
            _ => None,
        }
    }

    /// Re-read what the header shows from the file on disk.
    pub(super) fn refresh_header(&mut self, cx: &mut Context<Self>) {
        let doc = self.loaded_doc();
        // A skill or task has a description instead of tags, icon and dates.
        if let Some((kind, doc)) = doc.as_ref().and_then(|doc| Some((doc.kind.agent()?, doc))) {
            self.header.info = None;
            self.header.description_saved = cave_ops::read_agent_doc(kind, &doc.slug, cx)
                .inspect_err(|err| warn!("Could not read the {} {}: {err}", kind.noun(), doc.slug))
                .ok()
                .map(|read| read.meta.description.unwrap_or_default());
            cx.notify();
            return;
        }
        let info = doc.and_then(|doc| {
            let header = match doc.kind {
                DocKind::Note => cave_ops::note_header(&doc.slug, cx),
                DocKind::Template => cave_ops::template_header(&doc.slug, cx),
                DocKind::Skill | DocKind::Task => return None,
            };
            header
                .inspect_err(|err| warn!("Could not read the header of {}: {err}", doc.slug))
                .ok()
        });
        self.header.info = info;
        cx.notify();
    }

    /// Give a loaded skill or task its description input, holding the
    /// description on disk; other documents have none.
    pub(super) fn load_description_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_agent_doc = self
            .loaded_doc()
            .is_some_and(|doc| doc.kind.agent().is_some());
        if !is_agent_doc {
            self.header.description = None;
            return;
        }
        let saved = self.header.description_saved.clone().unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Describe what it does and when to use it…")
                .default_value(saved)
        });
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_description(cx);
            }
        });
        self.header.description = Some(TextEdit {
            input,
            _events: events,
        });
    }

    /// Write the description typed into the open skill's or task's header
    /// (trimmed), when it differs from the one on disk. Only that
    /// frontmatter key changes. Refused once another cave is open.
    pub(super) fn commit_description(&mut self, cx: &mut Context<Self>) -> FlushOutcome {
        let Some(edit) = &self.header.description else {
            return FlushOutcome::Unchanged;
        };
        let typed = edit.input.read(cx).value().trim().to_string();
        if self.header.description_saved.as_deref() == Some(typed.as_str()) {
            return FlushOutcome::Unchanged;
        }
        let (Note::Loaded(loaded), Some(doc)) = (&self.note, self.loaded_doc()) else {
            return FlushOutcome::Unchanged;
        };
        let Some(kind) = doc.kind.agent() else {
            return FlushOutcome::Unchanged;
        };
        let result = if Host::cave_path(cx).as_ref() == Some(&loaded.cave) {
            cave_ops::set_agent_doc_description(kind, &doc.slug, &typed, cx)
                .map_err(|err| err.to_string())
        } else {
            Err(format!("the {}'s cave is no longer open", kind.noun()))
        };
        cx.notify();
        match result {
            Ok(()) => {
                self.header.description_saved = Some(typed);
                self.header.error = None;
                FlushOutcome::Saved
            }
            Err(err) => {
                warn!("Could not save the description of {}: {err}", doc.slug);
                self.header.error =
                    Some(format!("Could not save the description of {}: {err}", doc.slug).into());
                FlushOutcome::Failed(err)
            }
        }
    }

    /// Type `text` into the description input, for tests (Enter or a blur
    /// commits it).
    #[cfg(test)]
    pub(super) fn type_description(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(edit) = &self.header.description {
            let text = text.to_string();
            edit.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    /// What the description input holds, for tests; `None` without one.
    #[cfg(test)]
    pub(super) fn description_text(&self, cx: &gpui::App) -> Option<String> {
        let edit = self.header.description.as_ref()?;
        Some(edit.input.read(cx).value().to_string())
    }

    /// What the header shows, for tests.
    #[cfg(test)]
    pub(super) fn header_info(&self) -> Option<&DocumentHeader> {
        self.header.info.as_ref()
    }

    /// The last failed header edit, for tests.
    #[cfg(test)]
    pub(super) fn header_error(&self) -> Option<&SharedString> {
        self.header.error.as_ref()
    }

    /// Show `error` in the header, under the meta line (a failed action of
    /// the top bar, such as presenting).
    pub(super) fn show_header_error(&mut self, error: SharedString, cx: &mut Context<Self>) {
        self.header.error = Some(error);
        cx.notify();
    }

    /// Clear the header's error (the action that failed has now worked).
    pub(super) fn clear_header_error(&mut self, cx: &mut Context<Self>) {
        if self.header.error.take().is_some() {
            cx.notify();
        }
    }

    /// Apply `edit` to the open document's frontmatter, after writing its
    /// pending edits (if they cannot be written, nothing is changed and the
    /// error is shown).
    pub fn edit_header(&mut self, edit: HeaderEdit, cx: &mut Context<Self>) {
        let Some(doc) = self.loaded_doc() else {
            return;
        };
        if let FlushOutcome::Failed(err) = self.flush(cx) {
            self.header.error =
                Some(format!("The edits to {} could not be saved: {err}", doc.slug).into());
            cx.notify();
            return;
        }
        let result = match doc.kind {
            DocKind::Note => cave_ops::edit_note_header(&doc.slug, edit, cx),
            DocKind::Template => cave_ops::edit_template_header(&doc.slug, edit, cx),
            // Skills and tasks have no tags or icon.
            DocKind::Skill | DocKind::Task => return,
        };
        self.header.error = result.err().map(|err| {
            warn!("Could not update {}: {err}", doc.slug);
            format!("Could not update {}: {err}", doc.slug).into()
        });
        self.refresh_header(cx);
    }

    /// Star or unstar the open note.
    pub fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let favorite = self.header.info.as_ref().is_some_and(|info| info.favorite);
        self.edit_header(HeaderEdit::Favorite(!favorite), cx);
    }

    /// The open note's `presentation` field, as the header read it from
    /// disk (`None`: the default template).
    pub(super) fn presentation(&self) -> Option<&str> {
        self.header.info.as_ref()?.presentation.as_deref()
    }

    /// Present the open note with the template `template` (`None`: the
    /// default, which removes the field), after writing its pending edits
    /// (if they cannot be written, nothing is changed and the error is
    /// shown). Only the `presentation` key changes; a deck of the note that
    /// is presented gets the note again at once, so it switches template.
    pub fn choose_presentation(&mut self, template: Option<String>, cx: &mut Context<Self>) {
        let Some(slug) = self.presentable_slug() else {
            return;
        };
        if self.presentation() == template.as_deref() {
            return;
        }
        if let FlushOutcome::Failed(err) = self.flush(cx) {
            self.show_header_error(
                format!("The edits to {slug} could not be saved: {err}").into(),
                cx,
            );
            return;
        }
        let result = cave_ops::set_note_presentation(&slug, template.as_deref(), cx);
        self.header.error = result.err().map(|err| {
            warn!("Could not set the presentation template of {slug}: {err}");
            format!("Could not set the presentation template of {slug}: {err}").into()
        });
        self.refresh_header(cx);
        // Only the frontmatter changed, so the editor does not reload from
        // disk and would not push: the deck reads the field on this push.
        self.push_loaded_to_presentation(cx);
    }

    /// The presentation template dropdown beside the Present button: a
    /// chevron whose menu lists `cave_ops::presentation_choices` for the
    /// note's field, read when the menu opens, as text rows with the check
    /// on the right (a template the note names but the cave lacks is marked
    /// "not found"). Disabled while the agent's changes are reviewed, like
    /// the Present button.
    fn render_template_picker(&self, reviewing: bool, cx: &mut Context<Self>) -> AnyElement {
        let current = self.presentation().map(str::to_string);
        let view = cx.entity().downgrade();
        let button = ui::icon_button(
            "note-present-template",
            IconName::ChevronDown,
            if reviewing {
                super::review::REVIEWING_TOOLTIP
            } else {
                "Presentation template"
            },
        )
        // Half as wide as an icon button: it belongs to the Present button.
        .w(ui::icon_size())
        .disabled(reviewing)
        .dropdown_menu(move |menu, _, cx| {
            let choices = cave_ops::presentation_choices(current.as_deref(), cx)
                .inspect_err(|err| warn!("Could not list the presentation templates: {err}"))
                .unwrap_or_default();
            choices.into_iter().fold(
                menu.check_side(gpui_kit::component::Side::Right),
                |menu, choice| {
                    let view = view.clone();
                    let checked = choice.current;
                    let selector = match &choice.name {
                        Some(name) => format!("note-present-template-{name}"),
                        None => "note-present-template-default".to_string(),
                    };
                    let label: SharedString = if choice.missing {
                        format!("{} (not found)", choice.label()).into()
                    } else {
                        choice.label().to_string().into()
                    };
                    let name = choice.name;
                    menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            let theme = cx.theme();
                            let selector = selector.clone();
                            div()
                                .min_w_0()
                                .truncate()
                                .when(checked, |label| label.text_color(theme.primary))
                                .child(label.clone())
                                .debug_selector(move || selector.clone())
                        })
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            let name = name.clone();
                            view.update(cx, |this, cx| this.choose_presentation(name, cx))
                                .ok();
                        }),
                    )
                },
            )
        });
        div()
            .debug_selector(|| "note-present-template".into())
            .child(button)
            .into_any_element()
    }

    /// Add the tags typed into the "Add tag" input: everything when `all`
    /// (Enter), else what precedes the last comma, keeping the rest typed.
    fn commit_tags(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.header.tag_input.read(cx).value().to_string();
        let (done, rest) = match value.rsplit_once(',') {
            _ if all => (value.as_str(), ""),
            Some((done, rest)) => (done, rest.trim_start()),
            None => return,
        };
        let tags: Vec<String> = done.split(',').map(str::to_string).collect();
        let rest = rest.to_string();
        self.header
            .tag_input
            .update(cx, |input, cx| input.set_value(rest, window, cx));
        for tag in tags {
            if granit_core::cave::normalize_tag(&tag).is_some() {
                self.edit_header(HeaderEdit::AddTag(tag), cx);
            }
        }
    }

    /// Type `text` into the "Add tag" input, for tests; `enter` then
    /// presses Enter.
    #[cfg(test)]
    pub(super) fn type_tag(
        &mut self,
        text: &str,
        enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.to_string();
        self.header
            .tag_input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        if self.header.tag_input.read(cx).value().contains(',') {
            self.commit_tags(false, window, cx);
        }
        if enter {
            self.commit_tags(true, window, cx);
        }
    }

    /// What the "Add tag" input holds, for tests.
    #[cfg(test)]
    pub(super) fn tag_input_text(&self, cx: &gpui::App) -> String {
        self.header.tag_input.read(cx).value().to_string()
    }

    /// Turn the "Add tag" pill into its input, with the keyboard in it.
    pub fn start_adding_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.header.adding_tag = true;
        self.header
            .tag_input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Turn the title into a text input holding the name. Enter or leaving
    /// the input renames, Escape cancels.
    pub fn start_title_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.loaded_doc() else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(doc.slug));
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_title(cx);
            }
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.header.rename = Some(TextEdit {
            input,
            _events: events,
        });
        cx.notify();
    }

    /// Stop editing the title without renaming.
    pub fn cancel_title_edit(&mut self, cx: &mut Context<Self>) {
        self.header.rename = None;
        cx.notify();
    }

    /// Rename the open document to the typed title; an empty or unchanged
    /// title renames nothing.
    pub fn commit_title(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.header.rename.take() else {
            return;
        };
        cx.notify();
        let name = edit.input.read(cx).value().trim().to_string();
        let Some(doc) = self.loaded_doc() else {
            return;
        };
        if name.is_empty() || name == doc.slug {
            return;
        }
        let result = match doc.kind.agent() {
            Some(kind) => cave_ops::rename_agent_doc(kind, &doc.slug, &name, cx),
            None if doc.kind == DocKind::Template => {
                cave_ops::rename_template(&doc.slug, &name, cx)
            }
            None => cave_ops::rename_note(&doc.slug, &name, cx),
        };
        self.header.error = result.err().map(|err| {
            warn!("Could not rename {}: {err}", doc.slug);
            format!("Could not rename {}: {err}", doc.slug).into()
        });
    }

    /// Type `name` into the open title input, for tests.
    #[cfg(test)]
    pub(super) fn type_title(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &self.header.rename {
            let name = name.to_string();
            edit.input
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }

    /// Open the icon picker with its search field focused.
    pub fn open_icon_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.header.icon_picker.is_some() || self.loaded_doc().is_none() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search icons…"));
        let events = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.header.icon_picker = Some(TextEdit {
            input,
            _events: events,
        });
        cx.notify();
    }

    pub fn close_icon_picker(&mut self, cx: &mut Context<Self>) {
        if self.header.icon_picker.take().is_some() {
            cx.notify();
        }
    }

    /// Set (or, with `None`, remove) the open document's icon and close
    /// the picker.
    pub fn choose_icon(&mut self, icon: Option<String>, cx: &mut Context<Self>) {
        self.close_icon_picker(cx);
        self.edit_header(HeaderEdit::Icon(icon), cx);
    }

    /// The icons the open picker offers for its search.
    fn icon_choices(&self, cx: &gpui::App) -> Option<Vec<&'static NoteIconEntry>> {
        let picker = self.header.icon_picker.as_ref()?;
        Some(search_note_icons(&picker.input.read(cx).value()))
    }

    /// Type `query` into the open icon search, for tests, and return the
    /// ids offered.
    #[cfg(test)]
    pub(super) fn search_icons(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<&'static str>> {
        let picker = self.header.icon_picker.as_ref()?;
        let query = query.to_string();
        picker
            .input
            .update(cx, |input, cx| input.set_value(query, window, cx));
        Some(
            self.icon_choices(cx)?
                .into_iter()
                .map(|entry| entry.id)
                .collect(),
        )
    }

    #[cfg(test)]
    pub(super) fn icon_picker_open(&self) -> bool {
        self.header.icon_picker.is_some()
    }

    /// Fold the backlinks section in or out.
    pub fn toggle_backlinks(&mut self, cx: &mut Context<Self>) {
        self.header.backlinks_open = !self.header.backlinks_open;
        cx.notify();
    }

    /// Ask the workspace to open the backlink `slug`.
    pub fn open_backlink(&mut self, slug: String, cx: &mut Context<Self>) {
        cx.emit(NoteViewEvent::OpenNote { slug, reveal: None });
    }

    /// The bar fixed above the note: the folder path and name as a
    /// breadcrumb (with the kind's badge for a template, skill or task), the
    /// save state, and the find, copy, favorite and chat buttons. With no
    /// document loaded (`session` is `None`) only the chat button is left.
    pub(super) fn render_top_bar(
        &self,
        session: Option<&NoteSession>,
        folder: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Built before the theme is borrowed: it needs `cx` itself.
        let template_picker = session
            .is_some_and(|session| session.kind() == DocKind::Note)
            .then(|| self.render_template_picker(self.reviewing(), cx));
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let chat = div().debug_selector(|| "note-chat".into()).child(
            ui::icon_button("note-chat", AppIcon::PanelRight, "Toggle agent chat")
                .when(self.chat_shown, |button| {
                    button.bg(ui::accent_tint(theme)).text_color(theme.primary)
                })
                .on_click(cx.listener(|_, _, _, cx| cx.emit(NoteViewEvent::ToggleChat))),
        );
        let bar = h_flex()
            .flex_none()
            .h(TOP_BAR_HEIGHT)
            .pl_5()
            .pr_3()
            .gap_1()
            .text_size(ui::TEXT_META)
            .text_color(muted);
        let Some(session) = session else {
            return bar.child(div().flex_1()).child(chat).into_any_element();
        };
        let is_note = session.kind() == DocKind::Note;
        let (badge, folders) = breadcrumb(session.kind(), folder);
        let separator = || {
            Icon::new(IconName::ChevronRight)
                .with_size(px(12.))
                .text_color(muted.opacity(0.7))
        };
        let reviewing = self.reviewing();
        let (dot, status, status_color): (_, SharedString, _) = match session.status() {
            // The agent's changes wait in the review; the file is as saved.
            _ if reviewing => (theme.warning, "Edited by the agent".into(), muted),
            SaveStatus::Clean => (theme.success, "Saved".into(), muted),
            SaveStatus::Edited => (theme.warning, "Edited".into(), muted),
            SaveStatus::Failed(err) => (
                theme.danger,
                format!("Save failed: {err}").into(),
                theme.danger,
            ),
        };
        let favorite = self.header.info.as_ref().is_some_and(|info| info.favorite);
        let star = is_note.then(|| {
            ui::icon_button(
                "note-favorite",
                Icon::new(IconName::Star).text_color(if favorite { theme.warning } else { muted }),
                if favorite {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                },
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_favorite(cx)))
        });
        // Notes only; disabled while the agent's changes are reviewed (the
        // editor, whose text the slides follow, is not shown then).
        let present = is_note.then(|| {
            h_flex()
                .flex_none()
                .child(
                    div().debug_selector(|| "note-present".into()).child(
                        ui::icon_button(
                            "note-present",
                            AppIcon::Presentation,
                            if reviewing {
                                super::review::REVIEWING_TOOLTIP
                            } else {
                                "Present as slides in the browser"
                            },
                        )
                        .disabled(reviewing)
                        .on_click(cx.listener(|this, _, _, cx| this.present(cx))),
                    ),
                )
                .children(template_picker)
        });
        // The breadcrumb shrinks (the name truncates) before the buttons
        // are pushed out.
        let crumbs = h_flex()
            .flex_shrink(1.)
            .min_w_0()
            .gap_1p5()
            .overflow_hidden()
            .children(badge.map(|badge| {
                div()
                    .flex_none()
                    .px_2()
                    .rounded(px(4.))
                    .bg(theme.border)
                    .child(badge)
            }))
            .children(folders.into_iter().flat_map(|part| {
                [
                    div()
                        .flex_none()
                        .child(SharedString::from(part))
                        .into_any_element(),
                    separator().into_any_element(),
                ]
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(SharedString::from(session.slug().to_string())),
            );
        bar.child(crumbs)
            .child(
                h_flex()
                    .flex_none()
                    .ml_2()
                    .gap_1p5()
                    .text_color(status_color)
                    .child(div().size(px(6.)).rounded_full().bg(dot))
                    .child(status),
            )
            .child(div().flex_1())
            // The selectors let tests find the buttons to click them.
            .child(
                div().debug_selector(|| "note-find".into()).child(
                    ui::icon_button(
                        "note-find",
                        IconName::Search,
                        if reviewing {
                            super::review::REVIEWING_TOOLTIP
                        } else {
                            "Find and replace"
                        },
                    )
                    .disabled(reviewing)
                    .on_click(cx.listener(|this, _, window, cx| this.open_find(window, cx))),
                ),
            )
            .child(
                div().debug_selector(|| "note-copy".into()).child(
                    ui::icon_button(
                        "note-copy",
                        if self.just_copied() {
                            IconName::Check
                        } else {
                            IconName::Copy
                        },
                        if reviewing {
                            super::review::REVIEWING_TOOLTIP
                        } else if self.just_copied() {
                            "Copied"
                        } else {
                            "Copy note as rich text"
                        },
                    )
                    .disabled(reviewing)
                    .on_click(cx.listener(|this, _, _, cx| this.copy_as_html(cx))),
                ),
            )
            .children(present)
            .children(star)
            .child(chat)
            .into_any_element()
    }

    /// The head of the page, scrolling with the note in its column: the
    /// icon and the title, the tags (or a skill's or task's description),
    /// the meta line, the backlinks while folded out, and a rule.
    pub(super) fn render_header(
        &self,
        session: &NoteSession,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_note = session.kind() == DocKind::Note;
        let is_agent_doc = session.kind().agent().is_some();
        let title_row = self.render_title_row(session, cx);
        // A skill or task shows its description where others have tags.
        let tags = if is_agent_doc {
            self.render_description(cx)
        } else {
            self.render_tags(cx)
        };
        let stats = self.render_stats(is_note, cx);
        let backlinks = is_note.then(|| self.render_backlinks(cx)).flatten();
        let theme = cx.theme();
        let error = self.header.error.clone().map(|error| {
            div()
                .mt_2()
                .text_size(ui::TEXT_META)
                .text_color(theme.danger)
                .child(error)
                .into_any_element()
        });
        v_flex()
            .flex_none()
            .text_size(ui::TEXT_UI)
            .child(title_row)
            .child(div().mt(px(14.)).child(tags))
            .children(stats)
            .children(backlinks)
            .children(error)
            .child(div().mt_5().mb_2().h(px(1.)).bg(theme.border))
    }

    /// The icon picker and the title (or its rename input), a real heading
    /// in the note's font.
    fn render_title_row(&self, session: &NoteSession, cx: &mut Context<Self>) -> AnyElement {
        // Skills and tasks have no icon.
        let icon_picker = session
            .kind()
            .agent()
            .is_none()
            .then(|| self.render_icon_picker(cx));
        let font = Host::core(cx).lock_config().reading_font.clone();
        let (font_family, _) = super::style::editor_font(&font, cx.theme());
        // The input and the heading share one line box, so starting a
        // rename does not move the page.
        let title = match &self.header.rename {
            Some(edit) => div()
                .flex_1()
                .min_w_0()
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.cancel_title_edit(cx);
                    }
                }))
                // A title that wrapped keeps its height while it is edited.
                .min_h(self.header.title_height.get())
                .child(
                    gpui::Styled::h(Input::new(&edit.input).appearance(false), TITLE_LINE)
                        .px_0()
                        .py_0()
                        .font_family(font_family)
                        .text_size(TITLE_SIZE)
                        .line_height(TITLE_LINE)
                        .font_weight(FontWeight::BOLD),
                )
                .into_any_element(),
            // A long title wraps.
            None => div()
                .id("note-title")
                .debug_selector(|| "note-title".into())
                .flex_1()
                .min_w_0()
                .font_family(font_family)
                .text_size(TITLE_SIZE)
                .line_height(TITLE_LINE)
                .font_weight(FontWeight::BOLD)
                .cursor_text()
                .on_click(cx.listener(|this, _, window, cx| this.start_title_edit(window, cx)))
                .child(SharedString::from(session.slug().to_string()))
                // Remember the painted height (more than one line when the
                // title wraps) for the rename input.
                .relative()
                .child({
                    let height = self.header.title_height.clone();
                    gpui::canvas(
                        move |bounds, _, _| height.set(bounds.size.height),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full()
                })
                .into_any_element(),
        };
        h_flex()
            .items_start()
            .gap_3()
            .children(icon_picker)
            .child(div().flex_1().min_w_0().pt(px(2.)).child(title))
            .into_any_element()
    }

    /// The icon button and, while open, the searchable grid of
    /// [`granit_types::NOTE_ICONS`].
    fn render_icon_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let current = self.header.info.as_ref().and_then(|info| info.icon.clone());
        // A large Kit button draws its icon at 24 px; the box is set after
        // the Kit's own sizing.
        let trigger = Button::new("note-icon")
            .ghost()
            .large()
            .icon(
                Icon::default()
                    .path(note_icon_path(current.as_deref()))
                    .text_color(theme.primary),
            )
            .size(ICON_TRIGGER)
            .rounded(ui::RADIUS_CARD)
            .bg(ui::accent_tint(theme))
            .tooltip("Change icon");
        let view = cx.weak_entity();
        let on_change = {
            let view = view.clone();
            move |open: &bool, window: &mut Window, cx: &mut gpui::App| {
                let open = *open;
                view.update(cx, |this, cx| {
                    if open {
                        this.open_icon_picker(window, cx);
                    } else {
                        this.close_icon_picker(cx);
                    }
                })
                .ok();
            }
        };
        let popover = Popover::new("note-icon-picker")
            .trigger(trigger)
            .open(self.header.icon_picker.is_some())
            .on_open_change(on_change);
        // The selector lets tests find the trigger to click it.
        let wrap = |popover: Popover| {
            div()
                .flex_none()
                .debug_selector(|| "note-icon-trigger".into())
                .child(popover)
                .into_any_element()
        };
        let (Some(picker), Some(choices)) = (&self.header.icon_picker, self.icon_choices(cx))
        else {
            return wrap(popover);
        };
        let search = picker.input.clone();
        let (primary, tint, muted, foreground, hover) = (
            theme.primary,
            ui::accent_tint(theme),
            theme.muted_foreground,
            theme.foreground,
            ui::surface_inset(theme),
        );
        wrap(popover.content(move |_, _, _| {
            // 32 px cells; the note's icon has the accent tint.
            let buttons = choices.iter().enumerate().map(|(ix, entry)| {
                let selected = current.as_deref() == Some(entry.id);
                let view = view.clone();
                let id = entry.id;
                let label = entry.label;
                div()
                    .id(("note-icon-choice", ix))
                    .size(ICON_CELL)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(ui::RADIUS_ROW)
                    .cursor_pointer()
                    .map(|cell| {
                        if selected {
                            cell.bg(tint).text_color(primary)
                        } else {
                            cell.text_color(muted)
                                .hover(move |cell| cell.bg(hover).text_color(foreground))
                        }
                    })
                    .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                    .on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.choose_icon(Some(id.to_string()), cx))
                            .ok();
                    })
                    .child(
                        Icon::default()
                            .path(note_icon_path(Some(id)))
                            .with_size(ui::icon_size()),
                    )
            });
            let remove = current.is_some().then(|| {
                let view = view.clone();
                Button::new("note-icon-remove")
                    .ghost()
                    .xsmall()
                    .label("Remove icon")
                    .on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.choose_icon(None, cx)).ok();
                    })
            });
            v_flex()
                // Eight cells and the gaps between them.
                .w(ICON_CELL * 8. + px(4.) * 7.)
                .gap_2()
                .child(Input::new(&search).small())
                .child(
                    div()
                        .id("note-icon-grid")
                        .debug_selector(|| "note-icon-grid".into())
                        .max_h(px(192.))
                        .overflow_y_scroll()
                        .child(h_flex().flex_wrap().gap_1().children(buttons)),
                )
                .children(remove)
        }))
    }

    /// The tag pills, each with a remove button, and the "Add tag" input.
    ///
    /// A pill is the tag's name (no `#`) in the tag colour on its tint, as
    /// the editor colours inline `#tags`. Its remove button takes no room
    /// until the pill is hovered (`Header::hovered_tag`, kept by `on_hover`,
    /// since a hover style cannot change the layout): then it grows in at
    /// the right end, so the pill's padding is even and its left edge stays
    /// under the pointer. A click on the pill (not its remove button) shows
    /// the tag in the Tags panel (`NoteViewEvent::OpenTag`).
    fn render_tags(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, foreground) = (theme.muted_foreground, theme.foreground);
        let (tag_color, tag_tint) = (ui::tag_color(theme), ui::tag_tint(theme));
        let tags = self
            .header
            .info
            .as_ref()
            .map(|info| info.tags.clone())
            .unwrap_or_default();
        let pill = || {
            h_flex()
                .flex_none()
                .h(TAG_HEIGHT)
                .px_2()
                .rounded_full()
                .text_size(ui::TEXT_META)
                .text_color(muted)
        };
        let pills: Vec<AnyElement> =
            tags.into_iter()
                .enumerate()
                .map(|(ix, tag)| {
                    let remove = tag.clone();
                    let hovered = self.header.hovered_tag.as_ref() == Some(&tag);
                    let name = tag.clone();
                    let open = tag.clone();
                    pill()
                        .id(("tag-pill", ix))
                        .debug_selector(move || format!("tag-pill-{ix}"))
                        .bg(tag_tint)
                        .text_color(tag_color)
                        .cursor_pointer()
                        // A click on the name shows the tag in the Tags panel.
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(NoteViewEvent::OpenTag(open.clone()))
                        }))
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            let hovered = &mut this.header.hovered_tag;
                            if *over {
                                *hovered = Some(name.clone());
                            } else if hovered.as_ref() == Some(&name) {
                                *hovered = None;
                            }
                            cx.notify();
                        }))
                        .child(SharedString::from(tag))
                        // The remove button takes no room until the pill is
                        // hovered, then grows in at its right end.
                        .child(
                            div()
                                .id(("remove-tag", ix))
                                .debug_selector(move || format!("remove-tag-{ix}"))
                                .flex_none()
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .cursor_pointer()
                                .map(|button| {
                                    if hovered {
                                        // 4 px from the name, 4 px nearer the edge.
                                        button.w(px(14.)).ml(px(4.)).mr(px(-4.))
                                    } else {
                                        button.w(px(0.)).invisible()
                                    }
                                })
                                .hover(move |button| button.text_color(foreground))
                                .tooltip(|window, cx| Tooltip::new("Remove tag").build(window, cx))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    // Only removes: the pill's own click (open
                                    // the tag) must not follow.
                                    cx.stop_propagation();
                                    this.edit_header(HeaderEdit::RemoveTag(remove.clone()), cx)
                                }))
                                .child(Icon::new(IconName::Close).with_size(px(10.))),
                        )
                        .into_any_element()
                })
                .collect();
        // "Add tag" is a dashed pill until it is clicked.
        let add = if self.header.adding_tag {
            div()
                .w(px(140.))
                .child(Input::new(&self.header.tag_input).xsmall())
                .into_any_element()
        } else {
            pill()
                .id("add-tag")
                .debug_selector(|| "add-tag".into())
                .border_1()
                .border_dashed()
                .border_color(muted.opacity(0.5))
                .cursor_pointer()
                .hover(move |pill| pill.text_color(foreground))
                .on_click(cx.listener(|this, _, window, cx| this.start_adding_tag(window, cx)))
                .child("Add tag")
                .into_any_element()
        };
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(pills)
            .child(add)
            .into_any_element()
    }

    /// A skill's or task's description input, as the Tauri app's agent
    /// document header has it: the agent (or the `/task` list) shows it.
    fn render_description(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(edit) = &self.header.description else {
            // Until the editor is installed, the description on disk.
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(SharedString::from(
                    self.header.description_saved.clone().unwrap_or_default(),
                ))
                .into_any_element();
        };
        h_flex()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Description"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "agent-doc-description".into())
                    .child(Input::new(&edit.input).small()),
            )
            .into_any_element()
    }

    /// The meta line: created and modified dates, word count, reading time
    /// and, for a note with any, "N backlinks", which folds the list of
    /// linking notes out below it.
    fn render_stats(&self, is_note: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let info = self.header.info.as_ref()?;
        let stats = &info.stats;
        let mut parts: Vec<String> = Vec::new();
        if let Some(created) = &stats.created_display {
            parts.push(format!("Created {created}"));
        }
        if let Some(modified) = &stats.modified_display {
            parts.push(format!("Modified {modified}"));
        }
        if stats.word_count > 0 {
            let words = if stats.word_count == 1 {
                "word"
            } else {
                "words"
            };
            parts.push(format!("{} {words}", stats.word_count));
            parts.push(format!("{} min read", stats.reading_minutes));
        }
        let backlinks = if is_note { info.backlinks.len() } else { 0 };
        if parts.is_empty() && backlinks == 0 {
            return None;
        }
        let theme = cx.theme();
        let mut items: Vec<AnyElement> = parts
            .into_iter()
            .map(|part| div().child(SharedString::from(part)).into_any_element())
            .collect();
        if backlinks > 0 {
            let label = if backlinks == 1 {
                "1 backlink".to_string()
            } else {
                format!("{backlinks} backlinks")
            };
            items.push(
                div()
                    .id("backlinks-toggle")
                    .debug_selector(|| "backlinks-toggle".into())
                    .cursor_pointer()
                    .text_color(theme.link)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_backlinks(cx)))
                    .child(SharedString::from(label))
                    .into_any_element(),
            );
        }
        let count = items.len();
        let separated = items.into_iter().enumerate().flat_map(|(ix, item)| {
            let dot = (ix + 1 < count).then(|| div().child("·").into_any_element());
            std::iter::once(item).chain(dot)
        });
        Some(
            h_flex()
                .mt(px(10.))
                .flex_wrap()
                .gap_x_1p5()
                .text_size(ui::TEXT_META)
                .text_color(theme.muted_foreground)
                .children(separated)
                .into_any_element(),
        )
    }

    /// The notes that link here, while the meta line's "N backlinks" is
    /// folded out.
    fn render_backlinks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let backlinks = &self.header.info.as_ref()?.backlinks;
        if backlinks.is_empty() || !self.header.backlinks_open {
            return None;
        }
        let theme = cx.theme();
        let rows: Vec<AnyElement> = backlinks
            .iter()
            .enumerate()
            .map(|(ix, meta)| {
                let slug = meta.slug.clone();
                ui::list_row(("backlink", ix), false, cx)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.open_backlink(slug.clone(), cx)),
                    )
                    .child(
                        Icon::default()
                            .path(note_icon_path(meta.icon.as_deref()))
                            .with_size(ui::icon_size())
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w_1_2()
                            .truncate()
                            .child(SharedString::from(meta.slug.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(ui::TEXT_META)
                            .text_color(theme.muted_foreground)
                            .child(SharedString::from(meta.relative_path.clone())),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("backlinks-list")
                .mt_2()
                .max_h(px(200.))
                .overflow_y_scroll()
                .children(rows)
                .into_any_element(),
        )
    }
}
