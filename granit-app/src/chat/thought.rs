//! The model's thoughts in the transcript: one muted "Thought for N s"
//! line each, which a click folds open to the full reasoning below it.
//!
//! A thought is written into the transcript's Markdown as a fenced block
//! whose info string is [`THOUGHT`] and the thought's length in seconds,
//! holding the reasoning as it streamed:
//!
//! ````markdown
//! ```granit-thought 12
//! First, look at the note…
//! ```
//! ````
//!
//! so the document keeps every thought it shows. The view's Markdown
//! extensions turn such a block into a custom node ([`parse`]) drawn by
//! [`render`]: the line, and while it is open (its source offset is in the
//! transcript's open set) the reasoning as Markdown in a quiet block under
//! it. A custom block is one atomic block of the document to the view, so a
//! selection across messages takes the line whole, and the reasoning folds
//! in place: a toggle changes only what [`render`] draws, and the view
//! measures its rows again without parsing the document anew
//! (`TextViewState::invalidate_inline_layout`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
};
use gpui_kit::component::{
    h_flex,
    text::{markdown_ast, MarkdownExtensions, MarkdownNode, TextView},
    v_flex, ActiveTheme as _, Icon, IconName, Sizable as _,
};
use granit_core::agent::thought_label;

use super::ChatPanel;
use crate::assets::AppIcon;
use crate::ui;

/// The info string of a thought's fenced block, and its custom node's name.
pub const THOUGHT: &str = "granit-thought";

/// The source offsets of the thoughts shown open, shared by the transcript
/// and the view's renderer.
pub type OpenThoughts = Arc<Mutex<HashSet<usize>>>;

/// A thought as its block holds it.
struct Thought {
    seconds: u64,
    reasoning: SharedString,
}

/// The fenced block of a thought of `seconds` with `reasoning`, ending in a
/// newline. The fence is longer than any run of backticks in the
/// reasoning, so nothing in it can close the block.
pub fn fence(seconds: u64, reasoning: &str) -> String {
    let longest = reasoning
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let mut block = format!("{fence}{THOUGHT} {seconds}\n");
    let reasoning = reasoning.trim_end_matches(['\n', '\r']);
    if !reasoning.trim().is_empty() {
        block.push_str(reasoning);
        block.push('\n');
    }
    block.push_str(&fence);
    block.push('\n');
    block
}

/// The custom node of a thought's fenced block; `None` for any other node.
/// Its text, which a selection across it copies, is its line.
pub fn parse(node: &markdown_ast::Node) -> Option<MarkdownNode> {
    let markdown_ast::Node::Code(code) = node else {
        return None;
    };
    if code.lang.as_deref() != Some(THOUGHT) {
        return None;
    }
    let seconds = code
        .meta
        .as_deref()
        .and_then(|meta| meta.trim().parse().ok())
        .unwrap_or(0);
    Some(
        MarkdownNode::new(
            THOUGHT,
            Thought {
                seconds,
                reasoning: code.value.clone().into(),
            },
        )
        .text(thought_label(seconds)),
    )
}

/// Register thoughts with the view: the parser and the renderer, which
/// reads `open` when it draws and asks `panel` to fold a thought.
pub fn extend(
    extensions: MarkdownExtensions,
    open: OpenThoughts,
    panel: WeakEntity<ChatPanel>,
) -> MarkdownExtensions {
    extensions
        .block_parser(|node, _| parse(node))
        .block_renderer(THOUGHT, move |node, _, cx| render(node, &open, &panel, cx))
}

/// The line of a thought, like a tool call's (muted, one line), with a
/// chevron when it has reasoning to show; open, the reasoning under it in
/// the chat font, muted, as Markdown in a block with a rule at its left.
/// A redacted or empty thought has only the line, and nothing to open.
fn render(
    node: &MarkdownNode,
    open: &OpenThoughts,
    panel: &WeakEntity<ChatPanel>,
    cx: &mut App,
) -> AnyElement {
    let Some(thought) = node.data::<Thought>() else {
        return div().into_any_element();
    };
    let key = node.source_range().map_or(0, |range| range.start);
    let foldable = !thought.reasoning.trim().is_empty();
    let is_open = foldable && open.lock().is_ok_and(|open| open.contains(&key));
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let line = h_flex()
        .id(("chat-thought", key))
        .debug_selector(move || format!("chat-thought-{key}"))
        .gap_2()
        .min_w_0()
        .text_size(ui::TEXT_META)
        .text_color(muted)
        .child(Icon::new(AppIcon::Brain).with_size(px(14.)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(SharedString::from(thought_label(thought.seconds))),
        )
        .when(foldable, |line| {
            let panel = panel.clone();
            line.cursor_pointer()
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall(),
                )
                .on_click(move |_, _, cx| {
                    panel
                        .update(cx, |panel, cx| panel.toggle_thought(key, cx))
                        .ok();
                })
        });
    v_flex()
        .gap_1()
        .child(line)
        .when(is_open, |block| {
            block.child(
                div()
                    .debug_selector(move || format!("chat-thought-{key}-reasoning"))
                    .ml(px(6.))
                    .pl_3()
                    .border_l_2()
                    .border_color(theme.border)
                    .text_color(muted)
                    .child(
                        TextView::markdown(
                            ("chat-thought-reasoning", key),
                            thought.reasoning.clone(),
                        )
                        .selectable(true)
                        .markdown_extensions(MarkdownExtensions::default().raw_html(false)),
                    ),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_holds_any_reasoning() {
        assert_eq!(
            fence(12, "Look at ``this``.\n"),
            "```granit-thought 12\nLook at ``this``.\n```\n"
        );
        assert_eq!(
            fence(3, "Code:\n````\nx\n````"),
            "`````granit-thought 3\nCode:\n````\nx\n````\n`````\n"
        );
        // A redacted thought has an empty block.
        assert_eq!(fence(5, ""), "```granit-thought 5\n```\n");
        assert_eq!(fence(5, " \n"), "```granit-thought 5\n```\n");
    }
}
