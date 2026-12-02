//! Markdown: Granit's one parser of notes, for the editor, the reader, the
//! cave's indexes, slides and the agent alike.
//!
//! Everything goes through [`Markdown`], a short-lived handle over a
//! borrowed document that parses its frontmatter lazily, once. Its methods
//! are split by subject over the child modules: reading frontmatter and
//! tags (`frontmatter`), writing a file back (`builder`), where links,
//! tags, images, headings and anchors are (`links`, whose
//! [`Markdown::link_spans`] every other pass agrees with), task lines
//! (`tasks`), alerts, passages for the RAG index, stats and export
//! (`render`), slides (`presentation`, with `highlight` and `mermaid`), and
//! a reply still streaming in (`stream`).
//!
//! Decisions and their reasons are in `architecture/markdown.md`.

mod alerts;
mod builder;
mod frontmatter;
mod highlight;
mod links;
mod mermaid;
mod passages;
mod presentation;
mod render;
mod stream;
mod tasks;

pub use alerts::{AlertKind, AlertQuery};
pub(crate) use frontmatter::{locate_frontmatter, split_frontmatter};
pub use links::{
    AnchorHeading, Heading, ImageSpan, LinkQuery, LinkSpans, TagQuery, TagSpan, WikiLinkSpan,
};
pub use mermaid::{mermaid_svg_size, MermaidError, MermaidTheme, MERMAID_FONT};
pub use passages::Passage;
pub(crate) use presentation::DeckBody;
pub use render::{cave_image_path, DocumentStats};
pub use stream::StreamSpans;
pub(crate) use tasks::TaskLine;
pub use tasks::TaskToggle;

use std::cell::OnceCell;

use granit_types::Frontmatter;

/// A short-lived handle for parsing and rendering a markdown document.
///
/// Wraps a borrowed `&str` of raw markdown and lazily parses YAML frontmatter
/// on first access. Multiple accessor calls (`.body()`, `.icon()`, `.tags()`)
/// share the same cached parse result.
///
/// The queries read the body: wrap a whole file with [`Markdown::new`], or
/// text that is only a body (the editor's, a staged body, a chat reply)
/// with [`Markdown::body_only`]; offsets are into the body either way.
/// Builder-style associated functions produce *new* markdown content, and
/// [`Markdown::rebuild`] puts a new body under an existing file's
/// frontmatter:
///
/// ```ignore
/// let content = Markdown::new_note();
/// let links = Markdown::body_only(text).link_spans();
/// let content = Markdown::new(existing).rebuild(new_body, tags, icon, favorite, presentation);
/// ```
pub struct Markdown<'a> {
    raw: &'a str,
    parsed: OnceCell<(Option<Frontmatter>, &'a str)>,
    /// Cave-relative directory (forward slashes, `""` for the cave root) that
    /// relative image sources resolve against. `None` leaves image sources
    /// untouched (content that is not a file in the cave, e.g. agent chat).
    image_base: Option<String>,
    /// URL prefix rewritten image sources start with instead of the
    /// `granit://` cave route (see [`Self::with_image_url_prefix`]).
    image_url_prefix: Option<String>,
}

impl<'a> Markdown<'a> {
    pub fn new(raw: &'a str) -> Self {
        Self {
            raw,
            parsed: OnceCell::new(),
            image_base: None,
            image_url_prefix: None,
        }
    }

    /// A document that is only a body: nothing in `body` is read as
    /// frontmatter, not even a leading `---` block (the editor's text, whose
    /// frontmatter stayed on disk).
    pub fn body_only(body: &'a str) -> Self {
        let markdown = Self::new(body);
        let _ = markdown.parsed.set((None, body));
        markdown
    }

    /// Resolve relative image sources against `dir`, the cave-relative
    /// directory of the file this markdown came from, and rewrite them to
    /// the `granit://` cave route, or the route given by
    /// [`Self::with_image_url_prefix`].
    pub fn with_image_base(mut self, dir: impl Into<String>) -> Self {
        self.image_base = Some(dir.into());
        self
    }

    /// Rewrite image sources resolved by [`Self::with_image_base`] to
    /// `prefix` followed by their percent-encoded cave-relative path (the
    /// presentation server's `/<token>/cave/`) instead of the `granit://`
    /// cave route.
    pub fn with_image_url_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.image_url_prefix = Some(prefix.into());
        self
    }

    /// The image base the renderers resolve image sources with.
    fn image_base(&self) -> Option<render::ImageBase<'_>> {
        self.image_base.as_deref().map(|dir| render::ImageBase {
            dir,
            url_prefix: self.image_url_prefix.as_deref(),
        })
    }

    /// Lazily parse frontmatter and return `(Option<Frontmatter>, body)`.
    fn parsed(&self) -> &(Option<Frontmatter>, &'a str) {
        self.parsed
            .get_or_init(|| frontmatter::extract_frontmatter(self.raw))
    }
}
