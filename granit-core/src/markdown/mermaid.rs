//! Mermaid diagrams to SVG, in pure Rust with `merman` (no mermaid.js).
//!
//! [`MermaidTheme::render`] turns the source of a fenced ` ```mermaid `
//! block into a standalone SVG document in that theme's colours. The host draws
//! it: the app's note view rasterizes it through GPUI's `SvgRenderer`
//! (resvg), which is why every label is SVG `<text>` (`htmlLabels` off, also
//! per diagram type): resvg draws no `foreignObject`, which is where Mermaid
//! puts HTML labels.
//!
//! Colours go through Mermaid's own `base` theme and its `themeVariables`,
//! as concrete colours, with the `classic` look (the `neo` look draws light
//! drop shadows). Mermaid derives further shades from them, so some parts
//! keep colours of their own: pie slices and the git graph's branch colours
//! are derived, the gantt's critical tasks keep Mermaid's red, and the user
//! journey's faces and actor dots their fixed colours.
//!
//! The SVG goes through merman's `resvg_safe` pipeline, which replaces the
//! `foreignObject`s the user journey still writes with SVG text.
//!
//! Every render is bounded: a source over [`MAX_MERMAID_BYTES`] is refused
//! before parsing, the render has a deadline ([`MERMAID_DEADLINE`]) and
//! merman's interactive resource policy, whose limits refuse huge diagrams
//! (a 1,500-node flowchart is refused in milliseconds). An invalid diagram
//! is a [`MermaidError`], never a panic; the host then shows the source.
//!
//! merman's failures become [`MermaidError`]s through its `From` impl.
//!
//! Slides draw diagrams with the same renderer: `slides` is the variant
//! whose SVG is inlined in the presentation page and coloured by the
//! slide's CSS custom properties; an SVG it cannot inline is
//! [`MermaidError::Svg`].
//!
//! The diagram types compiled in are the `diagram-*` features of the
//! `merman` dependency in this crate's `Cargo.toml`; a type left out is
//! reported as [`MermaidError::Invalid`] (no diagram type detected).

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use merman::svg::{RenderResourcePolicy, SvgEnvironment, SvgPipeline};
use merman::{
    MermaidEngine, OperationControl, RenderError, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgRequest,
};
use serde_json::{json, Map, Value};

mod slides;
pub(super) use slides::{forget_slide_time_outs, render_slide_mermaid};

/// A diagram source longer than this many bytes is not rendered: notes hold
/// diagrams a screen or two high, and a huge paste must not keep a
/// background thread busy.
const MAX_MERMAID_BYTES: usize = 32 * 1024;

/// How long one render may take. Ordinary diagrams take 1–10 ms.
const MERMAID_DEADLINE: Duration = Duration::from_secs(2);

/// The font of diagram labels: Mermaid's default list. merman sizes each
/// label's box from its own width tables for this font, so another font
/// (wider ones especially) can overflow the boxes; hosts draw labels with
/// it (the note view's [`MermaidTheme::font_family`], the slides).
pub const MERMAID_FONT: &str = "\"trebuchet ms\", verdana, arial, sans-serif";

/// The colours and font a diagram is drawn with. Colours are CSS colours
/// (`#rrggbb`), written into Mermaid's `themeVariables` as they are.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MermaidTheme {
    /// A dark theme (Mermaid's `darkMode`, which its derived shades follow).
    pub dark: bool,
    /// The page behind the diagram (edge label backgrounds, the gantt's
    /// alternate sections). The SVG itself has no background.
    pub background: String,
    /// Node, actor and task fills.
    pub surface: String,
    /// Cluster, note and section fills: a second surface.
    pub surface_alt: String,
    /// Edges, arrows and the borders of clusters and notes.
    pub line: String,
    /// Every label.
    pub text: String,
    /// Node, actor and task borders.
    pub accent: String,
    /// The labels' CSS font family. Mermaid measures labels with its own
    /// tables, so a font much wider than its default can overflow a box.
    pub font_family: String,
}

/// Why a diagram was not rendered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MermaidError {
    /// The source is longer than the limit (32 KiB).
    #[error("the diagram is longer than {MAX_MERMAID_BYTES} bytes")]
    TooLong,
    /// Rendering took longer than its deadline.
    #[error("the diagram took too long to render")]
    TimedOut,
    /// The diagram exceeds one of merman's resource limits.
    #[error("the diagram is too large to draw: {0}")]
    TooLarge(String),
    /// The source is not a valid diagram (of a type compiled in): the
    /// parser's message, naming the diagram type when it was detected.
    #[error("{0}")]
    Invalid(String),
    /// A slide diagram rendered, but its SVG is not inlined in the page.
    #[error(transparent)]
    Svg(#[from] slides::SvgError),
}

impl From<RenderError> for MermaidError {
    fn from(err: RenderError) -> Self {
        match err {
            RenderError::Cancelled(_) => MermaidError::TimedOut,
            RenderError::ResourceLimitExceeded(limit) => MermaidError::TooLarge(limit.to_string()),
            other => MermaidError::Invalid(other.to_string()),
        }
    }
}

impl MermaidTheme {
    /// Render `source` (a fenced block's content) to a standalone SVG
    /// document drawn in this theme. Blocking (1–10 ms for an ordinary
    /// diagram, at most 2 s); call it off the UI thread.
    pub fn render(&self, source: &str) -> Result<String, MermaidError> {
        render_svg(
            source,
            &self.renderer(),
            SvgRequest::default(),
            MERMAID_DEADLINE,
        )
    }

    /// The renderer of this theme: the cached one ([`RENDERER`]) when the
    /// last render was in this theme, else a new one, which is cached.
    fn renderer(&self) -> Renderer {
        let mut cached = RENDERER.lock().unwrap_or_else(|err| err.into_inner());
        if let Some((cached_theme, renderer)) = cached.as_ref() {
            if cached_theme == self {
                return renderer.clone();
            }
        }
        let renderer = Renderer::new().with_presentation_engine(
            MermaidEngine::new()
                .with_site_config(SourcePresentationConfig::from_value(self.site_config())),
        );
        *cached = Some((self.clone(), renderer.clone()));
        renderer
    }

    /// The host-owned Mermaid configuration: SVG text labels and the `base`
    /// theme with this theme's colours.
    fn site_config(&self) -> Value {
        site_config_with(self.dark, &self.font_family, |slot| {
            slot.of(self).to_string()
        })
    }
}

/// The layout size in px of a diagram [`MermaidTheme::render`] rendered: the
/// root `<svg>`'s `viewBox` (merman writes `width="100%"`), else its
/// numeric `width` and `height`. `None` when neither gives a positive size.
/// A host that rasterizes with a size cap (GPUI's is 8192 px a side) draws
/// the bitmap at this size, not at the bitmap's.
pub fn mermaid_svg_size(svg: &str) -> Option<(f32, f32)> {
    let start = svg.find("<svg")?;
    let tag = &svg[start..start + svg[start..].find('>')?];
    let attribute = |name: &str| {
        let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let end = at + tag[at..].find('"')?;
        Some(&tag[at..end])
    };
    let positive = |(width, height): (f32, f32)| {
        (width.is_finite() && height.is_finite() && width > 0. && height > 0.)
            .then_some((width, height))
    };
    let from_view_box = attribute("viewBox").and_then(|view_box| {
        let parts: Vec<f32> = view_box
            .split([' ', ','])
            .filter(|part| !part.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        match parts[..] {
            [_, _, width, height] => positive((width, height)),
            _ => None,
        }
    });
    from_view_box.or_else(|| {
        let number = |name| attribute(name)?.trim_end_matches("px").parse::<f32>().ok();
        positive((number("width")?, number("height")?))
    })
}

/// Render `source` with `renderer`, bounded as the module docs say, within
/// `deadline` ([`MERMAID_DEADLINE`] for notes). The seam for a variant with
/// other options (a diagram id, another site config, a shorter deadline).
fn render_svg(
    source: &str,
    renderer: &Renderer,
    mut request: SvgRequest,
    deadline: Duration,
) -> Result<String, MermaidError> {
    if source.len() > MAX_MERMAID_BYTES {
        return Err(MermaidError::TooLong);
    }
    request.environment =
        SvgEnvironment::deterministic().with_resource_policy(RenderResourcePolicy::interactive());
    request.pipeline = Some(SvgPipeline::resvg_safe());
    let control = OperationControl::new().with_deadline(deadline);
    match renderer.render(RenderRequest::svg(source, control, request))? {
        RenderOutput::Svg(Some(svg)) => Ok(svg.svg().to_string()),
        _ => Err(MermaidError::Invalid(RenderError::NoDiagram.to_string())),
    }
}

/// The last theme's renderer, kept since building its engine from the
/// site config is a cost per render otherwise. Cloned out of the lock, so
/// renders run in parallel.
static RENDERER: LazyLock<Mutex<Option<(MermaidTheme, Renderer)>>> =
    LazyLock::new(|| Mutex::new(None));

/// [`MermaidTheme::site_config`] with the colour of each [`Slot`] from `colour`; the
/// slide variant passes marker colours (`slides`). The `themeVariables`
/// object is the config's `"themeVariables"` member, for a caller to add to.
fn site_config_with(dark: bool, font_family: &str, colour: impl Fn(Slot) -> String) -> Value {
    let mut variables = Map::new();
    variables.insert("darkMode".into(), Value::Bool(dark));
    variables.insert("fontFamily".into(), font_family.into());
    for (name, slot) in THEME_VARIABLES {
        variables.insert((*name).into(), colour(*slot).into());
    }
    // The section colours of mindmaps, timelines and journeys: Mermaid
    // derives them from the primary colour and darkens them (by 75 % in
    // dark mode, which turns a dark surface black), unless they are set.
    for index in 0..12 {
        variables.insert(format!("cScale{index}"), colour(Slot::Accent).into());
        variables.insert(
            format!("cScaleLabel{index}"),
            colour(Slot::Background).into(),
        );
    }
    json!({
        "theme": "base",
        "look": "classic",
        "fontFamily": font_family,
        "htmlLabels": false,
        "flowchart": { "htmlLabels": false },
        "class": { "htmlLabels": false },
        "state": { "htmlLabels": false },
        "themeVariables": variables,
    })
}

/// Which colour of a [`MermaidTheme`] a theme variable takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Background,
    Surface,
    SurfaceAlt,
    /// Edges and arrows.
    Line,
    /// Borders of clusters, notes and grid lines: the theme's line colour
    /// in a note, the fainter `--line` on a slide.
    Rule,
    Text,
    Accent,
}

impl Slot {
    fn of(self, theme: &MermaidTheme) -> &str {
        match self {
            Slot::Background => &theme.background,
            Slot::Surface => &theme.surface,
            Slot::SurfaceAlt => &theme.surface_alt,
            Slot::Line | Slot::Rule => &theme.line,
            Slot::Text => &theme.text,
            Slot::Accent => &theme.accent,
        }
    }
}

/// Mermaid's `themeVariables` set from the theme. Variables not listed are
/// derived by Mermaid from these (pie slices, git branches, the gantt's
/// critical tasks keep their own colours).
const THEME_VARIABLES: &[(&str, Slot)] = {
    use Slot::*;
    &[
        ("background", Background),
        ("primaryColor", Surface),
        ("primaryTextColor", Text),
        ("primaryBorderColor", Accent),
        ("secondaryColor", SurfaceAlt),
        ("secondaryTextColor", Text),
        ("secondaryBorderColor", Rule),
        ("tertiaryColor", SurfaceAlt),
        ("tertiaryTextColor", Text),
        ("tertiaryBorderColor", Rule),
        ("mainBkg", Surface),
        ("nodeBorder", Accent),
        ("nodeTextColor", Text),
        ("textColor", Text),
        ("titleColor", Text),
        ("lineColor", Line),
        ("clusterBkg", SurfaceAlt),
        ("clusterBorder", Rule),
        ("edgeLabelBackground", Background),
        ("noteBkgColor", SurfaceAlt),
        ("noteTextColor", Text),
        ("noteBorderColor", Rule),
        // Sequence diagrams.
        ("actorBkg", Surface),
        ("actorBorder", Accent),
        ("actorTextColor", Text),
        ("actorLineColor", Rule),
        ("signalColor", Text),
        ("signalTextColor", Text),
        ("labelBoxBkgColor", Surface),
        ("labelBoxBorderColor", Rule),
        ("labelTextColor", Text),
        ("loopTextColor", Text),
        ("activationBkgColor", SurfaceAlt),
        ("activationBorderColor", Rule),
        ("sequenceNumberColor", Background),
        // Gantt charts.
        ("sectionBkgColor", SurfaceAlt),
        ("altSectionBkgColor", Background),
        ("sectionBkgColor2", SurfaceAlt),
        ("gridColor", Rule),
        ("excludeBkgColor", SurfaceAlt),
        ("taskBkgColor", Surface),
        ("taskBorderColor", Accent),
        ("taskTextColor", Text),
        ("taskTextLightColor", Text),
        ("taskTextDarkColor", Text),
        ("taskTextOutsideColor", Text),
        ("taskTextClickableColor", Accent),
        ("activeTaskBkgColor", SurfaceAlt),
        ("activeTaskBorderColor", Accent),
        ("doneTaskBkgColor", SurfaceAlt),
        ("doneTaskBorderColor", Rule),
        ("todayLineColor", Accent),
        // Class, ER and state diagrams.
        ("labelColor", Text),
        ("attributeBackgroundColorOdd", Surface),
        ("attributeBackgroundColorEven", SurfaceAlt),
        ("relationColor", Line),
        ("relationLabelColor", Text),
        ("relationLabelBackground", Background),
        ("stateBkg", Surface),
        ("stateLabelColor", Text),
        ("compositeBackground", SurfaceAlt),
        ("compositeTitleBackground", Surface),
        ("transitionColor", Line),
        ("transitionLabelColor", Text),
        // Pie and quadrant charts.
        ("pieTitleTextColor", Text),
        ("pieSectionTextColor", Text),
        ("pieLegendTextColor", Text),
        ("pieStrokeColor", Background),
        ("pieOuterStrokeColor", Line),
        ("quadrant1TextFill", Text),
        ("quadrant2TextFill", Text),
        ("quadrant3TextFill", Text),
        ("quadrant4TextFill", Text),
        ("quadrantPointFill", Accent),
        ("quadrantPointTextFill", Text),
        ("quadrantTitleFill", Text),
        ("quadrantXAxisTextFill", Text),
        ("quadrantYAxisTextFill", Text),
        ("quadrantInternalBorderStrokeFill", Rule),
        ("quadrantExternalBorderStrokeFill", Rule),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;

    fn mocha() -> MermaidTheme {
        MermaidTheme {
            dark: true,
            background: "#1e1e2e".into(),
            surface: "#313244".into(),
            surface_alt: "#181825".into(),
            line: "#a6adc8".into(),
            text: "#cdd6f4".into(),
            accent: "#cba6f7".into(),
            font_family: "sans-serif".into(),
        }
    }

    #[test]
    fn a_flowchart_renders_to_svg_with_text_labels_in_the_theme() {
        let svg = mocha()
            .render(
                "flowchart TD\n  A[Open a cave] --> B{Config?}\n  B -->|\"a <b> & c\"| C[Done]\n",
            )
            .expect("a valid flowchart");
        assert!(svg.starts_with("<svg"), "{svg}");
        // Labels are SVG text, a `<tspan>` per word.
        assert!(svg.contains("<text"), "{svg}");
        assert!(svg.contains(">Open</tspan>"), "{svg}");
        assert!(svg.contains(">Done</tspan>"), "{svg}");
        assert!(!svg.contains("foreignObject"), "{svg}");
        assert!(!svg.contains("<script"), "{svg}");
        // A label is escaped, never raw markup.
        assert!(!svg.contains("<b>"), "{svg}");
        // The theme's colours reach the SVG.
        let lower = svg.to_ascii_lowercase();
        assert!(lower.contains("#313244"), "node fill: {svg}");
        assert!(lower.contains("#cba6f7"), "node border: {svg}");
    }

    #[test]
    fn the_size_is_the_svgs_layout_size() {
        let svg = mocha().render("flowchart TD\n  A --> B\n").unwrap();
        let (width, height) = mermaid_svg_size(&svg).expect("a size");
        assert!(width > 10. && height > 10., "{width}x{height}");
        assert_eq!(
            mermaid_svg_size(r#"<svg width="100%" viewBox="0.5 -25 185 394"><g/></svg>"#),
            Some((185., 394.))
        );
        assert_eq!(
            mermaid_svg_size(r#"<svg width="200px" height="80"></svg>"#),
            Some((200., 80.))
        );
        assert_eq!(mermaid_svg_size(r#"<svg viewBox="0 0 0 10"></svg>"#), None);
        assert_eq!(mermaid_svg_size("no svg"), None);
    }

    #[test]
    fn an_invalid_diagram_is_an_error() {
        let theme = mocha();
        let broken = "flowchart TD\n    A[unclosed --> B{{\n    --> --> C\n    subgraph\n";
        assert!(matches!(
            theme.render(broken),
            Err(MermaidError::Invalid(_))
        ));
        assert!(matches!(
            theme.render("this is no diagram"),
            Err(MermaidError::Invalid(_))
        ));
        assert!(theme.render("").is_err());
    }

    #[test]
    fn a_source_over_the_limit_is_refused_unparsed() {
        let mut source = String::from("flowchart TD\n");
        while source.len() <= MAX_MERMAID_BYTES {
            source.push_str("  A --> B\n");
        }
        assert_eq!(mocha().render(&source), Err(MermaidError::TooLong));
    }

    #[test]
    fn a_huge_diagram_is_refused_quickly() {
        let mut source = String::from("flowchart TD\n");
        for i in 0..1500 {
            source.push_str(&format!("n{i}-->n{}\n", i + 1));
        }
        assert!(source.len() <= MAX_MERMAID_BYTES);
        let started = std::time::Instant::now();
        assert!(mocha().render(&source).is_err());
        assert!(started.elapsed() <= MERMAID_DEADLINE + Duration::from_secs(1));
    }

    #[test]
    fn every_compiled_diagram_type_renders_without_foreign_objects() {
        let samples = [
            "sequenceDiagram\n  A->>B: hi\n  Note over A,B: n\n",
            "classDiagram\n  class Cave {\n    +read_note(slug) Document\n  }\n  Cave --> Note\n",
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Busy : go\n",
            "erDiagram\n  USER ||--o{ CAVE : owns\n",
            "gantt\n  dateFormat YYYY-MM-DD\n  section S\n  Task :a1, 2026-12-01, 2d\n",
            "pie title Notes\n  \"A\" : 3\n  \"B\" : 5\n",
            "mindmap\n  root((Granit))\n    Notes\n    Agent\n",
            "timeline\n  title T\n  2025 : one\n  2026 : two\n",
            "gitGraph\n  commit\n  branch dev\n  commit\n",
            "quadrantChart\n  x-axis Low --> High\n  y-axis Low --> High\n  a: [0.3, 0.6]\n",
            "xychart-beta\n  x-axis [a, b]\n  bar [1, 2]\n",
            "journey\n  title T\n  section S\n    Write: 5: Me\n",
        ];
        for source in samples {
            let svg = mocha()
                .render(source)
                .unwrap_or_else(|err| panic!("{source}: {err}"));
            assert!(!svg.contains("foreignObject"), "{source}: {svg}");
            assert!(!svg.contains("<script"), "{source}");
        }
    }
}
