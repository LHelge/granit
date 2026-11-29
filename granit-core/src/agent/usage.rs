//! What a conversation costs in tokens: the counts of each finished run,
//! their sum over the conversation, and how full the model's context is.
//!
//! The counts are rig's ([`rig_core::completion::Usage`]), each `None` when
//! the provider did not report it (Ollama and many OpenAI-compatible servers
//! report nothing while they stream). rig counts the cached part of the
//! input inside the input tokens, never beside them, so the context size is
//! the input tokens alone.
//!
//! The chat's meter draws [`ConversationUsage`]: hidden until a reply has
//! reported its input tokens, then the share of the model's context window
//! the last request filled ([`ConversationUsage::percent`], in the warning
//! colour from [`WARNING_PERCENT`]) or, with an unknown window, the token
//! count ([`ConversationUsage::label`]), and a breakdown as its tooltip
//! ([`ConversationUsage::tooltip`]). The types are serde types, so a saved
//! conversation can keep them.

use serde::{Deserialize, Serialize};

/// From this share of the context window on, the meter warns.
pub const WARNING_PERCENT: u32 = 80;

/// Token counts as a provider reported them; `None` when it did not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCounts {
    /// Every input token, the cached ones included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    /// The part of `input` read from the provider's prompt cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<u64>,
    /// Every output token, the reasoning included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    /// The part of `output` spent on reasoning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
}

impl TokenCounts {
    /// Whether any count was reported.
    pub fn is_reported(&self) -> bool {
        *self != Self::default()
    }

    /// Each count summed with `other`'s; a count neither reported stays
    /// `None`, one that only one side reported is that side's.
    pub fn plus(self, other: Self) -> Self {
        let sum = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
        };
        Self {
            input: sum(self.input, other.input),
            cached: sum(self.cached, other.cached),
            output: sum(self.output, other.output),
            reasoning: sum(self.reasoning, other.reasoning),
        }
    }
}

impl From<&rig_core::completion::Usage> for TokenCounts {
    fn from(usage: &rig_core::completion::Usage) -> Self {
        Self {
            input: usage.input_tokens,
            cached: usage.cached_input_tokens,
            output: usage.output_tokens,
            reasoning: usage.reasoning_tokens,
        }
    }
}

/// What one finished run used, as [`super::FinishedTurn`] carries it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnUsage {
    /// The run's counts, summed over its model calls.
    #[serde(default)]
    pub tokens: TokenCounts,
    /// The input tokens of the run's last model call: how much of the
    /// context the conversation fills now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    /// The model's context window from rig's catalog, `None` for a model it
    /// does not list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// rig's estimate of the run's price in USD, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

impl TurnUsage {
    /// The usage of a finished rig run: its summed usage, the input tokens
    /// of its last model call, and `context_window`.
    pub fn of_run(
        response: &rig_agent::agent::PromptResponse,
        context_window: Option<u64>,
    ) -> Self {
        Self {
            tokens: TokenCounts::from(&response.usage),
            context: response
                .completion_calls
                .last()
                .and_then(|call| call.usage.input_tokens),
            context_window,
            cost: response.usage.cost.map(|cost| cost.total),
        }
    }
}

/// A conversation's usage so far: what the chat's meter shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConversationUsage {
    /// Every recorded turn's counts, summed.
    #[serde(default)]
    pub tokens: TokenCounts,
    /// The context the last turn that reported it filled, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    /// The model's context window, `None` when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The summed price in USD, while every recorded turn had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// The number of turns recorded.
    #[serde(default)]
    pub turns: u32,
    /// The agent generation (`CoreState::agent_generation`) whose history
    /// these totals describe; `None` before the first turn. Session-only,
    /// so never saved.
    #[serde(skip)]
    pub generation: Option<u64>,
}

impl ConversationUsage {
    /// A turn was recorded in the history of the agent of `generation`,
    /// with `usage` when its run finished (`None` for a stopped reply).
    /// When that is not the agent these totals belong to, its history
    /// started over (a reset agent keeps none), so the totals start again
    /// from this turn; then the turn's usage is added ([`Self::record`]).
    pub fn record_for(&mut self, generation: u64, usage: Option<&TurnUsage>) {
        if self.generation != Some(generation) {
            *self = Self {
                generation: Some(generation),
                ..Self::default()
            };
        }
        if let Some(usage) = usage {
            self.record(usage);
        }
    }

    /// Add a finished turn. A turn that reported nothing (no counts and no
    /// context) changes nothing, so the meter stays as it was rather than
    /// showing zero.
    pub fn record(&mut self, turn: &TurnUsage) {
        if !turn.tokens.is_reported() && turn.context.is_none() {
            return;
        }
        self.cost = match (self.turns, self.cost, turn.cost) {
            (0, _, cost) => cost,
            (_, Some(sum), Some(cost)) => Some(sum + cost),
            _ => None,
        };
        self.tokens = self.tokens.plus(turn.tokens);
        self.context = turn.context.or(self.context);
        self.context_window = turn.context_window;
        self.turns += 1;
    }

    /// Whether the meter shows: once a turn reported its context.
    pub fn is_shown(&self) -> bool {
        self.context.is_some()
    }

    /// The share of the context window the conversation fills, in whole
    /// percent; `None` without a context or a known window.
    pub fn percent(&self) -> Option<u32> {
        context_percent(self.context?, self.context_window?)
    }

    /// Whether the meter warns: [`WARNING_PERCENT`] or more of the window.
    pub fn near_limit(&self) -> bool {
        self.percent().is_some_and(is_near_limit)
    }

    /// The meter's text: "42%" with a known window, else the context in
    /// tokens ("18.4k"); `None` while it is hidden.
    pub fn label(&self) -> Option<String> {
        let context = self.context?;
        Some(match self.percent() {
            Some(percent) => format!("{percent}%"),
            None => format_tokens(context),
        })
    }

    /// The meter's tooltip, one entry per line: the context ("Context: 84.2k
    /// of 200k tokens"), the conversation's counts ("This conversation:
    /// 120k in (64.0k cached) · 3.1k out · 1.2k reasoning", each part
    /// only when reported), and the price ("About $0.42") when rig has one.
    pub fn tooltip(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(context) = self.context {
            lines.push(match self.context_window {
                Some(window) => format!(
                    "Context: {} of {} tokens",
                    format_tokens(context),
                    format_tokens(window)
                ),
                None => format!("Context: {} tokens", format_tokens(context)),
            });
        }
        let mut parts = Vec::new();
        if let Some(input) = self.tokens.input {
            let mut part = format!("{} in", format_tokens(input));
            if let Some(cached) = self.tokens.cached {
                part.push_str(&format!(" ({} cached)", format_tokens(cached)));
            }
            parts.push(part);
        }
        if let Some(output) = self.tokens.output {
            parts.push(format!("{} out", format_tokens(output)));
        }
        if let Some(reasoning) = self.tokens.reasoning {
            parts.push(format!("{} reasoning", format_tokens(reasoning)));
        }
        if !parts.is_empty() {
            lines.push(format!("This conversation: {}", parts.join(" · ")));
        }
        if let Some(cost) = self.cost {
            lines.push(format_cost(cost));
        }
        lines
    }
}

/// `context` as a whole-number share of `window`, rounded; `None` for an
/// empty window. It can exceed 100 when the catalog's window is too small.
pub fn context_percent(context: u64, window: u64) -> Option<u32> {
    if window == 0 {
        return None;
    }
    let percent = (u128::from(context) * 100 + u128::from(window) / 2) / u128::from(window);
    Some(u32::try_from(percent).unwrap_or(u32::MAX))
}

/// Whether `percent` of the context is enough to warn.
pub fn is_near_limit(percent: u32) -> bool {
    percent >= WARNING_PERCENT
}

/// A token count for the meter: "842", "18.4k" (one decimal below 100k),
/// "184k", "1.2M" (from a million).
pub fn format_tokens(tokens: u64) -> String {
    if tokens < 1_000 {
        return tokens.to_string();
    }
    // Rounded first, so a count just under a boundary takes the next form
    // ("100k", not "100.0k"; "1.0M", not "1000k").
    let tenths_of_k = (tokens + 50) / 100;
    if tenths_of_k < 1_000 {
        return format!("{}.{}k", tenths_of_k / 10, tenths_of_k % 10);
    }
    let k = (tokens + 500) / 1_000;
    if k < 1_000 {
        return format!("{k}k");
    }
    let tenths_of_m = (tokens + 50_000) / 100_000;
    format!("{}.{}M", tenths_of_m / 10, tenths_of_m % 10)
}

/// A price for the tooltip: "About $0.42", or "Less than $0.01" for a
/// price that rounds to nothing but is not free.
pub fn format_cost(cost: f64) -> String {
    if cost > 0.0 && cost < 0.005 {
        "Less than $0.01".to_string()
    } else {
        format!("About ${cost:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(input: u64, cached: u64, output: u64, reasoning: u64) -> TokenCounts {
        TokenCounts {
            input: Some(input),
            cached: Some(cached),
            output: Some(output),
            reasoning: Some(reasoning),
        }
    }

    #[test]
    fn tokens_are_written_short() {
        for (tokens, expected) in [
            (0, "0"),
            (842, "842"),
            (999, "999"),
            (1_000, "1.0k"),
            (18_400, "18.4k"),
            (18_449, "18.4k"),
            (64_000, "64.0k"),
            (99_949, "99.9k"),
            (99_950, "100k"),
            (184_300, "184k"),
            (200_000, "200k"),
            (999_499, "999k"),
            (999_500, "1.0M"),
            (1_000_000, "1.0M"),
            (1_250_000, "1.3M"),
            (2_000_000, "2.0M"),
        ] {
            assert_eq!(format_tokens(tokens), expected, "{tokens}");
        }
    }

    #[test]
    fn the_percentage_rounds_and_warns_from_eighty() {
        assert_eq!(context_percent(84_200, 200_000), Some(42));
        assert_eq!(context_percent(0, 200_000), Some(0));
        assert_eq!(context_percent(1, 200_000), Some(0));
        assert_eq!(
            context_percent(159_000, 200_000),
            Some(80),
            "79.5 rounds up"
        );
        assert_eq!(context_percent(158_999, 200_000), Some(79));
        assert_eq!(context_percent(210_000, 200_000), Some(105));
        assert_eq!(context_percent(10, 0), None);

        assert!(!is_near_limit(79));
        assert!(is_near_limit(80));
        assert!(is_near_limit(105));
    }

    #[test]
    fn a_two_turn_conversation_sums_its_counts_and_keeps_the_last_context() {
        let mut usage = ConversationUsage::default();
        assert!(!usage.is_shown());
        assert_eq!(usage.label(), None);
        assert!(usage.tooltip().is_empty());

        usage.record(&TurnUsage {
            tokens: counts(40_000, 0, 1_000, 400),
            context: Some(30_000),
            context_window: Some(200_000),
            cost: Some(0.12),
        });
        usage.record(&TurnUsage {
            tokens: counts(80_300, 64_000, 2_100, 800),
            context: Some(84_200),
            context_window: Some(200_000),
            cost: Some(0.30),
        });

        assert_eq!(usage.turns, 2);
        assert_eq!(usage.tokens, counts(120_300, 64_000, 3_100, 1_200));
        assert_eq!(usage.context, Some(84_200));
        assert_eq!(usage.percent(), Some(42));
        assert!(!usage.near_limit());
        assert_eq!(usage.label().as_deref(), Some("42%"));
        assert_eq!(
            usage.tooltip(),
            [
                "Context: 84.2k of 200k tokens",
                // No decimal from 100k on.
                "This conversation: 120k in (64.0k cached) · 3.1k out · 1.2k reasoning",
                "About $0.42",
            ]
        );
    }

    #[test]
    fn missing_counters_are_left_out() {
        let mut usage = ConversationUsage::default();
        // A provider that reports nothing (Ollama's streams): still hidden.
        usage.record(&TurnUsage::default());
        assert!(!usage.is_shown());
        assert_eq!(usage.turns, 0);

        // Input and output only, an unknown window and no price.
        usage.record(&TurnUsage {
            tokens: TokenCounts {
                input: Some(18_400),
                output: Some(300),
                ..TokenCounts::default()
            },
            context: Some(18_400),
            context_window: None,
            cost: None,
        });
        assert!(usage.is_shown());
        assert_eq!(usage.percent(), None);
        assert!(!usage.near_limit());
        assert_eq!(usage.label().as_deref(), Some("18.4k"));
        assert_eq!(
            usage.tooltip(),
            [
                "Context: 18.4k tokens",
                "This conversation: 18.4k in · 300 out"
            ]
        );

        // A later turn with a price does not make the sum known.
        usage.record(&TurnUsage {
            tokens: TokenCounts {
                input: Some(20_000),
                ..TokenCounts::default()
            },
            context: None,
            context_window: None,
            cost: Some(0.5),
        });
        assert_eq!(usage.cost, None);
        assert_eq!(usage.context, Some(18_400), "the last known context stays");
        assert_eq!(usage.tokens.input, Some(38_400));
        assert_eq!(usage.tokens.output, Some(300));
        assert_eq!(usage.tokens.cached, None);
    }

    #[test]
    fn the_totals_start_again_with_another_agents_history() {
        let turn = TurnUsage {
            tokens: counts(1_000, 0, 100, 0),
            context: Some(1_000),
            context_window: Some(10_000),
            cost: Some(0.1),
        };
        let mut usage = ConversationUsage::default();
        usage.record_for(3, Some(&turn));
        usage.record_for(3, Some(&turn));
        assert_eq!(usage.turns, 2);
        assert_eq!(usage.tokens.input, Some(2_000));

        // The agent was reset (generation 4): only its turns count.
        usage.record_for(4, Some(&turn));
        assert_eq!(usage.turns, 1);
        assert_eq!(usage.tokens.input, Some(1_000));
        assert_eq!(usage.generation, Some(4));

        // A stopped reply of a reset agent empties the totals: the history
        // they described is gone.
        usage.record_for(5, None);
        assert!(!usage.is_shown());
        assert_eq!(usage.turns, 0);
        // One of the same agent keeps them.
        usage.record_for(5, Some(&turn));
        usage.record_for(5, None);
        assert_eq!(usage.turns, 1);
    }

    #[test]
    fn the_meter_warns_near_the_window() {
        let mut usage = ConversationUsage::default();
        usage.record(&TurnUsage {
            tokens: counts(170_000, 0, 10, 0),
            context: Some(170_000),
            context_window: Some(200_000),
            cost: None,
        });
        assert_eq!(usage.label().as_deref(), Some("85%"));
        assert!(usage.near_limit());
    }

    #[test]
    fn prices_round_to_cents() {
        assert_eq!(format_cost(0.4249), "About $0.42");
        assert_eq!(format_cost(12.0), "About $12.00");
        assert_eq!(format_cost(0.004), "Less than $0.01");
        assert_eq!(format_cost(0.0), "About $0.00");
    }

    #[test]
    fn the_usage_survives_a_serde_round_trip() {
        let mut usage = ConversationUsage::default();
        usage.record(&TurnUsage {
            tokens: counts(1, 2, 3, 4),
            context: Some(1),
            context_window: Some(10),
            cost: Some(0.25),
        });
        let json = serde_json::to_string(&usage).unwrap();
        let back: ConversationUsage = serde_json::from_str(&json).unwrap();
        assert_eq!(back, usage);
        // An empty object reads as no usage.
        let empty: ConversationUsage = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, ConversationUsage::default());
    }
}
