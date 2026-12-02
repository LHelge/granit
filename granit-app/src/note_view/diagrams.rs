//! Mermaid diagrams in notes: a fenced ` ```mermaid ` block is drawn as its
//! diagram while the caret is outside it, and as its source while it is
//! edited, while it renders, or when it does not render (an invalid
//! diagram, one over the core's size limit or deadline).
//!
//! granit-core renders the source to SVG ([`MermaidTheme::render`], in a
//! [`MermaidTheme`] from the app's theme, see [`super::style::mermaid_theme`])
//! and GPUI's `SvgRenderer` rasterizes it, both on the background executor.
//! The editor asks its mermaid provider for a diagram while it lays out, so
//! the provider only reads the cache; [`DiagramCache::request`] marks the
//! sources it has not seen and returns a [`DiagramTicket`] for each, which
//! the note view renders on the background executor and hands back to
//! [`DiagramCache::finish`] with the result, then repaints the editor, as
//! [`super::images`] does for image files.
//!
//! The cache holds the diagrams of one theme: a theme change
//! ([`DiagramCache::set_theme`]) drops them, so they render again in the
//! new colours, and a render started for another theme is not kept.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{RenderImage, SharedString, SvgRenderer, SMOOTH_SVG_SCALE_FACTOR};
use granit_core::markdown::MermaidError;
use granit_core::markdown::{mermaid_svg_size, MermaidTheme};

/// Why a diagram is shown as its source. Only logged.
#[derive(Debug, thiserror::Error)]
pub enum DiagramError {
    /// The core could not render the source to SVG (invalid, too large or
    /// too slow).
    #[error(transparent)]
    Render(#[from] MermaidError),

    /// GPUI could not rasterize the SVG.
    #[error(transparent)]
    Rasterize(Box<dyn std::error::Error + Send + Sync>),

    #[error("the diagram is empty")]
    Empty,
}

/// A rendered diagram: the bitmap and its logical (display) size in px.
#[derive(Clone)]
pub struct Diagram {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
}

/// Render `source` with `theme` and rasterize it. Blocking; runs on the
/// background executor.
///
/// GPUI rasterizes an SVG at [`SMOOTH_SVG_SCALE_FACTOR`] (2×) but caps each
/// side of the bitmap at 8192 px, scaling a larger diagram down to fit. So
/// the logical size is the diagram's own width ([`mermaid_svg_size`]), with
/// the height from the bitmap's proportions: a diagram over 4096 px keeps
/// its real size, its bitmap drawn a little soft rather than its text
/// shrunk.
pub fn render_diagram(
    source: &str,
    theme: &MermaidTheme,
    svg: &SvgRenderer,
) -> Result<Diagram, DiagramError> {
    let document = theme.render(source)?;
    let image = svg
        .render_single_frame(document.as_bytes(), 1.0)
        .map_err(|err| DiagramError::Rasterize(err.into()))?;
    let size = image.size(0);
    let (pixels_wide, pixels_high) = (i32::from(size.width) as f32, i32::from(size.height) as f32);
    if pixels_wide < 1. || pixels_high < 1. {
        return Err(DiagramError::Empty);
    }
    let width = mermaid_svg_size(&document)
        .map_or(pixels_wide / SMOOTH_SVG_SCALE_FACTOR, |(width, _)| width);
    let height = width * pixels_high / pixels_wide;
    if width < 1. || height < 1. {
        return Err(DiagramError::Empty);
    }
    Ok(Diagram {
        image,
        width,
        height,
    })
}

enum Entry {
    Rendering,
    Ready(Diagram),
    Failed,
}

/// A diagram [`DiagramCache::request`] marked as rendering: the source and
/// the theme it is to be drawn in. Only `request` issues one, and only a
/// ticket files a result with [`DiagramCache::finish`], so no result can be
/// filed for a diagram that was never requested, or under another theme.
pub struct DiagramTicket {
    source: String,
    theme: MermaidTheme,
}

impl DiagramTicket {
    /// Render the ticket's diagram ([`render_diagram`]). Blocking; runs on
    /// the background executor.
    pub fn render(&self, svg: &SvgRenderer) -> Result<Diagram, DiagramError> {
        render_diagram(&self.source, &self.theme, svg)
    }
}

/// Rendered diagrams by source, in one theme, shared by every editor of the
/// note view.
pub struct DiagramCache {
    theme: RefCell<MermaidTheme>,
    entries: RefCell<HashMap<String, Entry>>,
}

impl DiagramCache {
    pub fn new(theme: MermaidTheme) -> Rc<Self> {
        Rc::new(Self {
            theme: RefCell::new(theme),
            entries: RefCell::default(),
        })
    }

    /// The theme diagrams are rendered with, for tests.
    #[cfg(test)]
    pub fn theme(&self) -> MermaidTheme {
        self.theme.borrow().clone()
    }

    /// Switch to `theme`, dropping every diagram of the old one. Whether it
    /// changed (the caller then requests the open note's diagrams again).
    pub fn set_theme(&self, theme: MermaidTheme) -> bool {
        if *self.theme.borrow() == theme {
            return false;
        }
        *self.theme.borrow_mut() = theme;
        self.entries.borrow_mut().clear();
        true
    }

    /// The rendered diagram of `source`, once it is ready.
    pub fn get(&self, source: &str) -> Option<Diagram> {
        match self.entries.borrow().get(source) {
            Some(Entry::Ready(diagram)) => Some(diagram.clone()),
            _ => None,
        }
    }

    /// The diagrams of the open note: one ticket for each source not
    /// requested yet, now marked as rendering. The caller renders it
    /// ([`DiagramTicket::render`]) and hands the ticket back with the result
    /// to [`Self::finish`]. Diagrams of other sources are dropped, so a
    /// block being typed does not keep every version it went through.
    pub fn request(&self, sources: &[SharedString]) -> Vec<DiagramTicket> {
        let wanted: HashSet<&str> = sources.iter().map(|source| source.as_ref()).collect();
        let theme = self.theme.borrow();
        let mut entries = self.entries.borrow_mut();
        entries.retain(|source, _| wanted.contains(source.as_str()));
        let mut out = Vec::new();
        for source in sources {
            if !entries.contains_key(source.as_ref()) {
                entries.insert(source.to_string(), Entry::Rendering);
                out.push(DiagramTicket {
                    source: source.to_string(),
                    theme: theme.clone(),
                });
            }
        }
        out
    }

    /// Record the result of rendering the diagram `ticket` was issued for;
    /// a result for a theme no longer current, or for a source no longer
    /// wanted (it left the note meanwhile), is dropped.
    pub fn finish(&self, ticket: DiagramTicket, result: Result<Diagram, DiagramError>) {
        let DiagramTicket { source, theme } = ticket;
        if *self.theme.borrow() != theme || !self.entries.borrow().contains_key(&source) {
            return;
        }
        let entry = match result {
            Ok(diagram) => Entry::Ready(diagram),
            Err(err) => {
                log::debug!("The mermaid diagram is shown as source: {err}");
                Entry::Failed
            }
        };
        self.entries.borrow_mut().insert(source, entry);
    }

    /// The editor's mermaid provider: the diagram's bitmap and logical size.
    pub fn provider(self: &Rc<Self>) -> impl Fn(&str) -> Option<(Arc<RenderImage>, f32, f32)> {
        let cache = self.clone();
        move |source| {
            cache
                .get(source)
                .map(|diagram| (diagram.image, diagram.width, diagram.height))
        }
    }

    /// How many diagrams are ready, for tests.
    #[cfg(test)]
    pub fn ready(&self) -> usize {
        self.entries
            .borrow()
            .values()
            .filter(|entry| matches!(entry, Entry::Ready(_)))
            .count()
    }

    /// How many diagrams failed to render, for tests.
    #[cfg(test)]
    pub fn failed(&self) -> usize {
        self.entries
            .borrow()
            .values()
            .filter(|entry| matches!(entry, Entry::Failed))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use super::*;

    fn theme(text: &str) -> MermaidTheme {
        MermaidTheme {
            dark: true,
            background: "#1e1e2e".into(),
            surface: "#181825".into(),
            surface_alt: "#11111b".into(),
            line: "#a6adc8".into(),
            text: text.into(),
            accent: "#cba6f7".into(),
            font_family: "sans-serif".into(),
        }
    }

    fn image() -> Diagram {
        Diagram {
            image: Arc::new(RenderImage::new(smallvec_frame())),
            width: 10.,
            height: 5.,
        }
    }

    fn smallvec_frame() -> Vec<image::Frame> {
        vec![image::Frame::new(image::RgbaImage::new(2, 2))]
    }

    #[test]
    fn requests_are_made_once_per_source_and_other_sources_are_dropped() {
        let cache = DiagramCache::new(theme("#cdd6f4"));
        let a: SharedString = "graph TD\nA-->B".into();
        let b: SharedString = "graph TD\nB-->C".into();
        let mut tickets = cache.request(&[a.clone(), b.clone()]).into_iter();
        let (Some(for_a), Some(for_b), None) = (tickets.next(), tickets.next(), tickets.next())
        else {
            panic!("one ticket per new source");
        };
        assert!(cache.request(&[a.clone(), b.clone()]).is_empty());
        cache.finish(for_a, Ok(image()));
        cache.finish(for_b, Err(DiagramError::Empty));
        assert!(cache.get(&a).is_some());
        assert!(cache.get(&b).is_none(), "a failed diagram stays source");
        assert!(cache.request(from_ref(&b)).is_empty(), "not retried");
        // `a` left the note: requesting it again renders it again.
        let again: Vec<String> = cache
            .request(from_ref(&a))
            .into_iter()
            .map(|ticket| ticket.source)
            .collect();
        assert_eq!(again, [a.to_string()]);
    }

    #[test]
    fn a_render_finishing_after_its_source_left_the_note_is_dropped() {
        let cache = DiagramCache::new(theme("#cdd6f4"));
        let a: SharedString = "graph TD\nA-->B".into();
        let b: SharedString = "graph TD\nB-->C".into();
        let for_a = cache.request(from_ref(&a)).pop().unwrap();
        // The block was edited into `b` before `a` finished.
        cache.request(from_ref(&b));
        cache.finish(for_a, Ok(image()));
        assert!(cache.get(&a).is_none());
        assert_eq!(cache.ready(), 0);
    }

    #[test]
    fn a_theme_change_drops_the_diagrams_and_late_results() {
        let cache = DiagramCache::new(theme("#cdd6f4"));
        let a: SharedString = "graph TD\nA-->B".into();
        let for_a = cache.request(from_ref(&a)).pop().unwrap();
        assert!(!cache.set_theme(cache.theme()), "unchanged");
        assert!(cache.set_theme(theme("#4c4f69")));
        cache.finish(for_a, Ok(image()));
        assert!(cache.get(&a).is_none(), "rendered for the old theme");
        assert_eq!(cache.request(from_ref(&a)).len(), 1);
    }
}
