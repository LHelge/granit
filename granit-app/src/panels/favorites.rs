//! The favorites panel: quick access to the notes starred with the
//! `favorite` frontmatter field, as the Tauri app's Favorites tab lists
//! them. A click opens the note; the open note is highlighted.
//!
//! The list is [`cave_ops::list_favorites`], reread on the background
//! executor after every cave change while the panel is shown (a hidden panel
//! is marked stale and rereads it once shown again). The rows change when
//! the read lands, not within the event; a newer refresh drops an older one.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Task, Window,
};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use granit_core::cave::{CaveError, DocumentMeta};
use log::warn;

use super::{empty_message, error_line, PanelEvent};
use crate::assets::note_icon_path;
use crate::cave_ops;
use crate::events::CaveEvents;
use crate::ui;

pub struct FavoritesPanel {
    favorites: Vec<DocumentMeta>,
    /// The notes whose agent changes wait for review, by slug.
    pending: std::collections::HashSet<String>,
    /// The note open in the main area.
    active: Option<String>,
    /// Whether the panel is the sidebar's shown tab.
    visible: bool,
    /// A cave change happened while hidden: reread the list once shown.
    stale: bool,
    error: Option<SharedString>,
    /// The refresh in flight; replacing it cancels the older one.
    _refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for FavoritesPanel {}

impl FavoritesPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.subscribe(&CaveEvents::entity(cx), |this, _, _, cx| {
            if this.visible {
                this.refresh(cx);
            } else {
                this.stale = true;
                // A result still in flight is out of date: drop it.
                this._refresh = None;
            }
        })];
        Self {
            favorites: Vec::new(),
            pending: Default::default(),
            active: None,
            visible: false,
            stale: true,
            error: None,
            _refresh: None,
            _subscriptions: subscriptions,
        }
    }

    /// The panel was shown or hidden; a stale panel refreshes when shown.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible && self.stale {
            self.refresh(cx);
        }
    }

    /// The note open in the main area changed.
    pub fn set_active(&mut self, slug: Option<String>, cx: &mut Context<Self>) {
        self.active = slug;
        cx.notify();
    }

    /// Reread the favorite notes on the background executor. Replacing
    /// `_refresh` drops (cancels) a refresh still running, so an older
    /// result, a previous cave's included, never lands after a newer one.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.stale = false;
        let query = cave_ops::list_favorites(cx);
        self._refresh = Some(cx.spawn(async move |this, cx| {
            let result = query.await;
            this.update(cx, |this, cx| {
                // Read with the list, so the dots match the rows shown.
                this.pending = crate::review_ops::pending_summary(cx)
                    .into_iter()
                    .map(|entry| entry.slug)
                    .collect();
                match result {
                    Ok(favorites) => {
                        this.favorites = favorites;
                        this.error = None;
                    }
                    Err(CaveError::NoCaveOpen) => this.favorites.clear(),
                    Err(err) => {
                        warn!("Could not list the favorites: {err}");
                        this.error = Some(format!("Could not list the favorites: {err}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Ask the workspace to open the note `slug`.
    pub fn open(&mut self, slug: String, cx: &mut Context<Self>) {
        cx.emit(PanelEvent::OpenNote { slug, reveal: None });
    }

    /// The listed slugs, for tests.
    #[cfg(test)]
    pub fn slugs(&self) -> Vec<String> {
        self.favorites
            .iter()
            .map(|meta| meta.slug.clone())
            .collect()
    }

    /// The note shown as open, for tests.
    #[cfg(test)]
    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::panel_header("Favorites", cx)
            .child(div().pr_1().child(ui::count(self.favorites.len(), cx)))
    }

    fn render_row(
        &self,
        ix: usize,
        meta: &DocumentMeta,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = cx.theme();
        let slug = meta.slug.clone();
        let active = self.active.as_deref() == Some(slug.as_str());
        let open_slug = slug.clone();
        ui::list_row(("favorite", ix), active, cx)
            .child(
                Icon::default()
                    .path(note_icon_path(meta.icon.as_deref()))
                    .with_size(ui::row_icon_size())
                    .text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(slug.clone())),
            )
            .when(self.pending.contains(&slug), |row| {
                let selector = format!("favorite-review-{slug}");
                row.child(
                    ui::review_dot(("favorite-review", ix), cx).debug_selector(move || selector),
                )
            })
            .child(
                Icon::new(IconName::Star)
                    .with_size(ui::row_mark_size())
                    .text_color(theme.warning),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open(open_slug.clone(), cx)))
            .into_any_element()
    }
}

impl Render for FavoritesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<gpui::AnyElement> = self
            .favorites
            .clone()
            .iter()
            .enumerate()
            .map(|(ix, meta)| self.render_row(ix, meta, cx))
            .collect();
        let list = if rows.is_empty() {
            empty_message(
                "No favorites. Star a note, above its text, to keep it here.",
                cx,
            )
            .into_any_element()
        } else {
            div()
                .id("favorites-list")
                .size_full()
                .overflow_y_scroll()
                .px_2()
                .children(rows)
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_header(cx))
            .child(div().flex_1().min_h_0().child(list))
            .children(error_line(self.error.clone(), cx))
    }
}
