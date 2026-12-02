//! Presentation rendering: a note's markdown split into slides and
//! assembled into a standalone HTML page, which the presentation server
//! ([`crate::present`]) serves to the browser.
//!
//! # DOM contract
//!
//! The page is a complete HTML document. Its `<head>` carries the built-in
//! base stylesheet followed by a `<link>` to the cave's template CSS, so the
//! template always wins the cascade. The base stylesheet first declares the
//! cascade layers `@layer granit-base, granit-components;`; its unlayered
//! rules are the mechanics (active-slide toggle, inactive slides hidden with
//! `!important`, canvas scaling, overflow clipping, cursor hiding, the
//! "presentation ended" notice), its visual defaults (transitions, steps)
//! are in `granit-base`, so an unlayered template rule beats them whatever
//! its specificity. The `<body>` holds one
//! `<section class="slide" data-index="n" data-number="n+1" data-hash="h">`
//! per slide containing reader-compatible rendered markdown; exactly one
//! section has the `active` class. `data-hash` ([`Slide::hash`]) changes
//! only with the slide's content and layout classes: the page script
//! replaces a section on a live update only when its hash changed, so a
//! template must not keep state of its own in a section's DOM. Custom
//! properties carry the rest, so templates can use
//! them in `calc()` and `content:` — on `<body>`: `--slide-count` (number),
//! `--deck-title`, `--deck-created`, `--deck-modified` (strings; the note's
//! slug and its frontmatter dates as `YYYY-MM-DD`, empty when absent); on
//! each section: `--slide-index` and `--slide-number` (numbers),
//! `--slide-heading` (the slide's first heading) and `--slide-chapter` (the
//! latest level-1 heading up to and including the slide; strings, empty when
//! there is none). Slides are laid out on a
//! fixed logical canvas of [`SLIDE_WIDTH`] × [`SLIDE_HEIGHT`] CSS pixels,
//! exposed to templates as the `--slide-width` / `--slide-height` custom
//! properties, and scaled to fit the viewport. Content that does not fit a
//! slide is clipped.
//!
//! # Splitting
//!
//! Slides are separated by thematic breaks (`---`, `***`, `___`), detected
//! on the pulldown-cmark event stream so a `---` inside a fenced code block
//! or a table never splits. Empty slides are dropped; a note without a
//! separator is a one-slide presentation. Note that CommonMark reads a
//! `---` directly under a line of text as a setext heading underline, so a
//! separator needs a blank line before it.
//!
//! The split also tells which slide a body byte offset (the editor's caret)
//! is in: [`Markdown::slide_at`] / [`DeckBody::slide_at`], from each kept
//! slide's [`Slide::end`]. An offset on a separator belongs to the slide it
//! closes, one in a dropped empty slide to the next kept slide (the last
//! one after it).
//!
//! # Content rules
//!
//! Wiki-links flatten to their label text, task checkboxes render disabled,
//! `{#id}` heading anchors are stripped while the `{.class}` attributes of a
//! slide's first heading move onto the `<section>` as layout classes (any
//! name except the reserved `slide`, `active` and `entered`; `steps` is read by the
//! page script, see below), relative image sources
//! point at
//! the cave file route, HTML comments are dropped (so they can hold speaker
//! notes) and any other raw HTML is escaped. A fenced block in a language
//! syntect knows is highlighted on the server (`super::highlight`): still
//! `<pre data-lang="x"><code class="language-x">`, its text in `<span>`s of the token
//! classes `tok-comment`, `tok-keyword`, `tok-string`, `tok-number`,
//! `tok-function`, `tok-type`, `tok-constant` and `tok-punctuation`
//! (punctuation and operators), the rest bare; an unknown or missing
//! language, and a block over 32 KiB, stay plain escaped code. A fenced
//! `mermaid` block is drawn on the server (`super::mermaid`'s slide
//! variant) as `<div class="mermaid">` holding an inline SVG whose colours
//! are the slide's custom properties and whose ids are scoped by a
//! per-deck diagram id (`mermaid-<hash of the source>`, `-2` … for a
//! repeat); one that does not render stays the plain code block. The page
//! loads no script but its own. GitHub alerts (`> [!NOTE]` …) render with the note
//! reader's markup: `<div class="markdown-alert markdown-alert-<type>">`
//! starting with `<p class="markdown-alert-title">` (an inline SVG icon and
//! the type's name), then the alert's content; plain blockquotes stay
//! `<blockquote>`, nested either way.
//!
//! # Components
//!
//! The base stylesheet's `granit-components` layer (declared after
//! `granit-base`, so both lose to any unlayered template rule) gives slides
//! their defaults, all driven by custom properties on `:root`: colours
//! (`--slide-bg`, `--slide-fg`, `--accent`, `--muted`, `--surface`,
//! `--line`), fonts (`--font-body`, `--font-heading`, `--font-code`),
//! spacing (`--slide-padding-x`, `--slide-padding-y`, `--slide-gap`), the
//! alert boxes (`--box-radius` and one colour per type, `--box-note`,
//! `--box-tip`, `--box-important`, `--box-warning`, `--box-caution`: a fill
//! mixed from it and the label in it; the icon is hidden), the code token
//! colours (`--code-<token>` for each `tok-<token>` class, defaulting to the
//! muted colour for comments, the box colours for the coloured tokens and
//! the text colour for punctuation), diagrams (`.mermaid`: centred, the SVG
//! scaled down to the box's width and, as a block of the slide, which then
//! becomes a flex column, to the height left; inside another block at most
//! half the canvas high) and the layout
//! classes of a slide's first heading: `title`, `section`, `center`,
//! `split` (text left; the first paragraph holding an image fills the
//! right half, else the last block moves there unless it is the only one,
//! so a heading and a paragraph split and a lone heading does not; the
//! left blocks are kept left by their `max-width`, not the section's
//! padding, which a template may set),
//! `quote` (a large blockquote, the paragraph after it or its own last
//! paragraph as the attribution) and `image` (the first image paragraph
//! fills the slide, the rest of the text over it at the bottom). Classes
//! combine (`{.split .steps}`).
//!
//! # Live updates
//!
//! [`DeckBody::fragment`] is the deck's slides as a `<div id="granit-deck">`
//! whose `style` is the `<body>`'s custom properties and whose
//! `data-template` is the template CSS URL, holding the sections (none
//! active). On a change the page script fetches it, keeps every section
//! whose `data-hash` is unchanged (copying its `data-index`, `data-number`
//! and `style` over), adds the new ones, removes the rest in order, sets the
//! `<body>`'s `style`, points the template `<link>` at `data-template` when
//! it differs, and shows the current slide again, clamped to the new count,
//! without a transition. A kept section keeps its step classes; when the
//! current slide's section was replaced, the new one gets as many revealed
//! steps as the old one had, at most as many as it has.
//!
//! # Navigation and steps
//!
//! The page script (`presentation.js`) keeps a position: the slide index and,
//! on a slide whose classes include `steps`, how many of its steps are
//! revealed. Its steps are the section's top-level list items (`li` not
//! inside another `li`, so a nested list goes with its item); a `steps`
//! slide without a list is a plain slide. Each step item has the class
//! `step`; the revealed ones also `step-shown`, and exactly the most
//! recently revealed one `step-current`. Forward (→, ↓, Page Down, Space,
//! a click on the right half) reveals the next step, then moves to the next
//! slide with none revealed; back (←, ↑, Page Up, a click on the left half)
//! hides the last revealed step, then moves to the previous slide with all
//! of its steps revealed. Home is the first slide with none revealed, End
//! the last with all; a changed URL hash enters its slide like forward or
//! back. A reload starts the hash's slide with no step revealed. The base
//! stylesheet fades and raises a step in (`.step:not(.step-shown)` is
//! transparent, hidden and a little lower); a template overrides it.
//!
//! # Following the editor
//!
//! A `follow` server-sent event (data: a slide index) names the slide the
//! editor's caret is in. A page that follows goes there like any navigation
//! (with the entered slide's transition), all of its steps revealed. Each
//! browser tab follows on its own: it stops once the presenter navigates in
//! it by key or click (not by a URL hash change or fullscreen) and resumes
//! with `l`, which also goes to the slide last named; the choice is kept
//! in the tab's `sessionStorage`, so a reload keeps it. A `follow` that
//! arrives while a live update is fetched is applied after it, and a
//! following tab shows the followed slide complete again after every live
//! update, so a step typed on it appears.
//!
//! # Transitions
//!
//! When navigation changes the slide, the script reads the entered slide's
//! computed `--transition` (`none`, the default, `fade`, `slide` or `zoom`;
//! any other value is `none`) and `--transition-duration` (default 400 ms,
//! from the base stylesheet's `:root`). For any but `none`, where the
//! browser has `document.startViewTransition` and the reader does not
//! prefer reduced motion, it sets `data-transition="<name>"` and
//! `data-direction="forward|back"` on `<html>` and the duration as
//! `--granit-transition-duration` in `<html>`'s style, and switches the
//! slide inside a view transition; the base stylesheet animates
//! `::view-transition-old(root)` / `::view-transition-new(root)` by them
//! (`slide` and `zoom` direction-aware). The attributes are removed when
//! the transition finished. A change while one runs skips it
//! (`skipTransition`) and draws the newest position, so no key press is
//! lost; a step change or a live update runs no view transition. A
//! template's own `view-transition-name`s (a slide heading, say) morph
//! between slides; the script does nothing against them.

use granit_types::Frontmatter;
use pulldown_cmark::{html, CodeBlockKind, Event, HeadingLevel, LinkType, Parser, Tag, TagEnd};
use sha2::{Digest, Sha256};

use super::highlight;
use super::links::link_options;
use super::mermaid::render_slide_mermaid;
use super::render::{
    alert_open_html, disabled_checkbox_html, escape_html, info_language, rewrite_image_tag,
    sanitize_html_event_vec, ImageBase,
};
use super::Markdown;

/// Logical slide width in CSS pixels.
#[cfg(test)]
pub const SLIDE_WIDTH: u32 = 1280;
/// Logical slide height in CSS pixels.
#[cfg(test)]
pub const SLIDE_HEIGHT: u32 = 720;

/// Built-in mechanics stylesheet, placed before the template CSS.
const BASE_CSS: &str = include_str!("presentation.css");
/// Page script: canvas scaling, cursor hiding, navigation, fullscreen and
/// live updates.
const PAGE_SCRIPT: &str = include_str!("presentation.js");
/// The `id` of the live fragment's wrapper, which the page script looks for.
const FRAGMENT_ID: &str = "granit-deck";

/// One rendered slide plus the metadata exposed to templates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slide {
    /// Reader-compatible HTML of the slide's content.
    pub html: String,
    /// Plain text of the slide's first heading, if it has one.
    pub heading: Option<String>,
    /// Plain text of the latest level-1 heading up to and including this
    /// slide: the "chapter" a slide belongs to.
    pub chapter: Option<String>,
    /// Layout classes from the first heading's `{.class}` attributes.
    pub classes: Vec<String>,
    /// Byte offset in the body where the slide's source ends: just past the
    /// separator that closes it, or the body's end for the last slide. The
    /// slide holds the body bytes from the previous slide's `end` up to this
    /// one, dropped empty slides before it included (see
    /// [`Markdown::slide_at`]). Not part of [`Slide::hash`].
    pub end: usize,
}

impl Markdown<'_> {
    /// Split the body into slides and render each to HTML.
    ///
    /// Returns one entry per non-empty slide, in document order.
    pub fn render_slides(&self) -> Vec<Slide> {
        let image_base = self.image_base();
        let body = self.body();

        let mut slides = Vec::new();
        let mut chapter: Option<String> = None;
        let mut diagrams = DiagramIds::default();
        let mut current: Vec<Event> = Vec::new();
        for (event, range) in Parser::new_ext(body, link_options()).into_offset_iter() {
            if matches!(event, Event::Rule) {
                let events = std::mem::take(&mut current);
                let deck = Deck {
                    image_base,
                    chapter: &mut chapter,
                    diagrams: &mut diagrams,
                };
                push_slide(&mut slides, events, range.end, deck);
            } else {
                current.push(event);
            }
        }
        let deck = Deck {
            image_base,
            chapter: &mut chapter,
            diagrams: &mut diagrams,
        };
        push_slide(&mut slides, current, body.len(), deck);
        // Empty slides after the last kept one belong to it.
        if let Some(last) = slides.last_mut() {
            last.end = body.len();
        }
        slides
    }

    /// The index of the slide holding the body byte `offset` (an editor
    /// caret), from the same split as [`Self::render_slides`]: an offset in
    /// a dropped empty slide belongs to the next kept one, an offset on a
    /// separator to the slide it closes. `None` for a body without slides.
    pub fn slide_at(&self, offset: usize) -> Option<usize> {
        slide_index(&self.render_slides(), offset)
    }

    /// Assemble the standalone presentation page.
    ///
    /// `title` becomes the document title and `template_css_href` the URL of
    /// the template stylesheet linked after the base stylesheet. The deck's
    /// dates come from this document's own frontmatter.
    pub fn render_presentation(&self, title: &str, template_css_href: &str) -> String {
        self.render_deck(title, self.frontmatter())
            .page(template_css_href)
    }

    /// Render the deck the page's `<body>` holds: the slides of this
    /// document's body, titled `title`, with the dates of `frontmatter` (the
    /// note's on disk, when the body is the editor's).
    pub fn render_deck(&self, title: &str, frontmatter: Option<&Frontmatter>) -> DeckBody {
        let date = |d: Option<chrono::DateTime<chrono::Utc>>| {
            d.map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .unwrap_or_default()
        };
        let slides = self.render_slides();
        let style = format!(
            "--slide-count: {}; --deck-title: {}; --deck-created: {}; --deck-modified: {}",
            slides.len(),
            css_string(title),
            css_string(&date(frontmatter.and_then(|f| f.created_at))),
            css_string(&date(frontmatter.and_then(|f| f.modified_at))),
        );
        DeckBody {
            title: title.to_string(),
            style,
            slides,
        }
    }
}

/// A rendered deck: what the page's `<body>` holds, and what the live
/// fragment ([`DeckBody::fragment`]) carries to an open page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckBody {
    /// The deck's title (the note's slug).
    pub title: String,
    /// The `<body>`'s custom properties (`--slide-count`, `--deck-title`,
    /// `--deck-created`, `--deck-modified`), not yet HTML-escaped.
    pub style: String,
    /// The slides, in order.
    pub slides: Vec<Slide>,
}

/// The index among `slides` (as [`Markdown::render_slides`] returns them)
/// of the slide holding the body byte `offset`: the first whose
/// [`Slide::end`] lies past it, else the last. `None` without slides.
fn slide_index(slides: &[Slide], offset: usize) -> Option<usize> {
    if slides.is_empty() {
        return None;
    }
    Some(
        slides
            .iter()
            .position(|slide| offset < slide.end)
            .unwrap_or(slides.len() - 1),
    )
}

impl DeckBody {
    /// The index of the slide holding the body byte `offset` (see
    /// [`Markdown::slide_at`]), `None` for a deck without slides.
    pub fn slide_at(&self, offset: usize) -> Option<usize> {
        slide_index(&self.slides, offset)
    }

    /// The `<section>`s of the slides, the one at `active` with the
    /// `active` class.
    fn sections(&self, active: Option<usize>) -> String {
        let mut out = String::new();
        for (index, slide) in self.slides.iter().enumerate() {
            let active = if Some(index) == active { " active" } else { "" };
            let extra = slide
                .classes
                .iter()
                .map(|c| format!(" {c}"))
                .collect::<String>();
            let style = format!(
                "--slide-index: {index}; --slide-number: {}; --slide-heading: {}; --slide-chapter: {}",
                index + 1,
                css_string(slide.heading.as_deref().unwrap_or_default()),
                css_string(slide.chapter.as_deref().unwrap_or_default()),
            );
            out.push_str(&format!(
                "<section class=\"slide{active}{extra}\" data-index=\"{index}\" data-number=\"{}\" data-hash=\"{}\" style=\"{}\">\n{}</section>\n",
                index + 1,
                slide.hash(),
                escape_html(&style),
                slide.html
            ));
        }
        out
    }

    /// The standalone page, linking `template_css_href` after the base
    /// stylesheet; the first slide is active.
    pub fn page(&self, template_css_href: &str) -> String {
        let mut page = String::new();
        page.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
        page.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        page.push_str(&format!("<title>{}</title>\n", escape_html(&self.title)));
        page.push_str(&format!("<style id=\"granit-base\">\n{BASE_CSS}</style>\n"));
        page.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"{}\">\n",
            escape_html(template_css_href)
        ));
        page.push_str(&format!(
            "</head>\n<body style=\"{}\">\n",
            escape_html(&self.style)
        ));
        page.push_str(&self.sections(Some(0)));
        page.push_str(&format!(
            "<script>\n{PAGE_SCRIPT}</script>\n</body>\n</html>\n"
        ));
        page
    }

    /// The live fragment: the slides' `<section>`s (none active) inside a
    /// `<div id="granit-deck">` whose `style` is the `<body>`'s custom
    /// properties and whose `data-template` is `template_css_href`. The page
    /// script fetches it on a change and applies it.
    pub fn fragment(&self, template_css_href: &str) -> String {
        format!(
            "<div id=\"{FRAGMENT_ID}\" style=\"{}\" data-template=\"{}\">\n{}</div>\n",
            escape_html(&self.style),
            escape_html(template_css_href),
            self.sections(None)
        )
    }
}

impl Slide {
    /// A short hash of the slide's rendered content and layout classes, the
    /// `data-hash` of its section: equal for an unchanged slide wherever it
    /// moved, so the page script keeps its element. Its index, heading and
    /// chapter are not part of it (the script copies those attributes over).
    pub fn hash(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.classes.join(" ").as_bytes());
        hasher.update([0]);
        hasher.update(self.html.as_bytes());
        hex::encode(&hasher.finalize()[..8])
    }
}

/// What rendering a slide needs from the deck around it.
struct Deck<'a> {
    image_base: Option<ImageBase<'a>>,
    /// The running chapter (latest level-1 heading) across slides.
    chapter: &'a mut Option<String>,
    diagrams: &'a mut DiagramIds,
}

/// The ids of the deck's diagrams so far. A diagram's id is
/// `mermaid-<hash of its source>`, `-2`, `-3` … for a repeat of the same
/// source: unique on the page, since each diagram's `<style>` block and
/// marker ids are scoped by it, and unchanged when other slides change, so
/// an unchanged slide keeps its hash.
#[derive(Default)]
struct DiagramIds {
    seen: std::collections::HashMap<String, usize>,
}

impl DiagramIds {
    fn id_for(&mut self, source: &str) -> String {
        let id = format!("mermaid-{}", hex::encode(&Sha256::digest(source)[..6]));
        let count = self.seen.entry(id.clone()).or_default();
        *count += 1;
        match *count {
            1 => id,
            n => format!("{id}-{n}"),
        }
    }
}

/// Render one slide's events and append it unless it is empty, tracking the
/// running chapter (latest level-1 heading) across slides.
fn push_slide(slides: &mut Vec<Slide>, events: Vec<Event>, end: usize, deck: Deck) {
    let headings = heading_texts(&events);
    let classes = slide_classes(&events);
    let html = render_slide(events, deck.image_base, deck.diagrams);
    if html.trim().is_empty() {
        return;
    }
    if let Some((_, text)) = headings
        .iter()
        .rev()
        .find(|(level, _)| *level == HeadingLevel::H1)
    {
        *deck.chapter = Some(text.clone());
    }
    slides.push(Slide {
        html,
        heading: headings.into_iter().next().map(|(_, text)| text),
        chapter: deck.chapter.clone(),
        classes,
        end,
    });
}

/// Class names reserved by the base stylesheet and the page script.
const RESERVED_CLASSES: [&str; 3] = ["slide", "active", "entered"];

/// Layout classes for a slide: the `{.class}` attributes of its first
/// heading, keeping only well-formed CSS identifiers that are not reserved.
fn slide_classes(events: &[Event]) -> Vec<String> {
    let first_heading = events.iter().find_map(|event| match event {
        Event::Start(Tag::Heading { classes, .. }) => Some(classes),
        _ => None,
    });
    let mut out: Vec<String> = Vec::new();
    for class in first_heading.into_iter().flatten() {
        let class = class.trim();
        let valid = class
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '-')
            && class
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if valid && !RESERVED_CLASSES.contains(&class) && !out.iter().any(|c| c == class) {
            out.push(class.to_string());
        }
    }
    out
}

/// The plain text of every heading in a slide, in document order.
fn heading_texts(events: &[Event]) -> Vec<(HeadingLevel, String)> {
    let mut headings = Vec::new();
    let mut open: Option<(HeadingLevel, String)> = None;
    for event in events {
        match event {
            Event::Start(Tag::Heading { level, .. }) => open = Some((*level, String::new())),
            Event::End(TagEnd::Heading(_)) => headings.extend(open.take()),
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, buf)) = open.as_mut() {
                    buf.push_str(text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, buf)) = open.as_mut() {
                    buf.push(' ');
                }
            }
            _ => {}
        }
    }
    headings
        .into_iter()
        .map(|(level, text)| (level, text.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect()
}

/// Quote `text` as a single-quoted CSS string, escaping backslashes, quotes
/// and line breaks, so it is safe inside a `style` attribute value.
fn css_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' | '\r' => out.push(' '),
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Render one slide's event stream, applying the presentation content rules.
fn render_slide(
    events: Vec<Event>,
    image_base: Option<ImageBase>,
    diagrams: &mut DiagramIds,
) -> String {
    let mut in_wiki_link = false;
    // One entry per open blockquote: whether it is an alert, so a plain
    // quote nested in an alert (or the reverse) closes with its own tag.
    let mut quotes: Vec<bool> = Vec::new();
    // The language and text of a fenced block being highlighted.
    let mut code: Option<(String, String)> = None;
    // The source of a fenced `mermaid` block.
    let mut diagram: Option<String> = None;
    let events = events.into_iter().flat_map(|event| match event {
        // A fenced `mermaid` block is collected and drawn as an inline SVG
        // at its end; one that does not render stays the code block.
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(ref info)))
            if info_language(info) == "mermaid" =>
        {
            diagram = Some(String::new());
            vec![]
        }
        Event::Text(text) if diagram.is_some() => {
            if let Some(source) = diagram.as_mut() {
                source.push_str(&text);
            }
            vec![]
        }
        Event::End(TagEnd::CodeBlock) if diagram.is_some() => {
            let source = diagram.take().unwrap_or_default();
            match render_slide_mermaid(&source, &diagrams.id_for(&source)) {
                Ok(svg) => vec![Event::Html(
                    format!("<div class=\"mermaid\">{}</div>\n", svg.trim()).into(),
                )],
                Err(_) => vec![
                    Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced("mermaid".into()))),
                    Event::Text(source.into()),
                    Event::End(TagEnd::CodeBlock),
                ],
            }
        }
        // A fenced block in a known language is collected and written as
        // highlighted HTML at its end; any other code block renders as is.
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(ref info)))
            if highlight::knows(info_language(info)) =>
        {
            code = Some((info_language(info).to_string(), String::new()));
            vec![]
        }
        Event::Text(text) if code.is_some() => {
            if let Some((_, buf)) = code.as_mut() {
                buf.push_str(&text);
            }
            vec![]
        }
        Event::End(TagEnd::CodeBlock) if code.is_some() => {
            let (lang, text) = code.take().unwrap_or_default();
            vec![Event::Html(
                format!(
                    "<pre data-lang=\"{name}\"><code class=\"language-{name}\">{}</code></pre>\n",
                    highlight::highlight(&lang, &text),
                    name = escape_html(&lang),
                )
                .into(),
            )]
        }
        // Any other fenced block renders as is, its class naming the
        // language as `info_language` reads it rather than up to the first
        // space, as pulldown-cmark's writer would.
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
            let lang = info_language(&info).to_string();
            vec![Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(
                lang.into(),
            )))]
        }
        // GitHub alerts render as the note reader's boxes.
        Event::Start(Tag::BlockQuote(kind)) => {
            quotes.push(kind.is_some());
            match kind {
                Some(kind) => vec![Event::InlineHtml(alert_open_html(kind).into())],
                None => vec![Event::Start(Tag::BlockQuote(None))],
            }
        }
        Event::End(TagEnd::BlockQuote(kind)) => {
            if quotes.pop().unwrap_or(false) {
                vec![Event::InlineHtml("</div>".into())]
            } else {
                vec![Event::End(TagEnd::BlockQuote(kind))]
            }
        }
        // Wiki-links flatten to their label: drop the link tags, keep the text.
        Event::Start(Tag::Link {
            link_type: LinkType::WikiLink { .. },
            ..
        }) => {
            in_wiki_link = true;
            vec![]
        }
        Event::End(TagEnd::Link) if in_wiki_link => {
            in_wiki_link = false;
            vec![]
        }
        // Headings render plain: the anchor id is a note-level concern and
        // the classes have moved onto the section (see `slide_classes`).
        Event::Start(Tag::Heading { level, .. }) => vec![Event::Start(Tag::Heading {
            level,
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
        })],
        // Checkboxes are never interactive on a slide.
        Event::TaskListMarker(checked) => {
            vec![Event::InlineHtml(disabled_checkbox_html(checked).into())]
        }
        // Point relative image sources at the cave file route.
        Event::Start(image @ Tag::Image { .. }) => {
            vec![Event::Start(rewrite_image_tag(image, image_base))]
        }
        // HTML comments are speaker notes: dropped. Other raw HTML is escaped.
        Event::Html(raw) | Event::InlineHtml(raw) => {
            if is_html_comment(&raw) {
                vec![]
            } else {
                sanitize_html_event_vec(raw)
            }
        }
        other => vec![other],
    });

    let mut html = String::new();
    html::push_html(&mut html, events);
    html
}

/// Whether a raw HTML event consists only of comments (and whitespace).
fn is_html_comment(raw: &str) -> bool {
    let mut rest = raw.trim();
    if rest.is_empty() {
        return false;
    }
    while let Some(after_open) = rest.strip_prefix("<!--") {
        match after_open.find("-->") {
            Some(end) => rest = after_open[end + 3..].trim_start(),
            None => return false,
        }
    }
    rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulldown_cmark::BlockQuoteKind;

    // ── Splitting ─────────────────────────────────────────────────────

    #[test]
    fn test_all_thematic_break_variants_split() {
        let slides = Markdown::new("# One\n\n---\n\n# Two\n\n***\n\n# Three\n\n___\n\n# Four\n")
            .render_slides();
        assert_eq!(slides.len(), 4, "got: {slides:?}");
        assert!(slides[0].html.contains("<h1>One</h1>"));
        assert!(slides[3].html.contains("<h1>Four</h1>"));
    }

    #[test]
    fn test_separator_inside_code_block_does_not_split() {
        let md = "# One\n\n```\n---\n***\n```\n\n~~~\n___\n~~~\n";
        let slides = Markdown::new(md).render_slides();
        assert_eq!(slides.len(), 1, "got: {slides:?}");
        assert!(slides[0].html.contains("---"), "got: {}", slides[0].html);
    }

    #[test]
    fn test_table_separator_row_does_not_split() {
        let md = "| A | B |\n|---|---|\n| 1 | 2 |\n";
        let slides = Markdown::new(md).render_slides();
        assert_eq!(slides.len(), 1, "got: {slides:?}");
        assert!(slides[0].html.contains("<table>"));
    }

    #[test]
    fn test_empty_slides_are_dropped() {
        let md = "---\n\n# One\n\n---\n\n---\n\n# Two\n\n---\n";
        let slides = Markdown::new(md).render_slides();
        assert_eq!(slides.len(), 2, "got: {slides:?}");
        assert!(slides[0].html.contains("One"));
        assert!(slides[1].html.contains("Two"));
    }

    #[test]
    fn test_no_separator_is_one_slide_and_no_title_slide_is_added() {
        let slides = Markdown::new("Just a paragraph.").render_slides();
        assert_eq!(slides.len(), 1);
        assert!(slides[0].html.contains("<p>Just a paragraph.</p>"));
    }

    #[test]
    fn test_empty_body_has_no_slides() {
        assert!(Markdown::new("").render_slides().is_empty());
        assert!(Markdown::new("---\n\n---\n").render_slides().is_empty());
    }

    // ── Slide of an offset ────────────────────────────────────────────

    #[test]
    fn test_slide_at_maps_offsets_to_the_slide_holding_them() {
        let md = "# One\n\ntext\n\n---\n\n# Two\n\n---\n\n# Three\n";
        let doc = Markdown::new(md);
        let at = |needle: &str| md.find(needle).unwrap();
        assert_eq!(doc.slide_at(0), Some(0), "the body's start");
        assert_eq!(doc.slide_at(at("text")), Some(0));
        // On a separator: the slide it closes; right after it, the next.
        let first_rule = at("---");
        assert_eq!(doc.slide_at(first_rule), Some(0));
        assert_eq!(doc.slide_at(first_rule + 2), Some(0));
        assert_eq!(doc.slide_at(at("# Two")), Some(1));
        assert_eq!(doc.slide_at(at("# Three")), Some(2));
        assert_eq!(doc.slide_at(md.len()), Some(2), "the body's end");
        assert_eq!(doc.slide_at(md.len() + 10), Some(2), "past the end");
    }

    #[test]
    fn test_slide_at_ignores_separators_in_code_and_tables() {
        let md = "# One\n\n```\n---\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n---\n\n# Two\n";
        let doc = Markdown::new(md);
        assert_eq!(doc.slide_at(md.find("|---|").unwrap()), Some(0));
        assert_eq!(doc.slide_at(md.find("```\n---").unwrap() + 4), Some(0));
        assert_eq!(doc.slide_at(md.find("| 1 |").unwrap()), Some(0));
        assert_eq!(doc.slide_at(md.find("# Two").unwrap()), Some(1));
    }

    #[test]
    fn test_slide_at_maps_an_empty_slide_to_the_next_kept_one() {
        // Slides: (empty) | One | (comment only) | Two | (empty)
        let md = "\n\n---\n\n# One\n\n---\n\n<!-- notes -->\n\n---\n\n# Two\n\n---\n\n";
        let doc = Markdown::new(md);
        assert_eq!(doc.render_slides().len(), 2);
        assert_eq!(doc.slide_at(0), Some(0), "leading empty slide");
        assert_eq!(doc.slide_at(md.find("<!--").unwrap()), Some(1));
        assert_eq!(doc.slide_at(md.find("# Two").unwrap()), Some(1));
        assert_eq!(doc.slide_at(md.len() - 1), Some(1), "trailing empty slide");
        assert_eq!(Markdown::new("").slide_at(0), None);
        assert_eq!(Markdown::new("---\n\n---\n").slide_at(3), None);
    }

    #[test]
    fn test_slide_at_counts_from_the_body_after_frontmatter() {
        let md = "---\npresentation: x\n---\n# One\n\n---\n\n# Two\n";
        let doc = Markdown::new(md);
        let body = doc.body();
        assert!(body.starts_with("# One"), "{body}");
        assert_eq!(doc.slide_at(0), Some(0));
        assert_eq!(doc.slide_at(body.find("# Two").unwrap()), Some(1));
        // The deck the server keeps maps the same way.
        let deck = Markdown::body_only(body).render_deck("t", None);
        assert_eq!(deck.slide_at(body.find("# Two").unwrap()), Some(1));
        // The end is no part of the hash: a slide that moved keeps it.
        let moved =
            Markdown::body_only("intro\n\n---\n\n# One\n\n---\n\n# Two\n").render_deck("t", None);
        assert_eq!(moved.slides[1].hash(), deck.slides[0].hash());
        assert_ne!(moved.slides[1].end, deck.slides[0].end);
    }

    #[test]
    fn test_frontmatter_is_stripped() {
        let md = "---\ntags: [x]\npresentation: dark\n---\n# Title\n\n---\n\nBody\n";
        let slides = Markdown::new(md).render_slides();
        assert_eq!(slides.len(), 2, "got: {slides:?}");
        assert!(
            !slides[0].html.contains("presentation:"),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_separator_directly_under_text_is_a_setext_heading() {
        // CommonMark: `---` right under a paragraph underlines it as an h2,
        // so it does not split. Documented behaviour, not a bug.
        let slides = Markdown::new("Text\n---\nMore\n").render_slides();
        assert_eq!(slides.len(), 1);
        assert!(
            slides[0].html.contains("<h2>Text</h2>"),
            "got: {}",
            slides[0].html
        );
    }

    // ── Content rules ─────────────────────────────────────────────────

    #[test]
    fn test_wiki_links_flatten_to_label_text() {
        let slides = Markdown::new("See [[Other Note]] and [[note|the label]].").render_slides();
        assert!(
            slides[0].html.contains("See Other Note and the label."),
            "got: {}",
            slides[0].html
        );
        assert!(!slides[0].html.contains("<a "), "got: {}", slides[0].html);
    }

    #[test]
    fn test_regular_links_are_kept() {
        let slides = Markdown::new("[ext](https://example.com)").render_slides();
        assert!(
            slides[0]
                .html
                .contains(r#"<a href="https://example.com">ext</a>"#),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_checkboxes_render_disabled() {
        let slides = Markdown::new("- [ ] open\n- [x] done\n").render_slides();
        assert_eq!(
            slides[0].html.matches("disabled").count(),
            2,
            "got: {}",
            slides[0].html
        );
        assert!(
            slides[0].html.contains("checked disabled"),
            "got: {}",
            slides[0].html
        );
        assert!(
            !slides[0].html.contains("data-index"),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_heading_anchor_attributes_are_stripped() {
        let slides = Markdown::new("# Volvo {#volvo .title key=val}").render_slides();
        assert!(
            slides[0].html.contains("<h1>Volvo</h1>"),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_first_heading_classes_become_slide_classes() {
        let md = "# Intro {.section .dark}\n\n---\n\ntext\n\n## Later {.first}\n\n### Sub {.ignored}\n\n---\n\n## Two {.two-column .slide .active .1bad .ok_1 .two-column}\n";
        let slides = Markdown::new(md).render_slides();
        assert_eq!(slides[0].classes, vec!["section", "dark"]);
        // Only the first heading of a slide describes the slide.
        assert_eq!(slides[1].classes, vec!["first"]);
        // Reserved and malformed names are dropped; duplicates collapse.
        assert_eq!(slides[2].classes, vec!["two-column", "ok_1"]);

        let page = Markdown::new(md).render_presentation("t", "t.css");
        assert!(
            page.contains(r#"<section class="slide active section dark" data-index="0""#),
            "got: {page}"
        );
        assert!(
            page.contains(r#"<section class="slide two-column ok_1" data-index="2""#),
            "got: {page}"
        );
        // The heading itself stays plain.
        assert!(page.contains("<h1>Intro</h1>"), "got: {page}");
    }

    #[test]
    fn test_steps_class_marks_the_section_and_leaves_the_list_plain() {
        let md = "## Plan {.steps}\n\n- One\n  - nested\n- Two\n\n---\n\n## No list {.steps .dark}\n\ntext\n";
        let deck = Markdown::new(md).render_deck("t", None);
        assert_eq!(deck.slides[0].classes, vec!["steps"]);
        assert_eq!(deck.slides[1].classes, vec!["steps", "dark"]);
        let page = deck.page("t.css");
        assert!(
            page.contains(r#"<section class="slide active steps" data-index="0""#),
            "got: {page}"
        );
        assert!(
            page.contains(r#"<section class="slide steps dark" data-index="1""#),
            "got: {page}"
        );
        // The page script marks the steps; the server renders plain items.
        assert!(deck.slides[0].html.contains("<li>One"), "got: {page}");
        assert!(!deck.slides[0].html.contains("step"), "got: {page}");
        // The fragment carries the class too, so a live update keeps it.
        assert!(
            deck.fragment("t.css")
                .contains(r#"<section class="slide steps" data-index="0""#),
            "got: {page}"
        );
        // Turning steps on changes the slide's hash, so its section is
        // replaced on a live update.
        let plain = Markdown::new("## Plan\n\n- One\n  - nested\n- Two\n").render_deck("t", None);
        assert_ne!(plain.slides[0].hash(), deck.slides[0].hash());
    }

    #[test]
    fn test_base_css_layers_and_transition_defaults() {
        // The layer order is declared before any rule, so a later layer
        // (components) slots in after the base and templates stay unlayered.
        let first_rule = BASE_CSS.find('{').unwrap();
        let layers = BASE_CSS
            .find("@layer granit-base, granit-components;")
            .expect("layer order");
        assert!(layers < first_rule);
        assert!(BASE_CSS.contains("--transition: none;"));
        assert!(BASE_CSS.contains("--transition-duration: 400ms;"));
        for name in ["fade", "slide", "zoom"] {
            assert!(
                BASE_CSS.contains(&format!("html[data-transition=\"{name}\"]")),
                "{name}"
            );
        }
        assert!(BASE_CSS.contains(".step:not(.step-shown)"));
        // The script sets what the stylesheet selects on.
        for needle in [
            "\"data-transition\"",
            "\"data-direction\"",
            "--granit-transition-duration",
            "\"step-shown\"",
            "\"step-current\"",
            "startViewTransition",
            "skipTransition",
            "prefers-reduced-motion",
            // Following the editor (see the module docs).
            "addEventListener(\"follow\"",
            "case \"l\":",
            "sessionStorage",
        ] {
            assert!(PAGE_SCRIPT.contains(needle), "{needle}");
        }
    }

    // ── Components: boxes and layouts ─────────────────────────────────

    #[test]
    fn test_alerts_render_with_the_note_readers_markup() {
        let types = [
            ("NOTE", BlockQuoteKind::Note, "note"),
            ("TIP", BlockQuoteKind::Tip, "tip"),
            ("IMPORTANT", BlockQuoteKind::Important, "important"),
            ("WARNING", BlockQuoteKind::Warning, "warning"),
            ("CAUTION", BlockQuoteKind::Caution, "caution"),
        ];
        for (tag, kind, class) in types {
            let md = format!("> [!{tag}]\n> Mind **this**.\n");
            let html = &Markdown::new(&md).render_slides()[0].html;
            let open = alert_open_html(kind);
            assert!(
                open.starts_with(&format!(
                    r#"<div class="markdown-alert markdown-alert-{class}"><p class="markdown-alert-title">"#
                )),
                "{open}"
            );
            assert!(
                html.starts_with(&open),
                "{tag}: the reader's opening markup, got: {html}"
            );
            assert!(
                html.contains("<p>Mind <strong>this</strong>.</p>\n</div>"),
                "got: {html}"
            );
            assert!(!html.contains("blockquote"), "got: {html}");
            // The same markup as the note reader.
            assert!(Markdown::new(&md).render_html().contains(&open));
        }
    }

    #[test]
    fn test_plain_and_nested_blockquotes_close_with_their_own_tags() {
        let html = &Markdown::new("> plain\n").render_slides()[0].html;
        assert_eq!(html, "<blockquote>\n<p>plain</p>\n</blockquote>\n");

        let md = "> [!TIP]\n> outer\n>\n> > inner quote\n>\n> after\n";
        let html = &Markdown::new(md).render_slides()[0].html;
        let inner_end = html.find("</blockquote>").expect("inner quote closed");
        let after = html.find("<p>after</p>").expect("after");
        assert!(inner_end < after, "got: {html}");
        assert!(html.trim_end().ends_with("</div>"), "got: {html}");
        assert_eq!(html.matches("<div").count(), 1, "got: {html}");
        assert_eq!(html.matches("</div>").count(), 1, "got: {html}");

        let md = "> quoted\n>\n> > [!NOTE]\n> > boxed\n";
        let html = &Markdown::new(md).render_slides()[0].html;
        let box_end = html.find("</div>").expect("box closed");
        let quote_end = html.find("</blockquote>").expect("quote closed");
        assert!(box_end < quote_end, "got: {html}");
    }

    #[test]
    fn test_alert_in_a_steps_list_item_stays_inside_the_item() {
        let md = "## Plan {.split .steps}\n\n- One\n\n  > [!WARNING]\n  > Careful\n\n- Two\n";
        let deck = Markdown::new(md).render_deck("t", None);
        assert_eq!(deck.slides[0].classes, vec!["split", "steps"]);
        let html = &deck.slides[0].html;
        let box_at = html.find("markdown-alert-warning").expect("box");
        let first_item_end = html.find("</li>").expect("item");
        assert!(box_at < first_item_end, "got: {html}");
        assert!(deck
            .page("t.css")
            .contains(r#"<section class="slide active split steps""#));
    }

    #[test]
    fn test_layout_classes_reach_the_section() {
        for class in ["title", "section", "center", "split", "quote", "image"] {
            let md = format!("# Heading {{.{class}}}\n\ntext\n");
            let deck = Markdown::new(&md).render_deck("t", None);
            assert_eq!(deck.slides[0].classes, vec![class]);
            assert!(
                deck.page("t.css")
                    .contains(&format!(r#"<section class="slide active {class}""#)),
                "{class}"
            );
        }
    }

    /// The `granit-components` block of the base stylesheet.
    fn components_layer() -> &'static str {
        let start = BASE_CSS
            .find("@layer granit-components {")
            .expect("components layer");
        let rest = &BASE_CSS[start..];
        // The layer ends at the first unindented closing brace.
        let end = rest.find("\n}\n").expect("layer end");
        &rest[..end]
    }

    #[test]
    fn test_components_layer_is_declared_after_base_and_holds_the_components() {
        let order = BASE_CSS
            .find("@layer granit-base, granit-components;")
            .unwrap();
        let base = BASE_CSS.find("@layer granit-base {").unwrap();
        let components = BASE_CSS.find("@layer granit-components {").unwrap();
        assert!(order < base && base < components);

        let layer = components_layer();
        for (property, default) in [
            ("--slide-bg", "#15171c"),
            ("--slide-fg", "#e8e6e1"),
            ("--accent", "#f2a65a"),
            ("--muted", "#9a9ca3"),
            ("--surface", "#1e2128"),
            ("--line", "#2c3038"),
            (
                "--font-body",
                "system-ui, -apple-system, \"Segoe UI\", sans-serif",
            ),
            ("--font-heading", "var(--font-body)"),
            (
                "--font-code",
                "ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
            ),
            ("--slide-padding-x", "72px"),
            ("--slide-padding-y", "56px"),
            ("--slide-gap", "48px"),
            ("--box-radius", "14px"),
            ("--box-note", "#6ea8fe"),
            ("--box-tip", "#7ccf8a"),
            ("--box-important", "#b69cff"),
            ("--box-warning", "#f2c15a"),
            ("--box-caution", "#f27a6e"),
            ("--code-comment", "var(--muted)"),
            ("--code-keyword", "var(--box-important)"),
            ("--code-string", "var(--box-warning)"),
            ("--code-number", "var(--box-caution)"),
            ("--code-function", "var(--box-tip)"),
            ("--code-type", "var(--box-note)"),
            ("--code-constant", "var(--box-caution)"),
            ("--code-punctuation", "var(--slide-fg)"),
        ] {
            assert!(
                layer.contains(&format!("{property}: {default};")),
                "{property}"
            );
            // Used by the layer, not only declared.
            assert!(layer.contains(&format!("var({property})")), "{property}");
        }
        // A note box takes the default colour; each other type its own.
        assert!(layer.contains(".slide .markdown-alert {\n    --granit-box: var(--box-note);"));
        for kind in ["tip", "important", "warning", "caution"] {
            assert!(
                layer.contains(&format!(
                    ".slide .markdown-alert-{kind} {{\n    --granit-box: var(--box-{kind});"
                )),
                "{kind}"
            );
        }
        assert!(layer.contains(".slide .markdown-alert-title {"));
        // Each token class is coloured by its property.
        for token in super::highlight::Token::ALL {
            let name = token.class().trim_start_matches("tok-");
            assert!(
                layer.contains(&format!(
                    ".slide .tok-{name} {{\n    color: var(--code-{name});"
                )),
                "{name}"
            );
        }
        for class in ["title", "section", "center", "split", "quote", "image"] {
            assert!(layer.contains(&format!(".slide.{class} {{")), "{class}");
        }
        // Nothing of the layer leaks out of it: the rest of the sheet holds
        // no component rule.
        let outside = BASE_CSS.replace(layer, "");
        assert!(!outside.contains("markdown-alert"));
        assert!(!outside.contains(".slide.split"));
        // `split` keeps its left blocks left by their own width: a padding
        // on the section would lose to a template's `.slide { padding }`.
        assert!(layer.contains("max-width: calc(50% - var(--slide-gap) / 2);"));
        assert!(!layer.contains("padding-right"));
    }

    #[test]
    fn test_code_block_keeps_reader_language_class() {
        let slides = Markdown::new("```rust\nfn main() {}\n```").render_slides();
        assert!(
            slides[0]
                .html
                .contains(r#"<pre data-lang="rust"><code class="language-rust">"#),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_known_language_is_highlighted_with_token_spans() {
        let md = "# Code\n\n```rust title=\"x\"\nfn main() {\n    let x = \"<b>&\"; // done\n}\n```\n\nafter\n";
        let html = &Markdown::new(md).render_slides()[0].html;
        let block = html
            .split_once("<pre data-lang=\"rust\"><code class=\"language-rust\">")
            .and_then(|(_, rest)| rest.split_once("</code></pre>\n"))
            .map(|(block, _)| block)
            .unwrap_or_else(|| panic!("got: {html}"));
        assert!(
            block.starts_with("<span class=\"tok-keyword\">fn</span>"),
            "got: {block}"
        );
        assert!(
            block.contains("<span class=\"tok-function\">main</span>"),
            "got: {block}"
        );
        // Text inside a token is escaped; nothing of the code is markup.
        assert!(
            block.contains("<span class=\"tok-string\">&quot;&lt;b&gt;&amp;&quot;</span>"),
            "got: {block}"
        );
        assert!(
            block.contains("<span class=\"tok-comment\">// done"),
            "got: {block}"
        );
        assert!(!block.contains("<b>"), "got: {block}");
        assert!(html.ends_with("<p>after</p>\n"), "got: {html}");
        // The rest of the slide renders as before.
        assert!(html.starts_with("<h1>Code</h1>\n"), "got: {html}");
    }

    #[test]
    fn test_unknown_or_missing_language_is_plain_escaped_code() {
        for (md, open) in [
            (
                "```nosuchlang\nlet a = \"<b>\";\n```\n",
                "<pre><code class=\"language-nosuchlang\">",
            ),
            ("```\nlet a = \"<b>\";\n```\n", "<pre><code>"),
            ("    let a = \"<b>\";\n", "<pre><code>"),
        ] {
            let html = &Markdown::new(md).render_slides()[0].html;
            assert_eq!(
                html,
                &format!("{open}let a = \"&lt;b&gt;\";\n</code></pre>\n"),
                "{md}"
            );
        }
    }

    #[test]
    fn test_highlighting_is_for_slides_only_and_in_the_hash() {
        let md = "```rust\nfn main() {}\n```\n";
        // The note reader and the clipboard export are unchanged.
        let doc = Markdown::new(md);
        assert!(!doc.render_html().contains("tok-"));
        assert!(!doc.render_for_export().contains("tok-"));
        // The hash covers the highlighted output: the same code in another
        // language highlights differently and hashes differently.
        let rust = Markdown::new(md).render_deck("t", None);
        let plain = Markdown::new("```nosuchlang\nfn main() {}\n```\n").render_deck("t", None);
        assert!(rust.slides[0].html.contains("tok-keyword"));
        assert_ne!(rust.slides[0].hash(), plain.slides[0].hash());
    }

    /// Times highlighting a 50-slide deck of code, as a live update renders
    /// it: `cargo test -p granit-core --release measure_slide_highlighting
    /// -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn measure_slide_highlighting() {
        let block = "```rust\nuse std::collections::HashMap;\n\n/// Count words.\nfn count(text: &str) -> HashMap<&str, usize> {\n    let mut counts = HashMap::new();\n    for word in text.split_whitespace() {\n        *counts.entry(word).or_insert(0) += 1; // tally\n    }\n    counts\n}\n```\n";
        let python = "```python\nimport sys\n\ndef main(args: list[str]) -> int:\n    \"\"\"Print the arguments.\"\"\"\n    for i, arg in enumerate(args):\n        print(f\"{i}: {arg}\")  # one per line\n    return 0\n```\n";
        let deck: String = (0..50)
            .map(|i| {
                let code = if i % 2 == 0 { block } else { python };
                format!("## Slide {i}\n\n{code}\n---\n\n")
            })
            .collect();
        let start = std::time::Instant::now();
        let first = Markdown::new(&deck).render_deck("t", None);
        let cold = start.elapsed();
        let start = std::time::Instant::now();
        let runs = 10;
        for _ in 0..runs {
            Markdown::new(&deck).render_deck("t", None);
        }
        let warm = start.elapsed() / runs;
        let plain_deck = deck.replace("```rust", "```x").replace("```python", "```x");
        let start = std::time::Instant::now();
        for _ in 0..runs {
            Markdown::new(&plain_deck).render_deck("t", None);
        }
        let plain = start.elapsed() / runs;
        assert_eq!(first.slides.len(), 50);
        println!("50 code slides: first render {cold:?} (loads the syntaxes), then {warm:?}; unhighlighted {plain:?}");
    }

    // ── Diagrams ──────────────────────────────────────────────────────

    #[test]
    fn test_mermaid_block_is_an_inline_svg_in_the_slides_colours() {
        let md = "# One\n\n```mermaid\nflowchart LR\n  A[Write] --> B{Review?}\n```\n\nafter\n";
        let doc = Markdown::new(md);
        let html = &doc.render_slides()[0].html;
        let (before, rest) = html
            .split_once("<div class=\"mermaid\"><svg ")
            .unwrap_or_else(|| panic!("got: {html}"));
        assert_eq!(before, "<h1>One</h1>\n");
        let (svg, after) = rest.split_once("</svg></div>\n").expect("closed");
        assert_eq!(after, "<p>after</p>\n");
        // Scoped by the diagram's own id, sized by its layout size.
        assert!(svg.starts_with("id=\"mermaid-"), "{svg}");
        assert!(
            svg.contains(" width=\"") && svg.contains(" height=\""),
            "{svg}"
        );
        assert!(!svg.contains("width=\"100%\""), "{svg}");
        assert!(svg.contains(">Write</tspan>"), "{svg}");
        // Coloured by the slide's custom properties, nothing of the marker
        // colours left.
        for property in [
            "--slide-fg",
            "--surface",
            "--accent",
            "--muted",
            "--slide-bg",
        ] {
            assert!(
                svg.contains(&format!("var({property})")),
                "{property}: {svg}"
            );
        }
        assert!(
            !svg.contains("#1d1d1e") && !svg.contains("#b4b4b5"),
            "{svg}"
        );
        // Nothing that runs or embeds HTML; the page loads no other script.
        assert!(
            !svg.contains("<script") && !svg.contains("foreignObject"),
            "{svg}"
        );
        let page = doc.render_presentation("talk", "t.css");
        assert_eq!(page.matches("<script").count(), 1, "the page's own");
        assert!(!page.contains("<script src="), "got: {page}");
        assert!(!page.contains("granit://"), "got: {page}");
        // The note reader and the clipboard export are unchanged.
        assert!(!doc.render_html().contains("<svg"));
        assert!(!doc.render_for_export().contains("<svg"));
    }

    #[test]
    fn test_a_language_followed_by_a_tab_or_words_is_still_found() {
        // The language is the first whitespace-separated word, as the
        // editor's `fenced_block_starts` reads it.
        for info in ["mermaid\ttitle", "mermaid title=\"x\" more"] {
            let md = format!("```{info}\nflowchart LR\n  A --> B\n```\n");
            let html = &Markdown::new(&md).render_slides()[0].html;
            assert!(
                html.starts_with("<div class=\"mermaid\"><svg "),
                "{info:?}: {html}"
            );
        }
        for info in ["rust\ttitle", "rust title more"] {
            let md = format!("```{info}\nfn main() {{}}\n```\n");
            let html = &Markdown::new(&md).render_slides()[0].html;
            assert!(
                html.starts_with("<pre data-lang=\"rust\"><code class=\"language-rust\">"),
                "{info:?}: {html}"
            );
        }
        // A block that is neither drawn nor highlighted gets the same
        // language as its class.
        for (md, open) in [
            (
                "```mermaid\ttitle\nnot a <diagram>\n```\n",
                "<pre><code class=\"language-mermaid\">",
            ),
            (
                "```nosuchlang\ttitle\nx\n```\n",
                "<pre><code class=\"language-nosuchlang\">",
            ),
        ] {
            let html = &Markdown::new(md).render_slides()[0].html;
            assert!(html.starts_with(open), "{md:?}: {html}");
        }
    }

    #[test]
    fn test_an_invalid_diagram_stays_the_code_block() {
        for (md, block) in [
            (
                "```mermaid\nflowchart TD\n  A[unclosed --> B\n```\n",
                "<pre><code class=\"language-mermaid\">flowchart TD\n  A[unclosed --&gt; B\n</code></pre>\n",
            ),
            (
                "```mermaid title=\"x\"\nnot a <diagram>\n```\n",
                "<pre><code class=\"language-mermaid\">not a &lt;diagram&gt;\n</code></pre>\n",
            ),
        ] {
            let html = &Markdown::new(md).render_slides()[0].html;
            assert_eq!(html, block, "{md}");
        }
    }

    #[test]
    fn test_a_diagram_label_is_escaped() {
        let md = "```mermaid\nflowchart TD\n  A[\"a < b & c\"] --> B[\"<script>alert(1)</script>\"]\n```\n";
        let html = &Markdown::new(md).render_slides()[0].html;
        assert!(
            html.starts_with("<div class=\"mermaid\"><svg"),
            "got: {html}"
        );
        assert!(html.contains("&lt;"), "got: {html}");
        assert!(html.contains("&amp;"), "got: {html}");
        assert!(!html.contains("a < b"), "got: {html}");
        assert!(!html.contains("<script"), "got: {html}");
    }

    #[test]
    fn test_diagram_ids_are_unique_and_the_hash_covers_the_svg() {
        let diagram = "```mermaid\nflowchart LR\n  A --> B\n```\n";
        let md = format!("# One\n\n{diagram}\n---\n\n# Two\n\n{diagram}");
        let deck = Markdown::new(&md).render_deck("t", None);
        let id = |html: &str| {
            let at = html.find("<svg id=\"").expect("an svg") + 9;
            html[at..at + html[at..].find('"').unwrap()].to_string()
        };
        let (first, second) = (id(&deck.slides[0].html), id(&deck.slides[1].html));
        assert_ne!(first, second);
        assert_eq!(second, format!("{first}-2"));
        // The same diagram gets the same id when another slide changes, so
        // its slide keeps its hash.
        let moved =
            Markdown::new(&format!("# Zero\n\n---\n\n# One\n\n{diagram}")).render_deck("t", None);
        assert_eq!(moved.slides[1].hash(), deck.slides[0].hash());
        // A changed diagram changes the slide's hash.
        let changed = Markdown::new("# One\n\n```mermaid\nflowchart LR\n  A --> C\n```\n")
            .render_deck("t", None);
        assert_ne!(changed.slides[0].hash(), deck.slides[0].hash());
    }

    #[test]
    fn test_diagrams_in_split_and_steps_slides() {
        let md = "## Flow {.split .steps}\n\n- One\n\n  ```mermaid\n  flowchart LR\n    A --> B\n  ```\n\n- Two\n\n---\n\n## Right {.split}\n\ntext\n\n```mermaid\nflowchart LR\n  A --> B\n```\n";
        let deck = Markdown::new(md).render_deck("t", None);
        let html = &deck.slides[0].html;
        // In the first item, which the page script reveals as a step.
        let svg_at = html.find("<div class=\"mermaid\">").expect("a diagram");
        assert!(svg_at < html.find("</li>").unwrap(), "got: {html}");
        // The last block of a split slide, which goes to the right half.
        assert!(deck.slides[1].html.ends_with("</svg></div>\n"));
    }

    #[test]
    fn test_components_layer_sizes_diagrams() {
        let layer = components_layer();
        assert!(layer.contains(".slide:has(> .mermaid) {"));
        assert!(layer.contains(".slide .mermaid > svg {"));
        assert!(layer.contains("max-width: 100%;"));
        assert!(layer.contains("max-height: 100%;"));
    }

    /// Times rendering a deck with ten diagrams, as a live update renders
    /// it: `cargo test -p granit-core --release measure_slide_diagrams --
    /// --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn measure_slide_diagrams() {
        let diagrams = [
            "flowchart TD\n  A[Open a cave] --> B{Config?}\n  B -->|yes| C[Load it]\n  B -->|no| D[Write a default]\n  C --> E[(Index)]\n  D --> E\n",
            "sequenceDiagram\n  User->>Editor: types\n  Editor->>Server: update\n  Server-->>Browser: change\n  Browser->>Server: GET /slides\n",
            "classDiagram\n  class Cave {\n    +read_note(slug) Document\n  }\n  Cave --> Note\n  Note <|-- Template\n",
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Busy : go\n  Busy --> Idle : done\n  Busy --> [*]\n",
            "erDiagram\n  CAVE ||--o{ NOTE : holds\n  NOTE }o--o{ TAG : carries\n",
            "gantt\n  dateFormat YYYY-MM-DD\n  section Images\n  Folder :a1, 2026-12-01, 2d\n  Paste :after a1, 3d\n",
            "pie title Notes\n  \"Daily\" : 412\n  \"Projects\" : 97\n  \"Brain\" : 53\n",
            "mindmap\n  root((Granit))\n    Notes\n      Live preview\n    Agent\n      Tools\n",
            "timeline\n  title Granit\n  2025 : Tauri\n  2026 : GPUI : Slides\n",
            "gitGraph\n  commit\n  branch feat\n  commit\n  checkout main\n  merge feat\n",
        ];
        let deck = |run: usize| -> String {
            diagrams
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    format!("## Slide {i}\n\n```mermaid\n{d}%% run {run}\n```\n\n---\n\n")
                })
                .collect()
        };
        let runs = 10;
        let start = std::time::Instant::now();
        for run in 0..runs {
            // A new comment per run: every diagram misses the cache.
            Markdown::new(&deck(run)).render_deck("t", None);
        }
        let uncached = start.elapsed() / runs as u32;
        let cached_deck = deck(0);
        let start = std::time::Instant::now();
        for _ in 0..runs {
            Markdown::new(&cached_deck).render_deck("t", None);
        }
        let cached = start.elapsed() / runs as u32;
        let plain = cached_deck.replace("```mermaid", "```x");
        let start = std::time::Instant::now();
        for _ in 0..runs {
            Markdown::new(&plain).render_deck("t", None);
        }
        let without = start.elapsed() / runs as u32;
        let rendered = Markdown::new(&cached_deck).render_deck("t", None);
        assert!(rendered.slides.iter().all(|s| s.html.contains("<svg")));
        println!("10 diagram slides: {uncached:?} rendering every diagram, {cached:?} from the cache; as code blocks {without:?}");
    }

    #[test]
    fn test_relative_images_use_cave_route() {
        let slides = Markdown::new("![](img/a.png)")
            .with_image_base("talks")
            .render_slides();
        let expected = crate::urls::cave_file_url("talks/img/a.png");
        assert!(
            slides[0].html.contains(&expected),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_relative_images_use_the_given_url_prefix() {
        let slides = Markdown::new("![](<img/a b.png>) ![](https://x.org/y.png)")
            .with_image_base("my talks")
            .with_image_url_prefix("/tok/cave/")
            .render_slides();
        assert!(
            slides[0]
                .html
                .contains(r#"src="/tok/cave/my%20talks/img/a%20b.png""#),
            "got: {}",
            slides[0].html
        );
        assert!(
            slides[0].html.contains(r#"src="https://x.org/y.png""#),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_body_only_reads_no_frontmatter() {
        let body = "---\ntitle: x\n---\n# One\n";
        let slides = Markdown::body_only(body).render_slides();
        assert!(slides[0].html.contains("title: x"), "got: {slides:?}");
        assert!(Markdown::body_only(body).frontmatter().is_none());
        let slides = Markdown::new(body).render_slides();
        assert!(!slides[0].html.contains("title: x"), "got: {slides:?}");
    }

    // ── Live fragment ─────────────────────────────────────────────────

    #[test]
    fn test_fragment_hashes_are_stable_for_unchanged_slides() {
        let before = Markdown::new("# One\n\n---\n\n# Two\n\n---\n\n# Three {.dark}\n")
            .render_deck("t", None);
        let after = Markdown::new(
            "# Zero\n\n---\n\n# One\n\n---\n\n# Two changed\n\n---\n\n# Three {.dark}\n",
        )
        .render_deck("t", None);
        let hashes = |deck: &DeckBody| deck.slides.iter().map(Slide::hash).collect::<Vec<_>>();
        let (b, a) = (hashes(&before), hashes(&after));
        // A moved but unchanged slide keeps its hash.
        assert_eq!(b[0], a[1]);
        assert_eq!(b[2], a[3]);
        // A changed one does not; nor does a class change.
        assert_ne!(b[1], a[2]);
        let reclassed = Markdown::new("# Three {.light}\n").render_deck("t", None);
        assert_ne!(b[2], hashes(&reclassed)[0]);
        // Rendering again gives the same hashes.
        assert_eq!(
            b,
            hashes(
                &Markdown::new("# One\n\n---\n\n# Two\n\n---\n\n# Three {.dark}\n")
                    .render_deck("t", None)
            )
        );
    }

    #[test]
    fn test_fragment_carries_sections_and_body_style() {
        let deck = Markdown::new("# One\n\n---\n\n# Two\n").render_deck("Talk", None);
        let fragment = deck.fragment("/t/a&b.css");
        assert!(
            fragment.starts_with(
                r#"<div id="granit-deck" style="--slide-count: 2; --deck-title: 'Talk'; --deck-created: ''; --deck-modified: ''" data-template="/t/a&amp;b.css">"#
            ),
            "got: {fragment}"
        );
        assert_eq!(fragment.matches("<section class=\"slide\"").count(), 2);
        assert!(!fragment.contains("active"), "got: {fragment}");
        assert!(
            fragment.contains(&format!(
                r#"data-index="1" data-number="2" data-hash="{}""#,
                deck.slides[1].hash()
            )),
            "got: {fragment}"
        );
        assert!(fragment.ends_with("</div>\n"), "got: {fragment}");
    }

    #[test]
    fn test_render_deck_takes_dates_from_the_given_frontmatter() {
        let frontmatter = granit_types::Frontmatter {
            created_at: Some("2026-09-01T10:00:00Z".parse().unwrap()),
            ..Default::default()
        };
        let deck = Markdown::body_only("# One\n").render_deck("t", Some(&frontmatter));
        assert!(
            deck.style.contains("--deck-created: '2026-09-01'"),
            "got: {}",
            deck.style
        );
    }

    #[test]
    fn test_html_comments_are_dropped_and_other_html_escaped() {
        let md = "# Slide\n\n<!-- speaker notes: breathe -->\n\n<script>alert(1)</script>\n";
        let slides = Markdown::new(md).render_slides();
        assert_eq!(slides.len(), 1);
        assert!(
            !slides[0].html.contains("speaker notes"),
            "got: {}",
            slides[0].html
        );
        assert!(
            !slides[0].html.contains("<script>"),
            "got: {}",
            slides[0].html
        );
        assert!(
            slides[0].html.contains("&lt;script&gt;"),
            "got: {}",
            slides[0].html
        );
    }

    #[test]
    fn test_slide_with_only_a_comment_is_empty() {
        let slides =
            Markdown::new("# One\n\n---\n\n<!-- notes only -->\n\n---\n\n# Two\n").render_slides();
        assert_eq!(slides.len(), 2, "got: {slides:?}");
    }

    #[test]
    fn test_is_html_comment() {
        assert!(is_html_comment("<!-- a -->"));
        assert!(is_html_comment("<!-- a -->\n<!-- b -->\n"));
        assert!(!is_html_comment("<!-- a --><b>x</b>"));
        assert!(!is_html_comment("<!-- unterminated"));
        assert!(!is_html_comment("<div>"));
        assert!(!is_html_comment(""));
    }

    // ── Page assembly (DOM contract) ──────────────────────────────────

    #[test]
    fn test_page_dom_contract() {
        let page = Markdown::new("# One\n\n---\n\n# Two\n\n---\n\n# Three\n")
            .render_presentation("My <Talk>", "granit://localhost/presentation/dark.css");

        assert!(page.starts_with("<!DOCTYPE html>"), "got: {page}");
        assert!(
            page.contains("<title>My &lt;Talk&gt;</title>"),
            "got: {page}"
        );

        // Base stylesheet precedes the template link.
        let base_at = page.find("<style id=\"granit-base\">").expect("base css");
        let link_at = page
            .find(r#"<link rel="stylesheet" href="granit://localhost/presentation/dark.css">"#)
            .expect("template link");
        assert!(base_at < link_at);

        // Canvas custom properties are exposed by the base stylesheet.
        assert!(page.contains("--slide-width: 1280px"), "got: {page}");
        assert!(page.contains("--slide-height: 720px"), "got: {page}");
        assert!(page.contains("--slide-scale"), "got: {page}");
        assert!(page.contains("overflow: hidden"), "got: {page}");

        // One section per slide, first active, indexed.
        assert_eq!(page.matches("<section class=\"slide").count(), 3);
        assert_eq!(page.matches("class=\"slide active\"").count(), 1);
        let deck =
            Markdown::new("# One\n\n---\n\n# Two\n\n---\n\n# Three\n").render_deck("t", None);
        assert!(
            page.contains(&format!(
                r#"<section class="slide active" data-index="0" data-number="1" data-hash="{}" style="--slide-index: 0; --slide-number: 1; --slide-heading: 'One'; --slide-chapter: 'One'">"#,
                deck.slides[0].hash()
            )),
            "got: {page}"
        );
        assert!(
            page.contains(&format!(
                r#"<section class="slide" data-index="2" data-number="3" data-hash="{}" style="--slide-index: 2; --slide-number: 3; --slide-heading: 'Three'; --slide-chapter: 'Three'">"#,
                deck.slides[2].hash()
            )),
            "got: {page}"
        );
        assert!(
            page.contains(
                r#"<body style="--slide-count: 3; --deck-title: 'My &lt;Talk&gt;'; --deck-created: ''; --deck-modified: ''">"#
            ),
            "got: {page}"
        );
        // Hidden by an unconditional rule, so templates may set `display` on
        // `.slide` or a layout class without revealing inactive slides.
        assert!(
            page.contains(".slide:not(.active) {\n  display: none !important;"),
            "got: {page}"
        );

        // The script slot comes after the slides.
        let last_section = page.rfind("</section>").unwrap();
        let script_at = page.find("<script>").unwrap();
        assert!(script_at > last_section);
    }

    #[test]
    fn test_slide_heading_and_chapter_metadata() {
        let md = "# Intro\n\n---\n\n## Agenda\n\ntext\n\n---\n\nNo heading here\n\n---\n\n# Part `two`\n\n## Detail\n\n---\n\n## More *detail*\n";
        let slides = Markdown::new(md).render_slides();
        let meta: Vec<(Option<&str>, Option<&str>)> = slides
            .iter()
            .map(|s| (s.heading.as_deref(), s.chapter.as_deref()))
            .collect();
        assert_eq!(
            meta,
            vec![
                (Some("Intro"), Some("Intro")),
                (Some("Agenda"), Some("Intro")),
                (None, Some("Intro")),
                (Some("Part two"), Some("Part two")),
                (Some("More detail"), Some("Part two")),
            ]
        );

        // No headings at all: both stay empty.
        let slides = Markdown::new("just text").render_slides();
        assert_eq!(slides[0].heading, None);
        assert_eq!(slides[0].chapter, None);
    }

    #[test]
    fn test_page_exposes_dates_and_escapes_strings() {
        let md = "---\ncreated_at: \"2026-09-01T10:00:00Z\"\nmodified_at: \"2026-09-09T10:00:00Z\"\n---\n# It's \"quoted\" \\ back\n";
        let page = Markdown::new(md).render_presentation("Bob's talk", "t.css");
        assert!(
            page.contains(r#"--deck-title: 'Bob\'s talk'"#),
            "got: {page}"
        );
        assert!(page.contains("--deck-created: '2026-09-01'"), "got: {page}");
        assert!(
            page.contains("--deck-modified: '2026-09-09'"),
            "got: {page}"
        );
        assert!(
            page.contains(r#"--slide-heading: 'It\'s &quot;quoted&quot; \\ back'"#),
            "got: {page}"
        );
    }

    #[test]
    fn test_css_string() {
        assert_eq!(css_string(""), "''");
        assert_eq!(css_string("plain"), "'plain'");
        assert_eq!(css_string("a'b\\c\nd"), "'a\\'b\\\\c d'");
    }

    #[test]
    fn test_page_escapes_template_href() {
        let page = Markdown::new("x").render_presentation("t", "a\"b<c");
        assert!(page.contains(r#"href="a&quot;b&lt;c""#), "got: {page}");
    }

    #[test]
    fn test_canvas_constants_match_base_css() {
        assert!(BASE_CSS.contains(&format!("--slide-width: {SLIDE_WIDTH}px")));
        assert!(BASE_CSS.contains(&format!("--slide-height: {SLIDE_HEIGHT}px")));
    }
}
