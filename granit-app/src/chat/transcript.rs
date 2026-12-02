//! The conversation as one Markdown document.
//!
//! The whole chat is a single document in one `TextView`, so a selection
//! can run across messages and blocks, and the view follows the bottom as
//! one list. Each turn is appended: the user's message, tool calls and
//! errors as top-level blockquotes opened by a `[!user]`, `[!tool]` or
//! `[!error]` marker (drawn as GPUI Kit block surfaces, named by
//! [`USER_SURFACE`], [`TOOL_SURFACE`] and [`ERROR_SURFACE`]), the model's
//! thoughts as fenced blocks the view
//! draws as foldable lines ([`super::thought`]), the assistant's reply as
//! plain Markdown between them. Every method returns the text it appended,
//! for `TextViewState::push_str`; the document only ever grows until it is
//! cleared.

use granit_core::markdown::Markdown;
use granit_types::ToolCallInfo;

use super::thought::{self, OpenThoughts};
use super::wiki_links::{WikiLinkRewriter, WIKI_SCHEME};

/// The surface name of a user message.
pub const USER_SURFACE: &str = "user";
/// The surface name of a tool call.
pub const TOOL_SURFACE: &str = "tool";
/// The surface name of an error.
pub const ERROR_SURFACE: &str = "error";
/// How a tool call shown in the transcript ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolOutcome {
    /// It ran and succeeded: the line is the call alone.
    Done,
    /// It failed, was refused or never ran: " — failed".
    Failed,
    /// The user declined it (a delete the agent asked about): " — denied".
    Denied,
    /// It was still running when the reply was stopped or failed: "—
    /// stopped", since a tool that writes may already have acted.
    Stopped,
}

impl ToolOutcome {
    /// The outcome of a call that ended, `failed` or not, `denied` by the
    /// user or not.
    pub fn ended(failed: bool, denied: bool) -> Self {
        match (failed, denied) {
            (_, true) => Self::Denied,
            (true, false) => Self::Failed,
            (false, false) => Self::Done,
        }
    }

    /// What follows the call on its line.
    fn suffix(self) -> &'static str {
        match self {
            Self::Done => "",
            Self::Failed => " — failed",
            Self::Denied => " — denied",
            Self::Stopped => " — stopped",
        }
    }
}

#[derive(Default)]
pub struct Transcript {
    source: String,
    /// Rewrites the wiki-links of the reply being streamed.
    reply: WikiLinkRewriter,
    /// Link targets appended since the last [`Self::take_targets`].
    targets: Vec<String>,
    /// The source offset of every thought's block, in order.
    thoughts: Vec<usize>,
    /// The thoughts shown open, by source offset.
    open_thoughts: OpenThoughts,
}

impl Transcript {
    /// The transcript of a finished conversation's `source` (a saved one):
    /// its thoughts found again in the source, all closed, and its wiki-link
    /// targets handed out by [`Self::take_targets`] to be resolved. Where
    /// they are is granit-core's to say (`Markdown::fenced_block_starts`,
    /// `Markdown::link_destinations`), not a parser here.
    pub fn restored(source: String) -> Self {
        let markdown = Markdown::body_only(&source);
        let thoughts = markdown.fenced_block_starts(thought::THOUGHT);
        let targets = markdown.link_destinations(WIKI_SCHEME);
        Self {
            source,
            thoughts,
            targets,
            ..Self::default()
        }
    }

    /// The whole document.
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn is_empty(&self) -> bool {
        self.source.is_empty()
    }

    /// Start over with an empty document.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The wiki-link targets appended since the last call, to resolve.
    pub fn take_targets(&mut self) -> Vec<String> {
        let mut targets = std::mem::take(&mut self.targets);
        targets.extend(self.reply.take_targets());
        targets
    }

    /// Append the user's message, as Markdown with its wiki-links.
    pub fn push_user(&mut self, text: &str) -> String {
        let (markdown, targets) = WikiLinkRewriter::rewrite(text.trim_end());
        self.targets.extend(targets);
        self.push_block(USER_SURFACE, &markdown)
    }

    /// Append a chunk of the streamed reply.
    pub fn push_reply(&mut self, chunk: &str) -> String {
        let text = self.reply.feed(chunk);
        self.append(text)
    }

    /// The reply ended (or was interrupted): flush what the wiki-link
    /// rewriter still holds.
    pub fn finish_reply(&mut self) -> String {
        let text = self.reply.finish();
        self.append(text)
    }

    /// Append a tool call, `name(param)`, followed by what its `outcome`
    /// adds (" — failed", " — stopped"). Ends the reply text before it.
    pub fn push_tool_call(&mut self, info: &ToolCallInfo, outcome: ToolOutcome) -> String {
        let call = format!(
            "{}({})",
            info.name,
            info.param.as_deref().unwrap_or_default()
        );
        let mut line = inline_code(&call);
        line.push_str(outcome.suffix());
        let mut text = self.finish_reply();
        text.push_str(&self.push_block(TOOL_SURFACE, &line));
        text
    }

    /// Append a thought of the model that took `seconds`, with its
    /// `reasoning` (empty when the provider sent none of its text), as the
    /// fenced block [`thought`] draws as one foldable line. Ends the reply
    /// text before it.
    pub fn push_thought(&mut self, seconds: u64, reasoning: &str) -> String {
        let mut text = self.finish_reply();
        let mut block = self.separator();
        self.thoughts.push(self.source.len() + block.len());
        block.push_str(&thought::fence(seconds, reasoning));
        block.push('\n');
        text.push_str(&self.append(block));
        text
    }

    /// The source offset of every thought, in order: what
    /// [`Self::toggle_thought`] takes.
    #[cfg(test)]
    pub fn thoughts(&self) -> &[usize] {
        &self.thoughts
    }

    /// The thoughts shown open, for the view's renderer.
    pub fn open_thoughts(&self) -> OpenThoughts {
        self.open_thoughts.clone()
    }

    /// Open the thought at the source offset `at`, or close it when it is
    /// open. Returns whether it is open now; an offset that is no thought
    /// changes nothing.
    pub fn toggle_thought(&mut self, at: usize) -> bool {
        if !self.thoughts.contains(&at) {
            return false;
        }
        let Ok(mut open) = self.open_thoughts.lock() else {
            return false;
        };
        if open.remove(&at) {
            false
        } else {
            open.insert(at)
        }
    }

    /// Whether the thought at the source offset `at` is shown open.
    #[cfg(test)]
    pub fn is_thought_open(&self, at: usize) -> bool {
        self.open_thoughts
            .lock()
            .is_ok_and(|open| open.contains(&at))
    }

    /// Append an error message, as plain text. Ends the reply text before
    /// it.
    pub fn push_error(&mut self, message: &str) -> String {
        let mut text = self.finish_reply();
        text.push_str(&self.push_block(ERROR_SURFACE, &escape_markdown(message)));
        text
    }

    /// Append `markdown` as a surface block, on its own after a blank line.
    fn push_block(&mut self, surface: &str, markdown: &str) -> String {
        let mut text = self.separator();
        text.push_str(&format!("> [!{surface}]\n"));
        for line in markdown.lines() {
            if line.is_empty() {
                text.push_str(">\n");
            } else {
                text.push_str("> ");
                text.push_str(line);
                text.push('\n');
            }
        }
        // The blank line ends the blockquote, so the text after it is not
        // a lazy continuation.
        text.push('\n');
        self.append(text)
    }

    /// What ends the document's last block, so the next one starts fresh.
    fn separator(&self) -> String {
        if self.source.is_empty() || self.source.ends_with("\n\n") {
            String::new()
        } else if self.source.ends_with('\n') {
            "\n".to_string()
        } else {
            "\n\n".to_string()
        }
    }

    fn append(&mut self, text: String) -> String {
        self.source.push_str(&text);
        text
    }
}

/// `text` as an inline code span, whatever backticks it contains, on one
/// line.
fn inline_code(text: &str) -> String {
    let text = text.replace(['\n', '\r'], " ");
    let fence = "`".repeat(longest_backtick_run(&text) + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

/// The length of the longest run of backticks in `text` (0 without any): a
/// code span or fence one longer holds it whole.
pub(super) fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// `text` with every ASCII punctuation character backslash-escaped, so
/// Markdown reads none of it as markup.
pub(super) fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_become_surface_blocks_and_reply_text() {
        let mut transcript = Transcript::default();
        let mut pushed = transcript.push_user("Hi [[a]]\n\nsecond");
        pushed.push_str(&transcript.push_reply("Reading "));
        let read = |slug: &str| ToolCallInfo {
            name: "read_note".into(),
            param: Some(slug.into()),
        };
        pushed.push_str(&transcript.push_tool_call(&read("a"), ToolOutcome::Done));
        pushed.push_str(&transcript.push_tool_call(&read("ghost"), ToolOutcome::Failed));
        pushed.push_str(&transcript.push_tool_call(&read("slow"), ToolOutcome::Stopped));
        pushed.push_str(&transcript.push_tool_call(&read("kept"), ToolOutcome::Denied));
        pushed.push_str(&transcript.push_reply("Done, see [["));
        pushed.push_str(&transcript.push_reply("b]]"));
        pushed.push_str(&transcript.finish_reply());
        pushed.push_str(&transcript.push_error("Boom *bold*"));

        let expected = concat!(
            "> [!user]\n> Hi [a](<wiki:a>)\n>\n> second\n\n",
            "Reading \n\n> [!tool]\n> `read_note(a)`\n\n",
            "> [!tool]\n> `read_note(ghost)` — failed\n\n",
            "> [!tool]\n> `read_note(slow)` — stopped\n\n",
            "> [!tool]\n> `read_note(kept)` — denied\n\n",
            "Done, see [b](<wiki:b>)\n\n> [!error]\n> Boom \\*bold\\*\n\n",
        );
        assert_eq!(transcript.source(), expected);
        assert_eq!(
            pushed,
            transcript.source(),
            "the pushed text is the document"
        );
        assert_eq!(transcript.take_targets(), vec!["a", "b"]);
    }

    #[test]
    fn thoughts_are_blocks_of_their_own_that_toggle_open() {
        let mut transcript = Transcript::default();
        let mut pushed = transcript.push_user("Why?");
        pushed.push_str(&transcript.push_thought(4, "Because."));
        pushed.push_str(&transcript.push_reply("So"));
        pushed.push_str(&transcript.push_thought(61, ""));
        pushed.push_str(&transcript.push_reply("it is."));
        pushed.push_str(&transcript.finish_reply());

        let expected = concat!(
            "> [!user]\n> Why?\n\n",
            "```granit-thought 4\nBecause.\n```\n\n",
            "So\n\n```granit-thought 61\n```\n\n",
            "it is.",
        );
        assert_eq!(transcript.source(), expected);
        assert_eq!(pushed, transcript.source());
        let starts: Vec<&str> = transcript
            .thoughts()
            .iter()
            .map(|&at| &transcript.source()[at..at + 18])
            .collect();
        assert_eq!(starts, ["```granit-thought ", "```granit-thought "]);

        let first = transcript.thoughts()[0];
        assert!(transcript.toggle_thought(first));
        assert!(transcript.is_thought_open(first));
        assert!(!transcript.toggle_thought(first));
        assert!(!transcript.is_thought_open(first));
        assert!(!transcript.toggle_thought(first + 1), "not a thought");

        transcript.toggle_thought(first);
        transcript.clear();
        assert!(transcript.thoughts().is_empty());
        assert!(!transcript.is_thought_open(first));
    }

    #[test]
    fn a_restored_transcript_finds_its_thoughts_and_links_again() {
        let mut transcript = Transcript::default();
        transcript.push_user("See [[a]]");
        transcript.push_thought(4, "Because [[not a link]].");
        transcript.push_reply("So [[b|the b]], ");
        transcript.push_thought(1, "");
        transcript.push_reply("and `[[code]]`.");
        transcript.finish_reply();
        let thoughts = transcript.thoughts().to_vec();

        let mut restored = Transcript::restored(transcript.source().to_string());
        assert_eq!(restored.source(), transcript.source());
        assert_eq!(restored.thoughts(), thoughts, "at the offsets they had");
        assert!(!restored.is_thought_open(thoughts[0]), "closed");
        assert!(restored.toggle_thought(thoughts[0]));
        assert_eq!(restored.take_targets(), ["a", "b"]);

        // It goes on growing like any transcript.
        let pushed = restored.push_user("More");
        assert_eq!(pushed, "\n\n> [!user]\n> More\n\n");
    }

    #[test]
    fn the_longest_backtick_run_is_counted() {
        assert_eq!(longest_backtick_run(""), 0);
        assert_eq!(longest_backtick_run("no ticks"), 0);
        assert_eq!(longest_backtick_run("a ` b ``` c ``"), 3);
    }

    #[test]
    fn inline_code_survives_backticks() {
        assert_eq!(inline_code("a"), "`a`");
        assert_eq!(inline_code("a`b"), "``a`b``");
        assert_eq!(inline_code("`x`"), "`` `x` ``");
    }
}
