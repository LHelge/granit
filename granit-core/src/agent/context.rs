//! Ask mode's automatic note context: the passages of the cave that match
//! the user's message, added to the request the model receives.
//!
//! [`PassageContext`] is a rig hook (rig's own `dynamic_context` would hand
//! the model each document as pretty-printed JSON and has no score
//! threshold). On every model call it searches the passage index with the
//! message's text and adds what [`context_documents`] keeps: at most
//! `rag.top_n` passages, at most [`CONTEXT_PASSAGES_PER_NOTE`] of one note,
//! each scoring at least `rag.min_score`, best first, and no more than
//! `rag.max_context_chars` characters in all (whole passages only). A
//! message that matches nothing gets no context at all.
//!
//! Each passage is one rig `Document` (which the model sees as
//! `<file id: …>` … `</file>`): its id is `<slug>:<line>`, its text a
//! header line naming the note as a wiki-link target, the headings the
//! passage lies under and its first body line (`read_note`'s `offset`),
//! then the passage as it was indexed:
//!
//! ```text
//! [[volvo]] > Service > Brakes (line 12)
//! The pads were replaced at 60 000 km.
//! ```
//!
//! Passages come from the index, which reads the notes on disk: an agent
//! edit still waiting for review is not in them.

use log::warn;
use rig_agent::agent::{
    AgentHook, CompletionCallAction, CompletionCallEvent, HookContext, StepEventKind,
};
use rig_agent::run::RequestPatch;
use rig_core::completion::Document;

use granit_types::RagConfig;

use super::vectordb::{CaveVectorIndex, PassageMatch};

/// At most this many passages of one note are added to a message, so one
/// long note cannot fill the context.
pub const CONTEXT_PASSAGES_PER_NOTE: usize = 2;

/// What Ask mode adds to a message, from the cave's [`RagConfig`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextLimits {
    /// The most passages.
    pub top_n: usize,
    /// The lowest score a passage needs.
    pub min_score: f64,
    /// The most characters of document text, headers included.
    pub max_chars: usize,
}

impl ContextLimits {
    /// The limits `rag` sets, each read within its range.
    pub fn from_config(rag: &RagConfig) -> Self {
        Self {
            top_n: rag.top_n,
            min_score: rag.min_score(),
            max_chars: rag.max_context_chars(),
        }
    }
}

/// The header line of a passage: `[[slug]] > Heading > Sub (line N)`.
pub fn passage_header(found: &PassageMatch) -> String {
    let mut header = format!("[[{}]]", found.slug);
    for heading in &found.heading_path {
        header.push_str(" > ");
        header.push_str(heading);
    }
    header.push_str(&format!(" (line {})", found.line));
    header
}

/// The documents Ask mode adds for `found` (best first): the passages that
/// score at least `limits.min_score`, at most `limits.top_n` of them and
/// [`CONTEXT_PASSAGES_PER_NOTE`] of one note, as long as their texts fit
/// in `limits.max_chars` together. A passage that does not fit in what is
/// left is skipped whole (never cut), and a smaller later one may still
/// fit.
pub fn context_documents(found: Vec<PassageMatch>, limits: ContextLimits) -> Vec<Document> {
    let mut documents = Vec::new();
    let mut per_note: std::collections::HashMap<String, usize> = Default::default();
    let mut left = limits.max_chars;
    for found in found {
        if documents.len() >= limits.top_n {
            break;
        }
        if found.score < limits.min_score {
            continue;
        }
        let taken = per_note.entry(found.slug.clone()).or_default();
        if *taken >= CONTEXT_PASSAGES_PER_NOTE {
            continue;
        }
        let text = format!("{}\n{}", passage_header(&found), found.text);
        let chars = text.chars().count();
        if chars > left {
            continue;
        }
        left -= chars;
        *taken += 1;
        documents.push(Document {
            id: format!("{}:{}", found.slug, found.line),
            text,
            additional_props: Default::default(),
        });
    }
    documents
}

/// The hook that adds the matching passages to every model call of an Ask
/// mode run (see the module docs).
pub(crate) struct PassageContext {
    index: CaveVectorIndex,
    limits: ContextLimits,
}

impl PassageContext {
    pub(crate) fn new(index: CaveVectorIndex, limits: ContextLimits) -> Self {
        Self { index, limits }
    }

    /// The documents for `query`, searched afresh on every model call (the
    /// hook lives as long as the agent, and the index changes as notes are
    /// saved or embedded). A search that fails adds nothing (the model can
    /// still answer, and search with its tools).
    async fn documents(&self, query: &str) -> Vec<Document> {
        let found = match self
            .index
            .search_passages(
                query,
                self.limits.top_n,
                CONTEXT_PASSAGES_PER_NOTE,
                Some(self.limits.min_score),
            )
            .await
        {
            Ok(found) => found,
            Err(err) => {
                warn!("Ask mode found no note context: {err}");
                return Vec::new();
            }
        };
        context_documents(found, self.limits)
    }
}

impl AgentHook for PassageContext {
    fn observes(&self, _kind: StepEventKind) -> bool {
        // The completion-call callback is always called.
        false
    }

    async fn on_completion_call(
        &self,
        _ctx: &HookContext,
        event: CompletionCallEvent<'_>,
    ) -> CompletionCallAction {
        // As rig's dynamic context: the prompt's text, else the latest
        // history message's (a tool loop's later calls).
        let query = event.prompt.rag_text().or_else(|| {
            event
                .history
                .iter()
                .rev()
                .find_map(|message| message.rag_text())
        });
        let Some(query) = query.filter(|query| !query.trim().is_empty()) else {
            return CompletionCallAction::continue_run();
        };
        let documents = self.documents(&query).await;
        if documents.is_empty() {
            return CompletionCallAction::continue_run();
        }
        CompletionCallAction::patch(RequestPatch::new().extra_context(documents))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use granit_types::{AgentConfig, AgentMode};

    use super::*;
    use crate::agent::{Agent, SharedCave};

    fn found(slug: &str, line: usize, text: &str, score: f64) -> PassageMatch {
        PassageMatch {
            slug: slug.into(),
            heading_path: vec!["Service".into(), "Brakes".into()],
            line,
            line_count: 3,
            text: text.into(),
            score,
        }
    }

    fn limits(top_n: usize, min_score: f64, max_chars: usize) -> ContextLimits {
        ContextLimits {
            top_n,
            min_score,
            max_chars,
        }
    }

    #[test]
    fn a_passage_is_headed_by_its_note_headings_and_line() {
        let documents = context_documents(
            vec![found("volvo", 12, "Pads replaced.", 0.6)],
            limits(5, 0.3, 6_000),
        );
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].id, "volvo:12");
        assert_eq!(
            documents[0].text,
            "[[volvo]] > Service > Brakes (line 12)\nPads replaced."
        );
        // As rig hands it to the model.
        assert_eq!(
            documents[0].to_string(),
            "<file id: volvo:12>\n[[volvo]] > Service > Brakes (line 12)\nPads replaced.\n</file>\n"
        );

        let mut intro = found("pasta", 1, "Boil it.", 0.5);
        intro.heading_path.clear();
        assert_eq!(passage_header(&intro), "[[pasta]] (line 1)");
    }

    #[test]
    fn passages_below_the_threshold_are_left_out() {
        let documents = context_documents(
            vec![
                found("a", 1, "one", 0.62),
                found("b", 1, "two", 0.30),
                found("c", 1, "three", 0.29),
            ],
            limits(5, 0.30, 6_000),
        );
        let ids: Vec<&str> = documents.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["a:1", "b:1"], "a score at the threshold is kept");

        assert!(
            context_documents(vec![found("c", 1, "three", 0.2)], limits(5, 0.3, 6_000)).is_empty()
        );
    }

    #[test]
    fn the_cap_skips_whole_passages_and_top_n_counts_passages() {
        let long = "x".repeat(400);
        let short = "short";
        let header = passage_header(&found("a", 1, "", 0.0)).chars().count() + 1;
        let documents = context_documents(
            vec![
                found("a", 1, &long, 0.9),
                found("b", 1, &long, 0.8),
                found("c", 1, short, 0.7),
            ],
            // Room for one long passage and the short one, not two long.
            limits(5, 0.3, header + 400 + header + short.len() + 10),
        );
        let ids: Vec<&str> = documents.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["a:1", "c:1"]);
        assert!(
            documents
                .iter()
                .all(|d| d.text.ends_with(&long) || d.text.ends_with(short)),
            "never cut mid-passage"
        );
        let total: usize = documents.iter().map(|d| d.text.chars().count()).sum();
        assert!(total <= header * 2 + 400 + short.len() + 10);

        let many: Vec<PassageMatch> = (0..8)
            .map(|i| found(&format!("n{i}"), 1, "t", 0.9))
            .collect();
        assert_eq!(context_documents(many, limits(5, 0.3, 6_000)).len(), 5);
    }

    #[test]
    fn at_most_two_passages_of_one_note_are_added() {
        let documents = context_documents(
            vec![
                found("a", 1, "one", 0.9),
                found("a", 8, "two", 0.8),
                found("a", 20, "three", 0.7),
                found("b", 1, "four", 0.6),
            ],
            limits(5, 0.3, 6_000),
        );
        let ids: Vec<&str> = documents.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["a:1", "a:8", "b:1"]);
    }

    #[test]
    fn the_limits_come_from_the_rag_config_within_their_ranges() {
        let rag = RagConfig {
            top_n: 3,
            min_score: 7.0,
            max_context_chars: 1,
            ..RagConfig::default()
        };
        assert_eq!(ContextLimits::from_config(&rag), limits(3, 1.0, 500));
        assert_eq!(
            ContextLimits::from_config(&RagConfig::default()),
            limits(5, 0.30, 6_000)
        );
    }

    // ── An Ask mode run, with the bundled model ─────────────────────────

    fn bundled_model_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../granit-app/resources/models/all-MiniLM-L6-v2-onnx")
    }

    /// A cave of three notes, its shared handle and its built index.
    async fn indexed_cave(dir: &Path) -> (SharedCave, CaveVectorIndex) {
        std::fs::create_dir_all(dir.join(".granit")).unwrap();
        std::fs::write(
            dir.join("volvo.md"),
            "# Volvo\n\nOur estate car.\n\n## Service\n\n### Brakes\n\nThe brake pads and discs \
             were replaced at the garage in March, because the brakes squealed when stopping.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("pasta.md"),
            "# Pasta\n\nBoil the spaghetti for nine minutes, then toss it with garlic, olive oil \
             and grated parmesan.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("meeting.md"),
            "# Team meeting\n\nWe agreed to move the release to next Thursday.\n",
        )
        .unwrap();
        let cave = crate::cave::Cave::open(dir.to_path_buf()).unwrap();
        let shared: SharedCave = Arc::new(parking_lot::Mutex::new(Some(cave)));
        let models = tempfile::tempdir().unwrap();
        let index = CaveVectorIndex::new(
            shared.clone(),
            "AllMiniLML6V2Q",
            models.path(),
            Some(&bundled_model_dir()),
        )
        .unwrap();
        index.rebuild().await.unwrap();
        (shared, index)
    }

    /// An Ask mode agent over `index` whose model answers `replies` times,
    /// and that model, which records the requests.
    fn ask_agent(
        cave: SharedCave,
        index: CaveVectorIndex,
        replies: usize,
    ) -> (Agent, rig_agent::test_utils::MockCompletionModel) {
        use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

        let model = MockCompletionModel::from_stream_turns((0..replies).map(|_| {
            vec![
                MockStreamEvent::text("Answer."),
                MockStreamEvent::final_response_with_default_usage(),
            ]
        }));
        let config = AgentConfig {
            mode: AgentMode::Ask,
            ..AgentConfig::default()
        };
        let context = super::super::ask_context(&config, Some(index));
        assert!(context.is_some(), "Ask mode adds note context");
        let inner = super::super::configure_agent(
            model.clone().into(),
            crate::agent::tools::build_toolset(cave.clone(), &config, None),
            None,
            "You are a test.",
            context,
            super::super::generation_options(config.reasoning, true),
            None,
        );
        (Agent::with_inner(inner, cave, &config, None), model)
    }

    /// Send `message` to `agent` and let the reply finish.
    async fn ask(agent: &Agent, message: &str) {
        agent
            .stream_with_history(message, Vec::new())
            .await
            .unwrap()
            .collect_with(|_| {}, |_| {})
            .await
            .unwrap();
    }

    /// The documents the model received for `message` in an Ask mode run.
    async fn sent_for(
        cave: SharedCave,
        index: CaveVectorIndex,
        message: &str,
    ) -> Vec<(String, String)> {
        let (agent, model) = ask_agent(cave, index, 1);
        ask(&agent, message).await;
        rig_core::test_utils::sent_documents(&model.requests()[0])
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_repeated_question_sees_the_note_as_it_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let (cave, index) = indexed_cave(dir.path()).await;
        let (agent, model) = ask_agent(cave, index.clone(), 2);
        let question = "when were the brake pads on the car replaced";

        ask(&agent, question).await;
        std::fs::write(
            dir.path().join("volvo.md"),
            "# Volvo\n\nOur estate car.\n\n## Service\n\n### Brakes\n\nThe brake pads were \
             replaced again in October, at the dealer this time.\n",
        )
        .unwrap();
        index.update_note("volvo").await;
        ask(&agent, question).await;

        let requests = model.requests();
        let first = rig_core::test_utils::sent_documents(&requests[0]);
        let second = rig_core::test_utils::sent_documents(&requests[1]);
        assert!(first[0].1.contains("in March"), "{first:?}");
        let (id, text) = second.first().expect("a passage is added");
        assert_eq!(id, "volvo:1");
        assert!(
            text.contains("again in October") && !text.contains("in March"),
            "the same agent searches again: {second:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ask_mode_adds_the_matching_passage_and_nothing_for_an_unrelated_message() {
        let dir = tempfile::tempdir().unwrap();
        let (cave, index) = indexed_cave(dir.path()).await;

        let sent = sent_for(
            cave.clone(),
            index.clone(),
            "when were the brake pads on the car replaced",
        )
        .await;
        let (id, text) = sent.first().expect("a passage is added");
        // The note is short enough to be one passage.
        assert_eq!(id, "volvo:1", "{sent:?}");
        assert!(
            text.starts_with("[[volvo]] > Volvo (line 1)\n# Volvo\n"),
            "{text}"
        );
        assert!(text.contains("brake pads and discs"));
        assert!(
            sent.iter().all(|(id, _)| !id.starts_with("pasta:")),
            "an unrelated note stays out: {sent:?}"
        );

        let sent = sent_for(
            cave,
            index.clone(),
            "quantum chromodynamics lattice simulation",
        )
        .await;
        assert!(sent.is_empty(), "no note context: {sent:?}");

        // Agent mode adds none, index or not; nor does Ask mode without one.
        let agent_mode = AgentConfig::default();
        assert_eq!(agent_mode.mode, AgentMode::Agent);
        assert!(super::super::ask_context(&agent_mode, Some(index)).is_none());
        let ask = AgentConfig {
            mode: AgentMode::Ask,
            ..AgentConfig::default()
        };
        assert!(super::super::ask_context(&ask, None).is_none());
    }
}
