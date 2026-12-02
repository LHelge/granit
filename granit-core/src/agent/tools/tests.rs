//! A failed tool call tells the model why it failed ([`super::model_error`]).

use super::*;
use crate::agent::Message;
use crate::cave::{Cave, CaveError};
use futures::StreamExt;
use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};
use rig_core::message::{ToolResult, ToolResultContent, UserContent};
use rig_core::tool::{Tool, ToolContext};
use serde_json::json;

fn cave_with(files: &[(&str, &str)]) -> (tempfile::TempDir, SharedCave) {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let cave: SharedCave = std::sync::Arc::new(parking_lot::Mutex::new(Some(
        Cave::open(dir.path().to_path_buf()).unwrap(),
    )));
    (dir, cave)
}

fn text_of(result: &ToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|part| match part {
            ToolResultContent::Text(text) => Some(text.text.as_str()),
            _ => None,
        })
        .collect()
}

/// Runs one call of `tool` with `args` the way the chat does: a (mock)
/// model asks for it in a streamed multi-turn run over [`build_toolset`],
/// rig dispatches it, and the model's next request carries its result.
/// Returns the result the stream reported and the one the model was sent.
async fn run_call(
    cave: SharedCave,
    tool: &str,
    args: serde_json::Value,
) -> (ToolResult, ToolResult) {
    run_call_with(cave, &AgentConfig::default(), None, tool, args).await
}

/// [`run_call`] over the toolset of `config` and `index`.
async fn run_call_with(
    cave: SharedCave,
    config: &AgentConfig,
    index: Option<&CaveVectorIndex>,
    tool: &str,
    args: serde_json::Value,
) -> (ToolResult, ToolResult) {
    let model = MockCompletionModel::from_stream_turns([
        vec![
            MockStreamEvent::tool_call("t1", tool, args),
            MockStreamEvent::final_response_with_default_usage(),
        ],
        vec![
            MockStreamEvent::text("Understood."),
            MockStreamEvent::final_response_with_default_usage(),
        ],
    ]);
    let agent = rig_agent::AgentBuilder::new(model.clone())
        .tool_server_handle(build_toolset(cave, config, index).run())
        .build();
    let mut stream = agent.prompt("go").max_turns(3).stream();
    let mut streamed = None;
    while let Some(item) = stream.next().await {
        if let rig_agent::agent::MultiTurnStreamItem::ToolResult { tool_result } = item.unwrap() {
            streamed = Some(tool_result);
        }
    }
    let streamed = streamed.expect("the stream reports the tool result");

    let requests = model.requests();
    let sent = requests
        .last()
        .unwrap()
        .chat_history
        .iter()
        .find_map(|message| match &**message {
            Message::User { content } => content.iter().find_map(|part| match part {
                UserContent::ToolResult(result) => Some(result.clone()),
                _ => None,
            }),
            _ => None,
        })
        .expect("the model is sent the tool result");
    (streamed, sent)
}

/// Both results are errors, and the model reads `message`.
fn assert_model_told(streamed: &ToolResult, sent: &ToolResult, message: &str) {
    assert!(streamed.is_error, "{streamed:?}");
    assert!(sent.is_error, "{sent:?}");
    assert_eq!(text_of(sent), message);
    assert_eq!(text_of(streamed), message);
}

#[tokio::test]
async fn an_unknown_slug_reaches_the_model() {
    let (_dir, cave) = cave_with(&[("present.md", "Here.\n")]);
    let (streamed, sent) = run_call(cave, "read_note", json!({ "slug": "missing" })).await;
    assert_model_told(&streamed, &sent, "Note not found: missing");
}

#[tokio::test]
async fn edit_note_tells_the_model_its_old_text_was_not_found() {
    let (_dir, cave) = cave_with(&[("plan.md", "Buy milk.\n")]);
    let (streamed, sent) = run_call(
        cave.clone(),
        "edit_note",
        json!({ "slug": "plan", "old_text": "Buy bread.", "new_text": "Buy eggs." }),
    )
    .await;
    assert_model_told(&streamed, &sent, &CaveError::EditNotFound.to_string());
    assert!(cave
        .lock()
        .as_ref()
        .unwrap()
        .pending_edits()
        .lock()
        .is_empty());
}

#[tokio::test]
async fn toggle_todo_on_a_staged_note_points_the_model_at_edit_note() {
    let (_dir, cave) = cave_with(&[("list.md", "- [ ] one\n")]);
    with_shared_cave(&cave, |cave| {
        cave.stage_note_body("list", "- [ ] one\n- [ ] two\n")
    })
    .unwrap();
    let (streamed, sent) =
        run_call(cave, "toggle_todo", json!({ "slug": "list", "line": 1 })).await;
    let message = CaveError::TodoInStagedNote("list".to_string()).to_string();
    assert!(message.contains("edit_note"), "{message}");
    assert_model_told(&streamed, &sent, &message);
}

#[tokio::test]
async fn update_note_with_nothing_to_change_tells_the_model_what_it_takes() {
    let (dir, cave) = cave_with(&[("plan.md", "Buy milk.\n")]);
    let (streamed, sent) = run_call(cave, "update_note", json!({ "slug": "plan" })).await;
    let message = text_of(&sent);
    for field in ["content", "tags", "favorite", "icon", "presentation"] {
        assert!(message.contains(field), "{message}");
    }
    assert_model_told(&streamed, &sent, &message);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("plan.md")).unwrap(),
        "Buy milk.\n"
    );
}

/// What `map_error` of `tool` gives the model for `error`.
fn feedback<T: Tool>(tool: &T, error: T::Error) -> (&'static str, String) {
    let error = tool.map_error(error);
    (
        T::NAME,
        error.model_feedback().unwrap_or_default().to_string(),
    )
}

#[test]
fn every_tool_hands_its_error_message_to_the_model() {
    let (_dir, cave) = cave_with(&[]);
    let c = || cave.clone();
    let i = IndexUpdates::default;
    let error = || CaveError::NotFound("x".to_string());
    let expected = error().to_string();
    let mut seen = vec![
        feedback(&ReadNoteTool { cave: c() }, error()),
        feedback(&ListNotesTool { cave: c() }, error()),
        feedback(
            &CreateNoteTool {
                cave: c(),
                index: i(),
            },
            error(),
        ),
        feedback(
            &UpdateNoteTool {
                cave: c(),
                review: crate::cave::ReviewPolicy::new(true, None),
                index: i(),
            },
            error(),
        ),
        feedback(
            &EditNoteTool {
                cave: c(),
                review: crate::cave::ReviewPolicy::new(true, None),
                index: i(),
            },
            error(),
        ),
        feedback(
            &AppendNoteTool {
                cave: c(),
                review: crate::cave::ReviewPolicy::new(true, None),
                index: i(),
            },
            error(),
        ),
        feedback(
            &DeleteNoteTool {
                cave: c(),
                index: i(),
            },
            error(),
        ),
        feedback(
            &MoveNoteTool {
                cave: c(),
                index: i(),
            },
            error(),
        ),
        feedback(&CreateFolderTool { cave: c() }, error()),
        feedback(&MoveFolderTool { cave: c() }, error()),
        feedback(
            &DeleteFolderTool {
                cave: c(),
                index: i(),
            },
            error(),
        ),
        feedback(
            &OpenDailyNoteTool {
                cave: c(),
                index: i(),
            },
            error(),
        ),
        feedback(&ListFoldersTool { cave: c() }, error()),
        feedback(&SearchContentTool { cave: c() }, error()),
        feedback(&ListTemplatesTool { cave: c() }, error()),
        feedback(&ListTagsTool { cave: c() }, error()),
        feedback(&ListBrokenLinksTool { cave: c() }, error()),
        feedback(&ListTodosTool { cave: c() }, error()),
        feedback(
            &ToggleTodoTool {
                cave: c(),
                index: i(),
            },
            error(),
        ),
        feedback(&UseSkillTool { cave: c() }, error()),
        feedback(&ReadAgentDocTool { cave: c() }, error()),
        feedback(&WriteAgentDocTool { cave: c() }, error()),
    ];
    for (name, message) in &seen {
        assert_eq!(message, &expected, "{name}");
    }

    let web_fetch = WebFetchTool::new(&Default::default()).unwrap();
    let (name, message) = feedback(
        &web_fetch,
        web::WebError::Status(reqwest::StatusCode::NOT_FOUND),
    );
    assert_eq!(message, "The server returned status 404 Not Found");
    seen.push((name, message));
    let web_search = WebSearchTool::new(&Default::default()).unwrap();
    let (name, message) = feedback(&web_search, web::WebError::TooLarge { bytes: 600_000 });
    assert_eq!(
        message,
        "Response body too large (600000 bytes, max 524288)"
    );
    seen.push((name, message));

    // `semantic_search` needs an embedding model to be built; it overrides
    // `map_error` like the rest.
    let mut names: Vec<&str> = seen.iter().map(|(name, _)| *name).collect();
    names.push("semantic_search");
    for meta in TOOL_CATALOGUE {
        assert!(names.contains(&meta.name), "{} is not checked", meta.name);
    }
}

#[test]
fn the_merged_tools_are_gone_from_the_catalogue() {
    let names: Vec<String> = tool_info_list().into_iter().map(|t| t.name).collect();
    assert_eq!(names.len(), 25, "{names:?}");
    for removed in ["search_notes", "rename_note", "rename_folder"] {
        assert!(!names.iter().any(|n| n == removed), "{removed} is listed");
        assert!(!MUTATING_TOOLS.contains(&removed), "{removed} is mutating");
    }
    for kept in ["list_notes", "move_note", "move_folder", "list_tags"] {
        assert!(names.iter().any(|n| n == kept), "{kept} is missing");
    }
}

#[test]
fn a_removed_tool_name_in_disabled_tools_disables_nothing() {
    let all = enabled_tool_names(&AgentConfig::default(), true);
    let config = AgentConfig {
        disabled_tools: vec![
            "search_notes".to_string(),
            "rename_note".to_string(),
            "rename_folder".to_string(),
        ],
        ..AgentConfig::default()
    };
    assert_eq!(enabled_tool_names(&config, true), all);
    for name in ["list_notes", "move_note", "move_folder"] {
        assert!(all.iter().any(|n| n == name), "{name}");
    }
}

#[test]
fn web_search_is_brave_with_a_key_else_the_providers_own_else_none() {
    use granit_types::{ProviderConfig, ProviderEntry};

    let key = granit_types::Secret::from("k".to_string());
    let providers = [
        (ProviderConfig::Ollama { base_url: None }, false),
        (
            ProviderConfig::Anthropic {
                api_key: key.clone(),
            },
            true,
        ),
        (
            ProviderConfig::OpenAi {
                api_key: key.clone(),
            },
            true,
        ),
        (
            ProviderConfig::Gemini {
                api_key: key.clone(),
            },
            false,
        ),
        (
            ProviderConfig::Mistral {
                api_key: key.clone(),
            },
            false,
        ),
        (
            ProviderConfig::OpenRouter {
                api_key: key.clone(),
            },
            false,
        ),
        (
            ProviderConfig::OpenAiCompatible {
                api_key: key.clone(),
                base_url: "http://localhost:1234/v1".into(),
            },
            false,
        ),
    ];
    assert_eq!(providers.len(), ProviderConfig::TYPES.len());
    let modes = [AgentMode::Agent, AgentMode::Ask];
    for (provider, searches) in providers {
        for brave_key in [None, Some(""), Some("  "), Some("BSA-key")] {
            for provider_search in [false, true] {
                for disabled in [false, true] {
                    for mode in modes {
                        let mut config = AgentConfig {
                            providers: vec![ProviderEntry {
                                name: None,
                                provider: provider.clone(),
                            }],
                            selected_provider: 0,
                            mode,
                            ..AgentConfig::default()
                        };
                        let web_search = &mut config.tool_config.web_search;
                        web_search.api_key =
                            brave_key.map(|key| granit_types::Secret::from(key.to_string()));
                        web_search.provider_search = provider_search;
                        if disabled {
                            config.disabled_tools.push("web_search".into());
                        }
                        let has_key = brave_key.is_some_and(|key| !key.trim().is_empty());
                        let backend = match (has_key, provider_search && searches) {
                            (true, _) => Some(WebSearchSource::Brave),
                            (false, true) => Some(WebSearchSource::Provider),
                            (false, false) => None,
                        };
                        let case = format!(
                            "{provider:?} key={brave_key:?} provider_search={provider_search} \
                             disabled={disabled}"
                        );
                        assert_eq!(web_search_backend(&config), backend, "{case}");
                        assert_eq!(selected_provider_searches(&config), searches, "{case}");
                        let source = backend.filter(|_| !disabled);
                        assert_eq!(web_search_source(&config), source, "{case}");
                        // The prompt lists web_search whichever search backs it.
                        let listed = enabled_tool_names(&config, false)
                            .iter()
                            .any(|name| name == "web_search");
                        assert_eq!(listed, source.is_some(), "{case}");
                    }
                }
            }
        }
    }

    // A selected provider out of range has no search of its own.
    let config = AgentConfig {
        selected_provider: 9,
        ..AgentConfig::default()
    };
    assert_eq!(web_search_backend(&config), None);
}

/// The names of the tools [`build_toolset`] registers for `config`.
async fn registered_names(config: &AgentConfig) -> Vec<String> {
    let (_dir, cave) = cave_with(&[]);
    registered_with(cave, config, None).await
}

/// The names of the tools [`build_toolset`] registers for `config` and
/// `index`, sorted.
async fn registered_with(
    cave: SharedCave,
    config: &AgentConfig,
    index: Option<&CaveVectorIndex>,
) -> Vec<String> {
    let mut names: Vec<String> = build_toolset(cave, config, index)
        .run()
        .tool_defs(None)
        .await
        .unwrap()
        .into_iter()
        .map(|def| def.name.to_string())
        .collect();
    names.sort();
    names
}

/// The tools the system prompt lists for `config`, sorted, less a
/// `web_search` the provider runs itself (no tool of Granit's).
fn listed_and_run_here(config: &AgentConfig, has_index: bool) -> Vec<String> {
    let provider_searches = web_search_source(config) == Some(WebSearchSource::Provider);
    let mut names: Vec<String> = enabled_tool_names(config, has_index)
        .into_iter()
        .filter(|name| !(provider_searches && name == "web_search"))
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_toolset_registers_exactly_the_tools_the_prompt_lists() {
    use granit_types::{ProviderConfig, ProviderEntry};

    let brave = |mut config: AgentConfig| {
        config.tool_config.web_search.api_key = Some("BSA-key".to_string().into());
        config
    };
    let ask = AgentConfig {
        mode: AgentMode::Ask,
        ..AgentConfig::default()
    };
    let disabled = AgentConfig {
        disabled_tools: ["read_note", "edit_note", "web_fetch", "list_tags"]
            .map(String::from)
            .to_vec(),
        ..AgentConfig::default()
    };
    let mut provider_search = AgentConfig {
        providers: vec![ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: "k".to_string().into(),
            },
        }],
        selected_provider: 0,
        ..AgentConfig::default()
    };
    provider_search.tool_config.web_search.provider_search = true;
    let configs = [
        ("default", AgentConfig::default()),
        ("brave", brave(AgentConfig::default())),
        ("ask", ask.clone()),
        ("ask with brave", brave(ask)),
        ("disabled tools", disabled.clone()),
        ("disabled tools with brave", brave(disabled)),
        ("provider search", provider_search),
    ];
    for (case, config) in configs {
        let (_dir, cave) = cave_with(&[]);
        let registered = registered_with(cave, &config, None).await;
        assert_eq!(registered, listed_and_run_here(&config, false), "{case}");
        assert!(!registered.iter().any(|n| n == "semantic_search"), "{case}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn with_an_index_the_toolset_registers_every_listed_tool_semantic_search_too() {
    let (_dir, cave) = cave_with(&[("a.md", "Text.\n")]);
    let index = built_index(cave.clone(), std::time::Duration::from_secs(30)).await;
    let mut config = AgentConfig::default();
    config.tool_config.web_search.api_key = Some("BSA-key".to_string().into());

    let registered = registered_with(cave.clone(), &config, Some(&index)).await;
    assert_eq!(registered, listed_and_run_here(&config, true));
    let mut catalogue: Vec<String> = tool_info_list().into_iter().map(|t| t.name).collect();
    catalogue.sort();
    assert_eq!(registered, catalogue, "every catalogued tool has a tool");

    config.disabled_tools.push("semantic_search".into());
    let registered = registered_with(cave, &config, Some(&index)).await;
    assert_eq!(registered, listed_and_run_here(&config, true));
    assert!(!registered.iter().any(|n| n == "semantic_search"));
}

#[tokio::test]
async fn the_brave_tool_is_registered_only_when_brave_is_the_search() {
    use granit_types::{ProviderConfig, ProviderEntry};

    let names = registered_names;
    let mut config = AgentConfig {
        providers: vec![ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: "k".to_string().into(),
            },
        }],
        selected_provider: 0,
        ..AgentConfig::default()
    };
    config.tool_config.web_search.provider_search = true;
    // The provider searches: Granit runs no tool of that name.
    assert!(!names(&config).await.iter().any(|n| n == "web_search"));
    config.tool_config.web_search.api_key = Some("BSA-key".to_string().into());
    assert!(names(&config).await.iter().any(|n| n == "web_search"));
    config.disabled_tools.push("web_search".into());
    assert!(!names(&config).await.iter().any(|n| n == "web_search"));
}

#[test]
fn list_broken_links_is_a_read_only_tool_of_ask_mode() {
    let ask = AgentConfig {
        mode: AgentMode::Ask,
        ..AgentConfig::default()
    };
    let names = enabled_tool_names(&ask, false);
    assert!(names.iter().any(|n| n == "list_broken_links"), "{names:?}");
    assert!(names.iter().any(|n| n == "read_note"), "{names:?}");
    assert!(!MUTATING_TOOLS.contains(&"list_broken_links"));
}

#[tokio::test]
async fn list_broken_links_runs_through_the_toolset() {
    let (_dir, cave) = cave_with(&[("a.md", "[[Missing]]\n")]);
    let (streamed, sent) = run_call(cave, "list_broken_links", json!({})).await;
    assert!(!streamed.is_error, "{streamed:?}");
    assert!(!sent.is_error, "{sent:?}");
    let shown = format!("{sent:?}");
    assert!(shown.contains("Missing"), "{shown}");
}

#[tokio::test]
async fn move_note_without_a_change_tells_the_model_what_to_pass() {
    let (_dir, cave) = cave_with(&[("note.md", "Text.\n")]);
    let (streamed, sent) = run_call(cave, "move_note", json!({ "slug": "note" })).await;
    let message = text_of(&sent);
    assert!(message.contains("new_name"), "{message}");
    assert!(message.contains("folder"), "{message}");
    assert_model_told(&streamed, &sent, &message);
}

// ── The note-context index follows the agent's writes ───────────────

/// A built index of the cave in `dir`, with the bundled model, whose
/// debounced updates wait `holdoff`.
async fn built_index(cave: SharedCave, holdoff: std::time::Duration) -> CaveVectorIndex {
    let model_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../granit-app/resources/models/all-MiniLM-L6-v2-onnx");
    let models = tempfile::tempdir().unwrap();
    let index = CaveVectorIndex::new(
        cave,
        Some("AllMiniLML6V2Q"),
        models.path(),
        Some(&model_dir),
    )
    .unwrap()
    .with_update_holdoff(holdoff);
    index.rebuild().await.unwrap();
    index
}

/// Waits (at most 30 s) until the index holds exactly `slugs`.
async fn wait_for_slugs(index: &CaveVectorIndex, slugs: &[&str]) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let held = index.slugs().await;
        if held == slugs {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the index holds {held:?}, not {slugs:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Waits (at most 30 s) until a passage the index holds for `slug`
/// contains `needle`.
async fn wait_for_text(index: &CaveVectorIndex, slug: &str, needle: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let texts = index.passage_texts(slug).await;
        if texts.iter().any(|text| text.contains(needle)) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{slug} is indexed as {texts:?}, without {needle:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn notes_the_agent_writes_at_once_reach_the_index_and_staged_ones_do_not() {
    let (dir, cave) = cave_with(&[
        (
            "pasta.md",
            "# Pasta\n\nBoil the spaghetti for nine minutes.\n",
        ),
        (
            "meeting.md",
            "# Team meeting\n\nThe release moves to Thursday.\n",
        ),
        ("draft.md", "# Draft\n\nA few words about the garden.\n"),
        ("links.md", "See [[draft]].\n"),
        ("todo.md", "- [ ] Buy winter tyres\n"),
        ("Old/archive.md", "# Archive\n\nLast year's receipts.\n"),
        ("Old/deep/scan.md", "# Scan\n\nA scanned letter.\n"),
    ]);
    std::fs::create_dir_all(dir.path().join("Brain")).unwrap();
    with_shared_cave(&cave, |cave| cave.ensure_config()).unwrap();
    let holdoff = std::time::Duration::from_millis(200);
    let index = built_index(cave.clone(), holdoff).await;
    assert_eq!(
        index.slugs().await,
        ["archive", "draft", "links", "meeting", "pasta", "scan", "todo"]
    );
    let config = AgentConfig {
        review_edits: true,
        brain_folder: Some("Brain".to_string()),
        ..AgentConfig::default()
    };
    let run = |tool: &'static str, args: serde_json::Value| {
        let cave = cave.clone();
        let config = config.clone();
        let index = index.clone();
        async move {
            let (streamed, _) = run_call_with(cave, &config, Some(&index), tool, args).await;
            assert!(!streamed.is_error, "{tool}: {streamed:?}");
        }
    };

    // A brain page: created, then written at once with review on.
    run("create_note", json!({ "name": "Volvo", "folder": "Brain" })).await;
    run(
        "append_note",
        json!({
            "slug": "Volvo",
            "text": "The brake pads and discs were replaced at the garage, because the \
                     brakes squealed when stopping."
        }),
    )
    .await;
    let volvo = std::fs::read_to_string(dir.path().join("Brain/Volvo.md")).unwrap();
    assert!(volvo.contains("brake pads"), "written at once: {volvo}");
    // A note outside the brain: the edit is staged, not written.
    run(
        "append_note",
        json!({ "slug": "pasta", "text": "The submarine surfaced next to the lighthouse." }),
    )
    .await;
    let pending = with_shared_cave(&cave, |cave| Ok(cave.pending_edits().clone())).unwrap();
    assert!(pending.lock().contains("pasta"), "staged");
    // A rename re-keys the note; a delete drops it.
    run(
        "move_note",
        json!({ "slug": "draft", "new_name": "garden" }),
    )
    .await;
    run("delete_note", json!({ "slug": "meeting" })).await;
    // A folder takes the notes at any depth below it along.
    run("delete_folder", json!({ "path": "Old" })).await;
    // A daily note the call creates is added.
    run("open_daily_note", json!({ "date": "2026-11-29" })).await;
    // A toggled todo is written at once.
    run("toggle_todo", json!({ "slug": "todo", "line": 1 })).await;

    wait_for_slugs(
        &index,
        &["2026-11-29", "Volvo", "garden", "links", "pasta", "todo"],
    )
    .await;
    // The rename rewrote the link in `links`, and the toggle the todo: both
    // are embedded again.
    wait_for_text(&index, "links", "[[garden]]").await;
    wait_for_text(&index, "todo", "- [x] Buy winter tyres").await;
    let found = index
        .search_passages("when were the brake pads replaced", 3, 1, None)
        .await
        .unwrap();
    assert_eq!(found[0].slug, "Volvo", "{found:?}");
    assert!(found[0].text.contains("brake pads"), "{found:?}");

    // The staged text is not in the index, even once the holdoff has passed
    // again: keeping it goes through the app's `cave_ops`, which indexes it.
    tokio::time::sleep(holdoff * 3).await;
    let found = index
        .search_passages("a submarine near the lighthouse", 5, 2, None)
        .await
        .unwrap();
    assert!(
        found.iter().all(|m| !m.text.contains("submarine")),
        "{found:?}"
    );
}

#[tokio::test]
async fn a_failed_web_search_does_not_show_the_api_key() {
    // A key that is not a valid header value fails the request before it
    // is sent, so no network is reached.
    let config = granit_types::WebSearchConfig {
        api_key: Some("secret-brave-key\n".to_string().into()),
        ..Default::default()
    };
    let tool = WebSearchTool::new(&config).unwrap();
    let args = serde_json::from_value(json!({ "query": "granit" })).unwrap();
    let error = tool
        .call(&mut ToolContext::new(), args)
        .await
        .expect_err("an invalid header value fails the request");
    let error = tool.map_error(error);
    let shown = error.model_feedback().unwrap();
    assert!(shown.starts_with("HTTP request failed"), "{shown}");
    assert!(!shown.contains("secret-brave-key"), "{shown}");
    assert!(!shown.contains("X-Subscription-Token"), "{shown}");
}
