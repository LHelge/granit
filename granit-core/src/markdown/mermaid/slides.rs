//! Mermaid diagrams on slides: [`render_slide_mermaid`], the slide variant
//! of [`super::MermaidTheme::render`], whose SVG is inlined in the
//! presentation page and coloured by the slide's CSS custom properties.
//!
//! Mermaid's `themeVariables` take only concrete colours (a `var(--…)` is
//! refused as an unsupported colour format), since Mermaid derives shades
//! from them. So a diagram is rendered with fixed **marker colours**, one
//! per role ([`COLOURS`]), and every marker in the SVG is then rewritten to
//! the CSS the role stands for, `var(--slide-fg)` and the like: in the
//! diagram's `<style>` block, in `style` attributes, and in the colour
//! attributes (`fill`, `stroke`, …), which are moved into the element's
//! `style` (a `var()` belongs in CSS, not in a presentation attribute). A
//! marker Mermaid wrote as `rgb()`, `rgba()` or `hsl()` is matched too; one
//! with an alpha below 1 becomes a `color-mix()` with `transparent`.
//!
//! The config renders in dark mode with dark markers for surfaces, so any
//! shade Mermaid derived from them would stay dark on a light slide: every
//! derived colour a compiled diagram type draws has its own variable here
//! (see [`slide_site_config`]; checked for all types in a browser in light
//! and dark mode). A white fill in a `<marker>` (hollow arrowheads, the ER
//! diagram's circles) becomes the background. What stays a fixed colour:
//! the user journey's faces and actor dots, colours written in the diagram
//! itself (`style`, `classDef`), Mermaid's black drop-shadow filters
//! (unused by the classic look), shades of classes the types compiled in
//! do not draw, and attribute colours Mermaid's own CSS overrides.
//!
//! Labels keep Mermaid's own font list: merman sizes each label's box from
//! its width tables for that font, so another font (the slide's
//! `--font-body`) could overflow the boxes.
//!
//! Each diagram on a page needs an id of its own (`diagram_id`), since its
//! `<style>` block applies to the whole page, scoped by that id, and its
//! markers are referenced by ids derived from it. The root `<svg>` gets the
//! diagram's layout size as `width` and `height` (Mermaid writes
//! `width="100%"` and a `max-width`), so the page's CSS can scale it down
//! to the slide.
//!
//! A slide diagram has [`SLIDE_DEADLINE`] (500 ms) to render, a note's
//! [`super::MERMAID_DEADLINE`] being 2 s. Rendered diagrams, and the errors
//! of those that did not render (a time-out too), are kept in a small cache
//! by id and source ([`CACHE_CAPACITY`]), since a presented deck is
//! rendered again on every live update; a new deck first drops the cached
//! time-outs ([`forget_slide_time_outs`]).
//!
//! The rewrite refuses an SVG it cannot read or that holds markup that
//! runs ([`SvgError`], joined into [`MermaidError::Svg`]); the slide then
//! shows the diagram's source.

use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use merman::svg::SvgRenderOptions;
use merman::{MermaidEngine, Renderer, SourcePresentationConfig, SvgRequest};
use serde_json::Value;

use super::{mermaid_svg_size, render_svg, site_config_with, MermaidError, Slot, MERMAID_FONT};

// Marker colours: near-greys no diagram is likely to use itself, dark ones
// for the background and surfaces and light ones for text, so that what
// Mermaid derives from them in dark mode stays a neutral shade.
const BACKGROUND: &str = "#131314";
const SURFACE: &str = "#1d1d1e";
const SURFACE_ALT: &str = "#19191b";
const LINE: &str = "#8a8a8b";
const RULE: &str = "#3a3a3b";
const TEXT: &str = "#dededf";
const ACCENT: &str = "#b4b4b5";
const NOTE: &str = "#a0a0a2";
const TIP: &str = "#a0a0a3";
const IMPORTANT: &str = "#a0a0a4";
const WARNING: &str = "#a0a0a5";
const CAUTION: &str = "#a0a0a6";
const SOFT_ACCENT: &str = "#a0a0a7";
const SOFT_NOTE: &str = "#a0a0a8";
const SOFT_TIP: &str = "#a0a0a9";
const SOFT_IMPORTANT: &str = "#a0a0aa";
const SOFT_WARNING: &str = "#a0a0ab";
const SOFT_CAUTION: &str = "#a0a0ac";
const TINT_ACCENT: &str = "#a0a0ad";
const TINT_NOTE: &str = "#a0a0ae";
const TINT_TIP: &str = "#a0a0af";
const TINT_IMPORTANT: &str = "#a0a0b0";
const TINT_WARNING: &str = "#a0a0b1";
const TINT_CAUTION: &str = "#a0a0b2";

/// Each marker colour and the CSS it becomes on a slide.
const COLOURS: &[(&str, &str)] = &[
    (BACKGROUND, "var(--slide-bg)"),
    (SURFACE, "var(--surface)"),
    (
        SURFACE_ALT,
        "color-mix(in srgb, var(--slide-fg) 6%, var(--slide-bg))",
    ),
    (LINE, "var(--muted)"),
    (RULE, "var(--line)"),
    (TEXT, "var(--slide-fg)"),
    (ACCENT, "var(--accent)"),
    (NOTE, "var(--box-note)"),
    (TIP, "var(--box-tip)"),
    (IMPORTANT, "var(--box-important)"),
    (WARNING, "var(--box-warning)"),
    (CAUTION, "var(--box-caution)"),
    (
        SOFT_ACCENT,
        "color-mix(in srgb, var(--accent) 60%, var(--slide-fg))",
    ),
    (
        SOFT_NOTE,
        "color-mix(in srgb, var(--box-note) 60%, var(--slide-fg))",
    ),
    (
        SOFT_TIP,
        "color-mix(in srgb, var(--box-tip) 60%, var(--slide-fg))",
    ),
    (
        SOFT_IMPORTANT,
        "color-mix(in srgb, var(--box-important) 60%, var(--slide-fg))",
    ),
    (
        SOFT_WARNING,
        "color-mix(in srgb, var(--box-warning) 60%, var(--slide-fg))",
    ),
    (
        SOFT_CAUTION,
        "color-mix(in srgb, var(--box-caution) 60%, var(--slide-fg))",
    ),
    (
        TINT_ACCENT,
        "color-mix(in srgb, var(--accent) 22%, var(--slide-bg))",
    ),
    (
        TINT_NOTE,
        "color-mix(in srgb, var(--box-note) 22%, var(--slide-bg))",
    ),
    (
        TINT_TIP,
        "color-mix(in srgb, var(--box-tip) 22%, var(--slide-bg))",
    ),
    (
        TINT_IMPORTANT,
        "color-mix(in srgb, var(--box-important) 22%, var(--slide-bg))",
    ),
    (
        TINT_WARNING,
        "color-mix(in srgb, var(--box-warning) 22%, var(--slide-bg))",
    ),
    (
        TINT_CAUTION,
        "color-mix(in srgb, var(--box-caution) 22%, var(--slide-bg))",
    ),
];

/// Light fills under text in the text colour: the user journey's sections
/// and tasks, whose labels Mermaid draws in the text colour.
const TINTS: [&str; 6] = [
    TINT_ACCENT,
    TINT_NOTE,
    TINT_TIP,
    TINT_IMPORTANT,
    TINT_WARNING,
    TINT_CAUTION,
];

/// The colours of pie slices, git branches, mindmap and timeline sections
/// and journey sections, in order.
const PALETTE: [&str; 12] = [
    ACCENT,
    NOTE,
    TIP,
    IMPORTANT,
    WARNING,
    CAUTION,
    SOFT_ACCENT,
    SOFT_NOTE,
    SOFT_TIP,
    SOFT_IMPORTANT,
    SOFT_WARNING,
    SOFT_CAUTION,
];

impl Slot {
    /// The marker colour a slide diagram is rendered with for this slot.
    fn marker(self) -> &'static str {
        match self {
            Slot::Background => BACKGROUND,
            Slot::Surface => SURFACE,
            Slot::SurfaceAlt => SURFACE_ALT,
            Slot::Line => LINE,
            Slot::Rule => RULE,
            Slot::Text => TEXT,
            Slot::Accent => ACCENT,
        }
    }
}

/// Why a rendered diagram's SVG is not inlined in a slide. `pub` only to
/// appear in [`MermaidError::Svg`]; its module is private.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SvgError {
    /// A tag, comment or CDATA section does not end, or an attribute
    /// cannot be read.
    #[error("the diagram's SVG is malformed")]
    Malformed,
    /// A script, `foreignObject`, embedded document, event attribute or
    /// `javascript:` value.
    #[error("the diagram's SVG holds markup that is not inlined")]
    Unsafe,
}

/// How many rendered diagrams the cache keeps.
const CACHE_CAPACITY: usize = 64;

type CacheEntry = (String, String, Result<String, MermaidError>);

/// Rendered diagrams by id and source, the most recent last.
static CACHE: LazyLock<Mutex<VecDeque<CacheEntry>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(CACHE_CAPACITY)));

/// The slide renderer, built once: its config does not change.
static RENDERER: LazyLock<Renderer> = LazyLock::new(|| {
    Renderer::new().with_presentation_engine(
        MermaidEngine::new()
            .with_site_config(SourcePresentationConfig::from_value(slide_site_config())),
    )
});

/// Render `source` (a fenced block's content) as an SVG to inline in a
/// slide, its root element and the ids in it derived from `id` (an XML
/// name unique on the page), its colours the slide's custom properties
/// (see the module docs). Blocking, bounded like
/// [`super::MermaidTheme::render`]; a diagram rendered before with the same
/// id and source comes from the cache.
pub(in crate::markdown) fn render_slide_mermaid(
    source: &str,
    id: &str,
) -> Result<String, MermaidError> {
    cached(source, id, || {
        let request = SvgRequest {
            options: SvgRenderOptions {
                diagram_id: Some(id.to_string()),
                ..SvgRequest::default().options
            },
            ..SvgRequest::default()
        };
        let svg = render_svg(source, &RENDERER, request, SLIDE_DEADLINE)?;
        Ok(rewrite(&svg)?)
    })
}

/// How long one slide diagram may take: shorter than a note's
/// ([`super::MERMAID_DEADLINE`]), since the deck renders on the presenting
/// thread and a live update waits for it. A diagram that needs longer
/// stays a code block.
const SLIDE_DEADLINE: Duration = Duration::from_millis(500);

/// Drop the cached time-outs, so the next render of those diagrams tries
/// again: a new deck calls it (a diagram may only have timed out because
/// the machine was busy), live updates keep the cache as it is.
pub(in crate::markdown) fn forget_slide_time_outs() {
    CACHE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .retain(|(_, _, result)| *result != Err(MermaidError::TimedOut));
}

/// The cached result for `id` and `source`, else `render`'s, which is kept:
/// errors too, a time-out included, so a diagram that cannot be drawn
/// costs its deadline once, not on every live update, until its source
/// changes.
fn cached(
    source: &str,
    id: &str,
    render: impl FnOnce() -> Result<String, MermaidError>,
) -> Result<String, MermaidError> {
    {
        let mut cache = CACHE.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(at) = cache.iter().position(|(i, s, _)| i == id && s == source) {
            if let Some(entry) = cache.remove(at) {
                let result = entry.2.clone();
                cache.push_back(entry);
                return result;
            }
        }
    }
    let result = render();
    let mut cache = CACHE.lock().unwrap_or_else(|err| err.into_inner());
    if cache.len() >= CACHE_CAPACITY {
        cache.pop_front();
    }
    cache.push_back((id.to_string(), source.to_string(), result.clone()));
    result
}

/// The Mermaid config of slide diagrams: a note's
/// ([`super::MermaidTheme::site_config`]), in marker colours, plus the
/// palettes Mermaid would otherwise derive.
fn slide_site_config() -> Value {
    let mut config = site_config_with(true, MERMAID_FONT, |slot| slot.marker().to_string());
    if let Some(variables) = config
        .get_mut("themeVariables")
        .and_then(Value::as_object_mut)
    {
        let mut set = |name: String, colour: &str| {
            variables.insert(name, colour.into());
        };
        for (index, colour) in PALETTE.iter().enumerate() {
            set(format!("pie{}", index + 1), colour);
            set(format!("cScale{index}"), colour);
            set(format!("cScaleLabel{index}"), BACKGROUND);
            // The line under a mindmap or timeline node.
            set(format!("cScaleInv{index}"), RULE);
            set(format!("cScalePeer{index}"), RULE);
        }
        for (index, colour) in PALETTE.iter().take(8).enumerate() {
            set(format!("git{index}"), colour);
            set(format!("gitInv{index}"), BACKGROUND);
            set(format!("gitBranchLabel{index}"), BACKGROUND);
        }
        for (index, tint) in TINTS.iter().cycle().take(8).enumerate() {
            set(format!("fillType{index}"), tint);
        }
        for (name, colour) in [
            ("critBkgColor", CAUTION),
            ("critBorderColor", CAUTION),
            ("vertLineColor", RULE),
            ("arrowheadColor", LINE),
            ("rowOdd", SURFACE),
            ("rowEven", SURFACE_ALT),
            ("branchLabelColor", BACKGROUND),
            ("scaleLabelColor", BACKGROUND),
            // Mermaid shades quadrants 2–4 from the primary colour, which
            // from a dark marker stays dark on a light slide.
            ("quadrant1Fill", SURFACE),
            ("quadrant2Fill", SURFACE_ALT),
            ("quadrant3Fill", SURFACE),
            ("quadrant4Fill", SURFACE_ALT),
        ] {
            set(name.to_string(), colour);
        }
        // The XY chart's bars and lines: Mermaid's fixed pastel palette
        // otherwise, light on a light slide.
        variables.insert(
            "xyChart".into(),
            serde_json::json!({ "plotColorPalette": PALETTE.join(",") }),
        );
    }
    config
}

/// The colour attributes a marker is moved out of, into `style`.
const COLOUR_ATTRIBUTES: [&str; 5] = ["fill", "stroke", "stop-color", "flood-color", "color"];

/// Elements never inlined in a slide.
const REFUSED_ELEMENTS: [&str; 5] = ["script", "foreignobject", "iframe", "object", "embed"];

/// Rewrite `svg` tag by tag: markers to CSS, the root sized. merman writes
/// no scripts, event attributes or `javascript:` links; finding one (or a
/// tag that does not end) is an error, a guard against a change of that,
/// and the slide then shows the diagram's source.
fn rewrite(svg: &str) -> Result<String, SvgError> {
    let mut out = String::with_capacity(svg.len() + svg.len() / 4);
    let mut rest = svg;
    let mut root = true;
    let mut in_style = false;
    // How many `<marker>`s the scan is in.
    let mut markers = 0usize;
    while let Some(open) = rest.find('<') {
        let text = &rest[..open];
        if in_style {
            out.push_str(&colours_to_css(text));
        } else {
            out.push_str(text);
        }
        rest = &rest[open..];
        if let Some(cdata) = rest.strip_prefix("<![CDATA[") {
            let end = cdata.find("]]>").ok_or(SvgError::Malformed)?;
            out.push_str("<![CDATA[");
            out.push_str(&colours_to_css(&cdata[..end]));
            out.push_str("]]>");
            rest = &cdata[end + 3..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = &comment[comment.find("-->").ok_or(SvgError::Malformed)? + 3..];
            continue;
        }
        let end = tag_end(rest).ok_or(SvgError::Malformed)?;
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix("</") {
            if tag_name(name).eq_ignore_ascii_case("style") {
                in_style = false;
            }
            if tag_name(name).eq_ignore_ascii_case("marker") {
                markers = markers.saturating_sub(1);
            }
            out.push_str(tag);
            continue;
        }
        if tag.starts_with("<!") || tag.starts_with("<?") {
            out.push_str(tag);
            continue;
        }
        let name = tag_name(&tag[1..]);
        if REFUSED_ELEMENTS
            .iter()
            .any(|refused| name.eq_ignore_ascii_case(refused))
        {
            return Err(SvgError::Unsafe);
        }
        if name.eq_ignore_ascii_case("style") && !tag.ends_with("/>") {
            in_style = true;
        }
        if name.eq_ignore_ascii_case("marker") && !tag.ends_with("/>") {
            markers += 1;
        }
        out.push_str(&rewrite_tag(tag, name, root, markers > 0)?);
        root = false;
    }
    out.push_str(rest);
    Ok(out)
}

/// The index of the `>` ending the tag `tag` starts with, outside quotes.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '>') => return Some(at),
            _ => {}
        }
    }
    None
}

/// The element name at the start of `rest` (after `<` or `</`).
fn tag_name(rest: &str) -> &str {
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .unwrap_or(rest.len());
    &rest[..end]
}

/// One start tag rewritten: markers in colour attributes moved into its
/// `style` (before the declarations it has, which win over attributes as
/// before), markers in `style` rewritten, and the root `<svg>` sized. An
/// event attribute or a `javascript:` value is refused, as is an attribute
/// it cannot read. In a `<marker>` (`in_marker`), a white `fill` is the
/// background: Mermaid draws hollow arrowheads and ER circles filled white.
fn rewrite_tag(tag: &str, name: &str, root: bool, in_marker: bool) -> Result<String, SvgError> {
    let close = if tag.ends_with("/>") { "/>" } else { ">" };
    let body = &tag[1 + name.len()..tag.len() - close.len()];
    let mut attributes: Vec<(String, String)> = Vec::new();
    let mut moved = String::new();
    let mut rest = body;
    while !rest.trim().is_empty() {
        let (attribute, value, after) = next_attribute(rest).ok_or(SvgError::Malformed)?;
        rest = after;
        let script = attribute
            .get(..2)
            .is_some_and(|start| start.eq_ignore_ascii_case("on"))
            || value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("javascript:");
        if script {
            return Err(SvgError::Unsafe);
        }
        let hollow = in_marker
            && attribute == "fill"
            && ["white", "#fff", "#ffffff"]
                .iter()
                .any(|white| value.trim().eq_ignore_ascii_case(white));
        let css = if hollow {
            "var(--slide-bg)".to_string()
        } else {
            colours_to_css(value)
        };
        if COLOUR_ATTRIBUTES.contains(&attribute) && css != value {
            moved.push_str(&format!("{attribute}:{css};"));
        } else if attribute == "style" {
            attributes.push((attribute.to_string(), css));
        } else {
            attributes.push((attribute.to_string(), value.to_string()));
        }
    }
    if root {
        if let Some((width, height)) = mermaid_svg_size(tag) {
            attributes.retain(|(attribute, _)| {
                !matches!(attribute.as_str(), "width" | "height" | "style")
            });
            attributes.push(("width".into(), format!("{width}")));
            attributes.push(("height".into(), format!("{height}")));
        }
    }
    if !moved.is_empty() {
        match attributes
            .iter_mut()
            .find(|(attribute, _)| attribute == "style")
        {
            Some((_, style)) => *style = format!("{moved}{style}"),
            None => attributes.push(("style".into(), moved)),
        }
    }
    let mut out = format!("<{name}");
    for (attribute, value) in attributes {
        // A value read from single quotes may hold a `"`, which would end
        // the double-quoted value and start another attribute.
        out.push_str(&format!(
            " {attribute}=\"{}\"",
            value.replace('"', "&quot;")
        ));
    }
    out.push_str(close);
    Ok(out)
}

/// The next `name="value"` (or single-quoted) attribute in a tag's body:
/// its name, its value as written (entities kept) and the rest. A value
/// in single quotes that holds a `"` is not expected from merman; it is
/// written back in double quotes with the `"` as `&quot;`.
fn next_attribute(body: &str) -> Option<(&str, &str, &str)> {
    let body = body.trim_start();
    let eq = body.find('=')?;
    let name = body[..eq].trim();
    let after = body[eq + 1..].trim_start();
    let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let end = after[1..].find(quote)? + 1;
    Some((name, &after[1..end], &after[end + 1..]))
}

/// `text` with every marker colour (`#rrggbb`, `rgb()`, `rgba()`, `hsl()`,
/// `hsla()`) replaced by its CSS.
fn colours_to_css(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['#', 'r', 'h']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match colour_at(rest) {
            Some((css, len)) => {
                out.push_str(&css);
                rest = &rest[len..];
            }
            None => {
                let next = rest.chars().next().map_or(1, char::len_utf8);
                out.push_str(&rest[..next]);
                rest = &rest[next..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The CSS of the marker colour `text` starts with and its length.
fn colour_at(text: &str) -> Option<(String, usize)> {
    if let Some(hex) = text.strip_prefix('#') {
        let digits = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
        if digits != 6 {
            return None;
        }
        let colour = &text[..7];
        return css_of(rgb_of_hex(colour)?, 1.0).map(|css| (css, 7));
    }
    let (open, hsl) = ["rgba(", "rgb(", "hsla(", "hsl("]
        .iter()
        .find(|open| text.starts_with(**open))
        .map(|open| (open.len(), open.starts_with('h')))?;
    let close = text.find(')')?;
    let numbers: Vec<f64> = text[open..close]
        .split([',', ' ', '/'])
        .filter(|part| !part.is_empty())
        .map(|part| match part.strip_suffix('%') {
            Some(percent) => percent.parse::<f64>().map(|value| value / 100.),
            None => part.parse::<f64>(),
        })
        .collect::<Result<_, _>>()
        .ok()?;
    let (channels, alpha) = match numbers[..] {
        [a, b, c] => ([a, b, c], 1.0),
        [a, b, c, alpha] => ([a, b, c], alpha),
        _ => return None,
    };
    let rgb = if hsl {
        hsl_to_rgb(channels[0], channels[1], channels[2])
    } else {
        channels.map(|channel| channel.round().clamp(0., 255.) as u8)
    };
    css_of(rgb, alpha).map(|css| (css, close + 1))
}

/// The CSS of the marker `rgb` at `alpha`, if it is one.
fn css_of(rgb: [u8; 3], alpha: f64) -> Option<String> {
    let css = COLOURS
        .iter()
        .find(|(marker, _)| rgb_of_hex(marker) == Some(rgb))
        .map(|(_, css)| *css)?;
    Some(if alpha >= 1.0 {
        css.to_string()
    } else {
        let percent = (alpha.clamp(0., 1.) * 1000.).round() / 10.;
        format!("color-mix(in srgb, {css} {percent}%, transparent)")
    })
}

fn rgb_of_hex(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.strip_prefix('#')?;
    let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// `hsl()` channels (hue in degrees, saturation and lightness 0–1) as RGB.
fn hsl_to_rgb(hue: f64, saturation: f64, lightness: f64) -> [u8; 3] {
    let hue = hue.rem_euclid(360.) / 360.;
    let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
    let channel = |offset: f64| {
        let h = (hue + offset).rem_euclid(1.) * 6.;
        let x = chroma * (1. - (h % 2. - 1.).abs());
        let (r, g, b) = match h as u8 {
            0 => (chroma, x, 0.),
            1 => (x, chroma, 0.),
            2 => (0., chroma, x),
            3 => (0., x, chroma),
            4 => (x, 0., chroma),
            _ => (chroma, 0., x),
        };
        let m = lightness - chroma / 2.;
        [r + m, g + m, b + m]
    };
    let [r, g, b] = channel(0.);
    [r, g, b].map(|value| (value * 255.).round().clamp(0., 255.) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_distinct_and_cover_every_slot() {
        for (index, (marker, _)) in COLOURS.iter().enumerate() {
            assert!(rgb_of_hex(marker).is_some(), "{marker}");
            assert!(
                COLOURS[index + 1..]
                    .iter()
                    .all(|(other, _)| other != marker),
                "{marker} twice"
            );
        }
        for slot in [
            Slot::Background,
            Slot::Surface,
            Slot::SurfaceAlt,
            Slot::Line,
            Slot::Rule,
            Slot::Text,
            Slot::Accent,
        ] {
            assert!(
                COLOURS.iter().any(|(marker, _)| *marker == slot.marker()),
                "{slot:?}"
            );
        }
    }

    #[test]
    fn marker_colours_in_any_notation_become_css() {
        assert_eq!(colours_to_css("fill:#131314;"), "fill:var(--slide-bg);");
        assert_eq!(colours_to_css("fill:#DEDEDF"), "fill:var(--slide-fg)");
        assert_eq!(
            colours_to_css("stroke:rgb(180, 180, 181)"),
            "stroke:var(--accent)"
        );
        assert_eq!(
            colours_to_css("background:rgba(19, 19, 20, 0.5)"),
            "background:color-mix(in srgb, var(--slide-bg) 50%, transparent)"
        );
        assert_eq!(
            colours_to_css("fill:hsl(240, 1.4%, 11.6%)"),
            "fill:var(--surface)"
        );
        // Other colours, short hex and longer hex runs stay.
        for kept in [
            "fill:#131315",
            "fill:#000",
            "fill:#13131400",
            "fill:rgb(0, 0, 0)",
            "url(#x)",
            "hsl(not a colour)",
            "rgb(",
        ] {
            assert_eq!(colours_to_css(kept), kept);
        }
    }

    #[test]
    fn colour_attributes_move_into_the_style_and_the_root_is_sized() {
        let svg = r##"<svg id="d" width="100%" style="max-width:120px" viewBox="0 0 120 80" xmlns="http://www.w3.org/2000/svg"><style>#d .node{fill:#1d1d1e;stroke:#b4b4b5;}</style><rect fill="#1d1d1e" stroke="#000" style="opacity:0.5"/><text fill='#dededf' x="1">a &lt;b&gt; &amp; #131314</text></svg>"##;
        let out = rewrite(svg).expect("well-formed");
        assert!(out.contains("height=\"80\""), "{out}");
        assert_eq!(
            out,
            r##"<svg id="d" viewBox="0 0 120 80" xmlns="http://www.w3.org/2000/svg" width="120" height="80"><style>#d .node{fill:var(--surface);stroke:var(--accent);}</style><rect stroke="#000" style="fill:var(--surface);opacity:0.5"/><text x="1" style="fill:var(--slide-fg);">a &lt;b&gt; &amp; #131314</text></svg>"##
        );
        assert_eq!(rewrite("<svg><g"), Err(SvgError::Malformed));
        assert_eq!(
            rewrite("<svg><g x=1></g></svg>"),
            Err(SvgError::Malformed),
            "unquoted"
        );
    }

    #[test]
    fn a_quote_in_a_single_quoted_value_cannot_start_an_attribute() {
        let svg = r#"<svg><text title='a "x" onmouseover="alert(1)"'>t</text></svg>"#;
        let out = rewrite(svg).expect("well-formed");
        assert_eq!(
            out,
            r#"<svg><text title="a &quot;x&quot; onmouseover=&quot;alert(1)&quot;">t</text></svg>"#
        );
    }

    #[test]
    fn a_hollow_marker_is_filled_with_the_background() {
        let svg = r#"<svg viewBox="0 0 10 10"><marker id="m"><circle fill="white" r="6"/></marker><circle fill="white" r="1"/></svg>"#;
        let out = rewrite(svg).expect("well-formed");
        assert!(
            out.contains(
                r#"<marker id="m"><circle r="6" style="fill:var(--slide-bg);"/></marker>"#
            ),
            "{out}"
        );
        // Outside a marker, white stays white.
        assert!(out.contains(r#"<circle fill="white" r="1"/>"#), "{out}");
    }

    #[test]
    fn no_marker_colour_survives_in_any_diagram_type() {
        let samples = [
            "flowchart TD\n  A[Open] --> B{Config?}\n  subgraph core\n    B --> C[(Index)]\n  end\n",
            "sequenceDiagram\n  autonumber\n  A->>B: hi\n  Note over A,B: n\n  loop every\n    B-->>A: back\n  end\n",
            "classDiagram\n  class Cave {\n    +read_note(slug) Document\n  }\n  Cave --> Note\n",
            "stateDiagram-v2\n  [*] --> Idle\n  state Busy {\n    [*] --> Work\n  }\n  Idle --> Busy : go\n",
            "erDiagram\n  USER ||--o{ CAVE : owns\n  CAVE }o--|| SNAPSHOT : has\n",
            "gantt\n  dateFormat YYYY-MM-DD\n  section S\n  Task :a1, 2026-12-01, 2d\n  Crit :crit, 2026-12-02, 1d\n",
            "pie title Notes\n  \"A\" : 3\n  \"B\" : 5\n",
            "mindmap\n  root((Granit))\n    Notes\n    Agent\n",
            "timeline\n  title T\n  2025 : one\n  2026 : two\n",
            "gitGraph\n  commit\n  branch dev\n  commit\n",
            "quadrantChart\n  x-axis Low --> High\n  y-axis Low --> High\n  a: [0.3, 0.6]\n",
            "xychart-beta\n  x-axis [a, b]\n  bar [1, 2]\n  line [2, 1]\n",
            "journey\n  title T\n  section S\n    Write: 5: Me\n",
        ];
        for (index, source) in samples.iter().enumerate() {
            let svg = render_slide_mermaid(source, &format!("leftover-{index}"))
                .unwrap_or_else(|err| panic!("{source}: {err}"));
            for (marker, _) in COLOURS {
                assert!(
                    !svg.to_ascii_lowercase().contains(marker),
                    "{marker} in {source}"
                );
                let [r, g, b] = rgb_of_hex(marker).unwrap();
                assert!(
                    !svg.contains(&format!("rgb({r}, {g}, {b}")),
                    "{marker} in {source}"
                );
            }
        }
    }

    #[test]
    fn a_time_out_is_cached_like_any_result() {
        let source = "flowchart LR\n  slow --> diagram %% a_time_out_is_cached\n";
        let first = cached(source, "timeout-test", || Err(MermaidError::TimedOut));
        assert_eq!(first, Err(MermaidError::TimedOut));
        // Not rendered again: the cached time-out comes back.
        let again = cached(source, "timeout-test", || panic!("rendered again"));
        assert_eq!(again, Err(MermaidError::TimedOut));
        // A new presentation forgets time-outs: the next render tries again.
        forget_slide_time_outs();
        let retried = cached(source, "timeout-test", || Ok("<svg/>".into()));
        assert_eq!(retried, Ok("<svg/>".into()));
        // Another source renders.
        let other = cached("flowchart LR\n  other", "timeout-test", || {
            Ok("<svg/>".into())
        });
        assert_eq!(other, Ok("<svg/>".into()));
        assert!(SLIDE_DEADLINE < super::super::MERMAID_DEADLINE);
    }

    #[test]
    fn markup_that_runs_is_refused() {
        for svg in [
            "<svg><script>alert(1)</script></svg>",
            "<svg><foreignObject><div/></foreignObject></svg>",
            "<svg><a href=\" JavaScript:alert(1)\"/></svg>",
            "<svg><rect onclick=\"alert(1)\"/></svg>",
            "<svg><rect\nonload = 'x'/></svg>",
        ] {
            assert_eq!(rewrite(svg), Err(SvgError::Unsafe), "{svg}");
        }
        // Text that only reads like markup is text.
        assert!(rewrite("<svg><text>turn on = off, javascript: yes</text></svg>").is_ok());
        // Joined into the diagram's error, whose message names the reason.
        let err = MermaidError::from(SvgError::Unsafe);
        assert_eq!(
            err.to_string(),
            "the diagram's SVG holds markup that is not inlined"
        );
    }
}
