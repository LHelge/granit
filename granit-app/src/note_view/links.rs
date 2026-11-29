//! Wiki-links in the editor: following clicked links through the cave
//! resolver, opening external URLs, marking broken links, and the `[[`
//! completion popup (which also completes `> [!` alert markers, see
//! [`super::alerts`], and inline `#tags`, see [`super::tags`]).
//!
//! The editor crate has no completion API, so the view drives the popup: it
//! watches `Changed` / `SelectionChanged`, finds the unclosed `[[` before
//! the caret, anchors a list at the editor's caret box, and intercepts the
//! editor's own Up/Down/Enter/Tab/Escape actions in the capture phase while
//! the list is open.

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::FluentBuilder, px, Anchor, AnyElement, App,
    AppContext as _, Context, Div, EntityInputHandler, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Task, Window,
};
use gpui_kit::component::ActiveTheme;
use granit_core::cave::CaveError;
use granit_core::markdown::{LinkSpans, Markdown};
use log::warn;
use zorite_editor::Diagnostic;
use zorite_markdown::syntax::LinkHit;

use super::style::{self, HoveredLink};
use super::tags::{self, TagIndex};
use super::wiki_links::{self, Candidate, CandidateKind};
use super::{alerts, DocKind, NoteView, NoteViewEvent, Reveal};
use crate::cave_ops;
use crate::host::Host;
use crate::ui;

/// Most entries the popup lists.
const COMPLETION_LIMIT: usize = 50;

/// What the popup completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompletionKind {
    /// A `[[` wiki-link.
    Link,
    /// A `> [!` alert marker.
    Alert,
    /// An inline `#tag`.
    Tag,
}

/// The open `[[` (or `> [!`, or `#`) completion popup.
pub struct LinkCompletion {
    kind: CompletionKind,
    /// Byte offset of the `[[` (or `[!`, or `#`) being completed.
    start: usize,
    items: Vec<Candidate>,
    selected: usize,
    scroll: ScrollHandle,
}

impl LinkCompletion {
    #[cfg(test)]
    pub fn labels(&self) -> Vec<&str> {
        self.items.iter().map(|item| item.label.as_str()).collect()
    }

    #[cfg(test)]
    pub fn selected(&self) -> usize {
        self.selected
    }
}

/// The cave's tags for `#` completion and their background rebuild.
#[derive(Default)]
pub struct TagCompletion {
    /// The last tags counted; serves until fresh ones arrive.
    index: TagIndex,
    /// Bumped by every cave change (`NoteView::refresh_links`).
    generation: u64,
    /// The generation `index` was counted for.
    built_for: Option<u64>,
    /// The generation the running build counts for.
    building: Option<u64>,
    /// The `#` that asked while the index was not current.
    waiting: Option<usize>,
    /// The running build; replacing it cancels an older one.
    refresh: Option<Task<()>>,
}

impl TagCompletion {
    /// The cave changed: count the tags again when a `#` next asks.
    pub fn invalidate(&mut self) {
        self.generation += 1;
    }

    /// Another cave opened: its tags are counted afresh, none of the old
    /// ones served meanwhile.
    pub fn clear(&mut self) {
        self.index = TagIndex::default();
        // A build still counting the old cave must not land in the new one.
        self.refresh = None;
        self.building = None;
        self.waiting = None;
        self.invalidate();
    }
}

/// Whether `url` may be handed to the OS opener: http(s) and mailto only,
/// with no whitespace or control characters. Link targets are note content,
/// so other schemes (`file:`, app handlers) are refused.
pub fn is_safe_external_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let allowed = ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len());
    allowed && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// What is being completed at `cursor`: the `[[` link being typed, else
/// the `> [!` alert marker, else the inline `#tag` (the core's
/// [`Markdown::tag_query`]), with its start offset and the typed query.
fn completion_query(
    text: &str,
    spans: &LinkSpans,
    cursor: usize,
) -> Option<(CompletionKind, usize, String)> {
    if let Some(query) = wiki_links::link_query(text, spans, cursor) {
        return Some((CompletionKind::Link, query.start, query.query));
    }
    if let Some(query) = alerts::alert_query(text, spans, cursor) {
        return Some((CompletionKind::Alert, query.start, query.typed));
    }
    Markdown::tag_query(text, spans, cursor)
        .map(|query| (CompletionKind::Tag, query.start, query.typed))
}

/// Open an `[text](url)` link or bare URL in the system browser.
pub fn open_external_link(url: &SharedString, cx: &mut App) {
    if is_safe_external_url(url) {
        cx.open_url(url);
    } else {
        warn!("Not opening the link {url}");
    }
}

impl NoteView {
    /// The completion popup, while it is open.
    #[cfg(test)]
    pub(super) fn completion(&self) -> Option<&LinkCompletion> {
        self.completion.as_ref()
    }

    /// Underline the open note's wiki-links whose target does not resolve.
    /// The editor has one link color, so broken links are its diagnostics,
    /// drawn muted (`style::diagnostic_style`).
    pub(super) fn mark_broken_links(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        // A template's links are filled in when a note is made from it
        // (`[[{{ yesterday }}]]`), a task's when it is sent, so none of
        // them counts as broken. (Skills are never rendered: theirs are.)
        if self.links_are_placeholders() {
            editor.update(cx, |editor, cx| editor.set_diagnostics(Vec::new(), cx));
            return;
        }
        let spans = self.link_spans.get(editor.read(cx).text());
        let diagnostics = self
            .links
            .broken_ranges(&spans)
            .into_iter()
            .map(|range| Diagnostic { range })
            .collect();
        editor.update(cx, |editor, cx| editor.set_diagnostics(diagnostics, cx));
    }

    /// Style the link the pointer moved onto (`None`: off every link) by
    /// what it points to (`style::link_hover_style`). The editor says only
    /// the target, so a wiki-link is told from a `#tag` (both are pages to
    /// it) by the core's link spans; a template's or task's links are
    /// placeholders and never broken.
    pub(super) fn style_hovered_link(&mut self, hit: Option<&LinkHit>, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let style = style::link_hover_style(cx.theme(), self.hovered_link(hit, cx));
        editor.update(cx, |editor, cx| editor.set_link_hover_style(style, cx));
    }

    /// What kind of link `hit` is in the open document.
    pub(super) fn hovered_link(&mut self, hit: Option<&LinkHit>, cx: &App) -> HoveredLink {
        match hit {
            Some(LinkHit::Url(_)) => HoveredLink::Link,
            Some(LinkHit::Page(target)) => {
                let is_wiki_link = self
                    .spans(cx)
                    .is_some_and(|spans| spans.links.iter().any(|link| &link.target == target));
                if !is_wiki_link {
                    HoveredLink::Other
                } else if self.links_are_placeholders() || self.links.is_resolved(target) {
                    HoveredLink::Link
                } else {
                    HoveredLink::Broken
                }
            }
            Some(LinkHit::BlockRef(_)) | None => HoveredLink::Other,
        }
    }

    /// The wiki-links, code and anchors of the editor's text.
    fn spans(&mut self, cx: &App) -> Option<Rc<LinkSpans>> {
        let editor = self.editor.clone()?;
        Some(self.link_spans.get(editor.read(cx).text()))
    }

    /// The byte ranges of the broken links marked in the open note.
    #[cfg(test)]
    pub(super) fn broken_links(&self, cx: &App) -> Vec<std::ops::Range<usize>> {
        let Some(text) = self.text(cx) else {
            return Vec::new();
        };
        if self.links_are_placeholders() {
            return Vec::new();
        }
        self.links.broken_ranges(&Markdown::link_spans(text))
    }

    /// Open, refilter or close the popup for the caret's position. Only a
    /// text change (`typed`) opens it; a caret move keeps it in step or
    /// closes it.
    pub(super) fn update_completion(
        &mut self,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.spans(cx).and_then(|spans| {
            let editor = self.editor.as_ref()?.read(cx);
            completion_query(editor.text(), &spans, editor.cursor())
        });
        let Some((kind, start, query)) = query else {
            self.dismissed_link = None;
            self.close_completion(cx);
            return;
        };
        if self.dismissed_link == Some(start) {
            return;
        }
        let reopen = self
            .completion
            .as_ref()
            .is_some_and(|completion| completion.start == start && completion.kind == kind);
        if !typed && !reopen {
            self.close_completion(cx);
            return;
        }
        let items = match kind {
            CompletionKind::Link => self.links.complete(&query, COMPLETION_LIMIT),
            CompletionKind::Alert => alerts::complete(&query),
            CompletionKind::Tag => {
                self.request_tags(start, window, cx);
                self.tags.index.complete(&query, COMPLETION_LIMIT)
            }
        };
        if items.is_empty() {
            self.close_completion(cx);
            return;
        }
        self.completion = Some(LinkCompletion {
            kind,
            start,
            items,
            selected: 0,
            scroll: ScrollHandle::new(),
        });
        // The caret box comes from the editor's last paint; render again
        // once it reflects this edit.
        self.schedule_after_paint(window, cx);
        cx.notify();
    }

    /// Make sure the cave's tags for `#` completion are current: when the
    /// cave changed since the shown index was built (and no build for the
    /// change runs yet), count them again on the background executor
    /// (`Cave::tag_counts` reads every note, so never on the keystroke).
    /// Meanwhile the last index serves; `start`, the `#` that asked, gets
    /// its popup once the fresh one arrives.
    fn request_tags(&mut self, start: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tags = &mut self.tags;
        if tags.built_for == Some(tags.generation) {
            return;
        }
        tags.waiting = Some(start);
        if tags.building == Some(tags.generation) {
            return;
        }
        let generation = tags.generation;
        tags.building = Some(generation);
        let core = Host::core(cx);
        let query = cx.background_spawn(async move { core.with_cave(|cave| cave.tag_counts()) });
        // Replacing the field drops (cancels) a build for an older change.
        tags.refresh = Some(cx.spawn_in(window, async move |this, cx| {
            let result = query.await;
            this.update_in(cx, |this, window, cx| {
                this.tags.refresh = None;
                this.tags.building = None;
                match result {
                    Ok(counts) => {
                        this.tags.index = TagIndex::new(counts);
                        this.tags.built_for = Some(generation);
                    }
                    Err(CaveError::NoCaveOpen) => {
                        this.tags.index = TagIndex::default();
                        this.tags.built_for = Some(generation);
                    }
                    // The last index stays; the next cave change retries.
                    Err(err) => {
                        warn!("Could not list the cave's tags: {err}");
                        this.tags.built_for = Some(generation);
                    }
                }
                this.tags_arrived(window, cx);
            })
            .ok();
        }));
    }

    /// Fresh tags arrived: refilter an open `#` popup with their counts, or
    /// open the one the `#` still under the caret asked for.
    fn tags_arrived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.tags.waiting.take();
        let open = self
            .completion
            .as_ref()
            .is_some_and(|completion| completion.kind == CompletionKind::Tag);
        let at = self.spans(cx).and_then(|spans| {
            let editor = self.editor.as_ref()?.read(cx);
            match completion_query(editor.text(), &spans, editor.cursor())? {
                (CompletionKind::Tag, start, _) => Some(start),
                _ => None,
            }
        });
        if open || (at.is_some() && at == waiting) {
            self.update_completion(at == waiting, window, cx);
        }
    }

    fn close_completion(&mut self, cx: &mut Context<Self>) {
        if self.completion.take().is_some() {
            cx.notify();
        }
    }

    /// Move the popup selection by `delta`, wrapping around.
    fn move_completion(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(completion) = &mut self.completion else {
            return;
        };
        let len = completion.items.len() as isize;
        completion.selected = (completion.selected as isize + delta).rem_euclid(len) as usize;
        completion.scroll.scroll_to_item(completion.selected);
        cx.notify();
    }

    /// Close the popup and keep it closed for this `[[`.
    fn dismiss_completion(&mut self, cx: &mut Context<Self>) {
        if let Some(completion) = self.completion.take() {
            self.dismissed_link = Some(completion.start);
            cx.notify();
        }
    }

    /// Insert the entry at `ix` (the selected one for `None`) and close the
    /// link with `]]`.
    pub(super) fn accept_completion(
        &mut self,
        ix: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        let Some(item) = completion.items.get(ix.unwrap_or(completion.selected)) else {
            return;
        };
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let Some(spans) = self.spans(cx) else {
            return;
        };
        let applied = editor.update(cx, |editor, cx| {
            let (text, cursor) = (editor.text(), editor.cursor());
            // Only apply to the link (or marker) the popup was opened for.
            if completion_query(text, &spans, cursor).map(|(kind, start, _)| (kind, start))
                != Some((completion.kind, completion.start))
            {
                return false;
            }
            let (range, insert) = match completion.kind {
                CompletionKind::Link => {
                    wiki_links::completion_edit(text, completion.start, cursor, &item.label)
                }
                CompletionKind::Alert => {
                    alerts::completion_edit(completion.start, cursor, &item.label)
                }
                CompletionKind::Tag => match Markdown::tag_query(text, &spans, cursor) {
                    Some(query) => tags::completion_edit(&query, &item.label),
                    None => return false,
                },
            };
            editor.replace_range(range, &insert, cx);
            true
        });
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
        if applied {
            // `replace_range` does not emit `Changed`; record the edit here.
            self.note_edited(window, cx);
            self.mark_broken_links(cx);
        }
    }

    /// Follow a clicked wiki-link or `#tag`. The editor sends the same event
    /// for `[[links]]`, `#tags`, property pills and block refs, and also for
    /// link syntax inside fenced code, so the view looks up what was under
    /// the press in the core's spans: a tag asks the workspace to show it
    /// ([`NoteViewEvent::OpenTag`]), a wiki-link is followed, and anything
    /// else (a `#word` in code) does nothing.
    pub(super) fn follow_wiki_link(
        &mut self,
        payload: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let press = self.last_press.take();
        let offset = press.and_then(|position| {
            editor.update(cx, |editor, cx| {
                let utf16 = editor.character_index_for_point(position, window, cx)?;
                Some(wiki_links::byte_offset_from_utf16(editor.text(), utf16))
            })
        });
        let Some(spans) = self.spans(cx) else {
            return;
        };
        if let Some(tag) = offset.and_then(|offset| spans.tag_at(offset)) {
            cx.emit(NoteViewEvent::OpenTag(tag.name.clone()));
            return;
        }
        let target = match offset {
            Some(offset) => spans.link_at(offset),
            None => spans
                .links
                .iter()
                .find(|link| link.target == payload.as_ref()),
        }
        .map(|link| link.target.clone());
        if let Some(target) = target {
            self.navigate_to_link(&target, cx);
        }
    }

    /// Ask the workspace to open the note `target` resolves to, at its
    /// heading when it is an anchor. A broken target creates the note (in
    /// the cave root, as the web app does) and opens it; in a template or
    /// task it does nothing, since its targets may be Tera placeholders, and
    /// neither does it in a skill: a click in an agent file never creates a
    /// note (its broken links are still marked).
    pub(super) fn navigate_to_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let in_template = self.doc().is_some_and(|doc| doc.kind != DocKind::Note);
        let resolved = Host::core(cx).with_cave(|cave| {
            let Some(href) = cave.resolve_link(target) else {
                return Ok(None);
            };
            // Notes take precedence over anchors, so only a non-note target
            // carries a `#anchor` (and a slug may itself contain `#`).
            Ok(Some(match cave.lookup_slug(target) {
                Some(_) => (href, None),
                None => match href.rsplit_once('#') {
                    Some((slug, anchor)) => (slug.to_string(), Some(anchor.to_string())),
                    None => (href, None),
                },
            }))
        });
        let (slug, anchor) = match resolved {
            Ok(Some(found)) => found,
            Ok(None) if in_template => return,
            Ok(None) => match cave_ops::create_linked_note(target, cx) {
                Ok(meta) => (meta.slug, None),
                Err(err) => {
                    warn!("Could not create the note [[{target}]]: {err}");
                    return;
                }
            },
            Err(err) => {
                warn!("Could not resolve [[{target}]]: {err}");
                return;
            }
        };
        cx.emit(NoteViewEvent::OpenNote {
            slug,
            reveal: anchor.map(Reveal::Anchor),
        });
    }

    /// Capture the editor's navigation keys while the popup is open, so they
    /// move the selection, accept or dismiss instead of editing. Capture
    /// listeners on an ancestor run before the editor's own action handlers.
    pub(super) fn intercept_completion_keys(&self, area: Div, cx: &mut Context<Self>) -> Div {
        if self.completion.is_none() {
            return area;
        }
        area.capture_action(cx.listener(|this, _: &zorite_editor::Up, _, cx| {
            this.move_completion(-1, cx);
            cx.stop_propagation();
        }))
        .capture_action(cx.listener(|this, _: &zorite_editor::Down, _, cx| {
            this.move_completion(1, cx);
            cx.stop_propagation();
        }))
        .capture_action(cx.listener(|this, _: &zorite_editor::Newline, window, cx| {
            this.accept_completion(None, window, cx);
            cx.stop_propagation();
        }))
        .capture_action(cx.listener(|this, _: &zorite_editor::Indent, window, cx| {
            this.accept_completion(None, window, cx);
            cx.stop_propagation();
        }))
        .capture_action(cx.listener(|this, _: &zorite_editor::Dismiss, _, cx| {
            this.dismiss_completion(cx);
            cx.stop_propagation();
        }))
    }

    /// The popup, anchored below the `[[` it completes (above when there is
    /// no room). Nothing until the editor has painted that offset.
    pub(super) fn render_completion(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let completion = self.completion.as_ref()?;
        let caret = self
            .editor
            .as_ref()?
            .read(cx)
            .bounds_for_offset(completion.start)?;
        let theme = cx.theme();
        let rows = completion.items.iter().enumerate().map(|(ix, item)| {
            let (detail, muted): (Option<SharedString>, bool) = match &item.kind {
                CandidateKind::Note => (None, false),
                CandidateKind::Anchor { note } => (Some(format!("# in {note}").into()), false),
                CandidateKind::Broken => (Some("no note yet".into()), true),
                CandidateKind::Create => (Some("new note".into()), true),
                CandidateKind::Alert { detail } => (Some((*detail).into()), false),
                CandidateKind::Tag { count } => (Some(count.to_string().into()), false),
            };
            // A tag is shown as written in the text; only its name is
            // inserted.
            let label = match item.kind {
                CandidateKind::Tag { .. } => format!("#{}", item.label),
                _ => item.label.clone(),
            };
            let selected = ix == completion.selected;
            // An alert's label is short and its description long: the
            // description gives way instead of the label.
            let alert = completion.kind == CompletionKind::Alert;
            div()
                .id(ix)
                .flex()
                .flex_row()
                .gap_2()
                .items_center()
                .px_2()
                .py_1()
                .rounded(ui::RADIUS_ROW)
                .when(selected, |row| {
                    row.bg(ui::accent_tint(theme)).text_color(theme.primary)
                })
                .child(
                    div()
                        .map(|label| {
                            if alert {
                                label.flex_none()
                            } else {
                                label.flex_1()
                            }
                        })
                        .min_w_0()
                        .truncate()
                        .when(muted, |label| label.italic())
                        .child(SharedString::from(label)),
                )
                .children(detail.map(|detail| {
                    div()
                        .map(|detail| {
                            if alert {
                                detail.flex_1().min_w_0().truncate()
                            } else {
                                detail.flex_none()
                            }
                        })
                        .text_size(ui::TEXT_META)
                        .text_color(theme.muted_foreground)
                        .child(detail)
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.accept_completion(Some(ix), window, cx);
                        cx.stop_propagation();
                    }),
                )
        });
        let list = div()
            .id("link-completion")
            .w(px(320.))
            .max_h(px(260.))
            .overflow_y_scroll()
            .track_scroll(&completion.scroll)
            .p_1()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_size(ui::TEXT_UI)
            .border_1()
            .border_color(theme.border)
            .rounded(ui::RADIUS_CONTROL)
            .shadow_md()
            .children(rows);
        Some(
            deferred(
                anchored()
                    .attach(caret, Anchor::BottomLeft)
                    .offset(point(px(0.), px(4.)))
                    .child(list),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::is_safe_external_url;

    #[test]
    fn only_web_and_mail_urls_are_opened() {
        assert!(is_safe_external_url("https://example.com"));
        assert!(is_safe_external_url("HTTP://example.com"));
        assert!(is_safe_external_url("mailto:a@b.c"));
        assert!(!is_safe_external_url("file:///etc/passwd"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url(" https://x"));
        assert!(!is_safe_external_url("https://"));
    }
}
