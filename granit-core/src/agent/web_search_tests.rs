//! The provider's own web search: which providers get it, what their
//! requests carry, and how a hosted search streams into the chat's items.
//! Every provider here is a loopback server; nothing leaves the machine.

use super::*;
use granit_types::{ProviderEntry, ToolsConfig};
use rig_agent::agent::MultiTurnStreamItem;
use rig_core::message::{AssistantContent, Citation, Opaque, Source, SourceLocation, Text};
use rig_core::streaming::{Item, Part, StreamEvent, UnknownPayload};
use serde_json::json;

fn empty_cave() -> SharedCave {
    std::sync::Arc::new(parking_lot::Mutex::new(None))
}

fn anthropic() -> ProviderConfig {
    ProviderConfig::Anthropic {
        api_key: "test-key".to_string().into(),
    }
}

fn openai() -> ProviderConfig {
    ProviderConfig::OpenAi {
        api_key: "test-key".to_string().into(),
    }
}

/// The default config with `provider` selected and the provider's own
/// search switched on.
fn config_for(provider: ProviderConfig) -> AgentConfig {
    let mut tool_config = ToolsConfig::default();
    tool_config.web_search.provider_search = true;
    AgentConfig {
        providers: vec![ProviderEntry {
            name: None,
            provider,
        }],
        selected_provider: 0,
        tool_config,
        ..AgentConfig::default()
    }
}

#[test]
fn only_anthropic_and_openai_have_a_hosted_search() {
    let providers = [
        (ProviderConfig::Ollama { base_url: None }, None),
        (anthropic(), Some("web_search_20250305")),
        (openai(), Some("web_search")),
        (
            ProviderConfig::Gemini {
                api_key: "k".to_string().into(),
            },
            None,
        ),
        (
            ProviderConfig::Mistral {
                api_key: "k".to_string().into(),
            },
            None,
        ),
        (
            ProviderConfig::OpenRouter {
                api_key: "k".to_string().into(),
            },
            None,
        ),
        (
            ProviderConfig::OpenAiCompatible {
                api_key: "k".to_string().into(),
                base_url: "http://localhost:1234/v1".into(),
            },
            None,
        ),
    ];
    assert_eq!(providers.len(), ProviderConfig::TYPES.len());
    for (provider, kind) in providers {
        let hosted = hosted_web_search(&provider);
        assert_eq!(
            hosted.as_ref().map(|tool| tool.kind.as_str()),
            kind,
            "{provider:?}"
        );
    }
    // Anthropic's server tool is named like Brave's, and bounded.
    let anthropic = hosted_web_search(&anthropic()).unwrap();
    assert_eq!(anthropic.config["name"], json!("web_search"));
    assert_eq!(
        anthropic.config["max_uses"],
        json!(HOSTED_SEARCHES_PER_REQUEST)
    );
}

#[test]
fn the_hosted_search_goes_only_where_the_rule_says() {
    let model = |provider: &ProviderConfig, id: &str| completion_model(provider, id);
    let anthropic = anthropic();
    let claude = model(&anthropic, "claude-sonnet-5-5");

    let config = config_for(anthropic.clone());
    assert!(hosted_search_for(&config, &anthropic, &claude).is_some());

    // Opt-in: with the switch off (the default) nothing is sent.
    let mut off = config.clone();
    off.tool_config.web_search.provider_search = false;
    assert!(hosted_search_for(&off, &anthropic, &claude).is_none());
    let default = AgentConfig {
        providers: config.providers.clone(),
        ..AgentConfig::default()
    };
    assert!(hosted_search_for(&default, &anthropic, &claude).is_none());

    // A Brave key wins: Granit's own tool searches instead.
    let mut with_key = config.clone();
    with_key.tool_config.web_search.api_key = Some("BSA-key".to_string().into());
    assert!(hosted_search_for(&with_key, &anthropic, &claude).is_none());

    // Switched off in disabled_tools.
    let mut disabled = config.clone();
    disabled.disabled_tools.push("web_search".into());
    assert!(hosted_search_for(&disabled, &anthropic, &claude).is_none());

    // Ask mode keeps it: it changes nothing in the cave.
    let ask = AgentConfig {
        mode: AgentMode::Ask,
        ..config.clone()
    };
    assert!(hosted_search_for(&ask, &anthropic, &claude).is_some());

    // A model rig's catalog does not know still gets it.
    let unknown = model(&anthropic, "claude-unknown-9");
    assert!(unknown.spec().is_none());
    assert!(hosted_search_for(&config, &anthropic, &unknown).is_some());

    // Never for a provider without one.
    let ollama = ProviderConfig::Ollama { base_url: None };
    assert!(hosted_search_for(&config_for(ollama.clone()), &ollama, &claude).is_none());
}

/// Send one completion with the hosted search of `provider` through
/// `model` to a loopback server, and return the JSON body it received.
fn body_with_hosted_search(
    provider: &ProviderConfig,
    model: impl FnOnce(&str) -> DynModel<Completion>,
) -> serde_json::Value {
    let (base_url, server) = serve_once(error_response());
    let model = model(&base_url);
    let request = rig_core::completion::CompletionRequest::new("hi")
        .provider_tool(hosted_web_search(provider).unwrap());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = runtime.block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(10), model.call(request)).await
    });
    assert!(
        matches!(result, Ok(Err(_))),
        "the error status fails the call"
    );
    server.join().unwrap()
}

fn error_response() -> String {
    "HTTP/1.1 400 Bad Request\r\ncontent-length: 2\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{}".to_string()
}

/// A loopback server that reads one request, answers `response`, and hands
/// back the request's JSON body.
fn serve_once(response: String) -> (String, std::thread::JoinHandle<serde_json::Value>) {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut received = Vec::new();
        let mut buf = [0u8; 4096];
        let body_start = loop {
            let n = socket.read(&mut buf).unwrap();
            assert!(n > 0, "the request ends before its body");
            received.extend_from_slice(&buf[..n]);
            if let Some(at) = received.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let head = String::from_utf8_lossy(&received[..body_start]).to_lowercase();
        let length: usize = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .map(|value| value.trim().parse().unwrap())
            .expect("a content-length");
        while received.len() < body_start + length {
            let n = socket.read(&mut buf).unwrap();
            assert!(n > 0, "the body is cut short");
            received.extend_from_slice(&buf[..n]);
        }
        socket.write_all(response.as_bytes()).unwrap();
        serde_json::from_slice(&received[body_start..body_start + length]).unwrap()
    });
    (base_url, server)
}

fn anthropic_at(base_url: &str) -> DynModel<Completion> {
    let client = anthropic::AnthropicConfig::new("test-key")
        .with_base_url(base_url)
        .client();
    anthropic_completion_model(&client, "claude-sonnet-5-5").into()
}

fn openai_at(base_url: &str) -> DynModel<Completion> {
    openai_model(
        OpenAIConfig::new("test-key").with_base_url(format!("{base_url}/v1")),
        "gpt-5.2",
    )
}

/// The tool of `body`'s `tools` whose `type` is `kind`.
fn tool_of<'a>(body: &'a serde_json::Value, kind: &str) -> Option<&'a serde_json::Value> {
    body["tools"]
        .as_array()?
        .iter()
        .find(|tool| tool["type"] == kind)
}

#[test]
fn anthropic_requests_carry_its_web_search_server_tool() {
    let body = body_with_hosted_search(&anthropic(), anthropic_at);
    assert_eq!(
        tool_of(&body, "web_search_20250305"),
        Some(&json!({
            "type": "web_search_20250305",
            "name": "web_search",
            "max_uses": HOSTED_SEARCHES_PER_REQUEST,
        })),
        "{body}"
    );
}

#[test]
fn openai_requests_carry_its_hosted_web_search() {
    let body = body_with_hosted_search(&openai(), openai_at);
    assert_eq!(
        tool_of(&body, "web_search"),
        Some(&json!({ "type": "web_search" })),
        "{body}"
    );
}

#[tokio::test]
async fn the_agent_registers_the_hosted_search_for_a_supporting_provider() {
    use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

    let model = MockCompletionModel::from_stream_turns([vec![
        MockStreamEvent::text("Hi."),
        MockStreamEvent::final_response_with_default_usage(),
    ]]);
    let config = config_for(anthropic());
    let inner = configure_agent(
        model.clone().into(),
        tools::build_toolset(empty_cave(), &config, None),
        hosted_web_search(&anthropic()),
        "You are a test.",
        None,
        generation_options(config.reasoning, true),
        None,
    );
    let agent = Agent::with_inner(inner, empty_cave(), &config, None);
    agent
        .stream_with_history("Search", Vec::new())
        .await
        .unwrap()
        .collect_with(|_| {}, |_| {})
        .await
        .unwrap();

    let requests = model.requests();
    let params = requests[0].additional_params.clone().unwrap_or_default();
    assert!(
        tool_of(&params, "web_search_20250305").is_some(),
        "{params}"
    );
    // Granit's own Brave tool is not there beside it.
    assert!(
        !requests[0]
            .tools
            .iter()
            .any(|tool| tool.name.as_str() == "web_search"),
        "{:?}",
        requests[0].tools
    );
}

/// A server-sent-events response of `events`, each `data:` line one JSON
/// value.
fn sse(events: &[serde_json::Value]) -> String {
    let body: String = events
        .iter()
        .map(|event| {
            let name = event["type"].as_str().unwrap_or_default();
            format!("event: {name}\ndata: {event}\n\n")
        })
        .collect();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Run one message through an agent over `model`, with `provider`'s hosted
/// search, against a loopback server that streams `response`. Returns what
/// the stream yielded (without `Other`) and the request's body.
async fn run_against(
    provider: &ProviderConfig,
    model: impl FnOnce(&str) -> DynModel<Completion>,
    response: String,
) -> (Vec<AgentStreamItem>, serde_json::Value) {
    let (base_url, server) = serve_once(response);
    let config = config_for(provider.clone());
    let inner = configure_agent(
        model(&base_url),
        tools::build_toolset(empty_cave(), &config, None),
        hosted_web_search(provider),
        "You are a test.",
        None,
        generation_options(config.reasoning, true),
        None,
    );
    let agent = Agent::with_inner(inner, empty_cave(), &config, None);
    let mut stream = agent
        .stream_with_history("What is Rust?", Vec::new())
        .await
        .unwrap();
    let mut items = Vec::new();
    while let Some(item) = stream.next_item().await {
        match item.unwrap() {
            AgentStreamItem::Other => {}
            item => items.push(item),
        }
    }
    (items, server.join().unwrap())
}

fn search(param: Option<&str>) -> ToolCallInfo {
    ToolCallInfo {
        name: "web_search".into(),
        param: param.map(String::from),
    }
}

/// The reply text of `items`, joined.
fn text_of(items: &[AgentStreamItem]) -> String {
    items
        .iter()
        .filter_map(|item| match item {
            AgentStreamItem::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn an_anthropic_search_streams_as_a_tool_call_with_its_sources_linked() {
    let message_start = json!({"type": "message_start", "message": {
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-5-5",
        "content": [], "stop_reason": null, "stop_sequence": null,
        "usage": {"input_tokens": 5, "output_tokens": 1}}});
    let start = |index: u32, block: serde_json::Value| json!({"type": "content_block_start", "index": index, "content_block": block});
    let delta = |index: u32, delta: serde_json::Value| json!({"type": "content_block_delta", "index": index, "delta": delta});
    let stop = |index: u32| json!({"type": "content_block_stop", "index": index});
    let location = json!({"type": "web_search_result_location", "url": "https://www.rust-lang.org/",
        "title": "Rust Programming Language", "encrypted_index": "idx", "cited_text": "Rust"});
    let response = sse(&[
        message_start,
        start(0, json!({"type": "text", "text": ""})),
        delta(0, json!({"type": "text_delta", "text": "Let me look."})),
        stop(0),
        start(
            1,
            json!({"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {}}),
        ),
        delta(
            1,
            json!({"type": "input_json_delta", "partial_json": "{\"query\": \"rust\"}"}),
        ),
        stop(1),
        start(
            2,
            json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1", "content": [
                {"type": "web_search_result", "url": "https://www.rust-lang.org/",
                 "title": "Rust Programming Language", "encrypted_content": "enc"}]}),
        ),
        stop(2),
        start(3, json!({"type": "text", "text": ""})),
        delta(3, json!({"type": "citations_delta", "citation": location})),
        delta(
            3,
            json!({"type": "text_delta", "text": "Rust is a language."}),
        ),
        stop(3),
        json!({"type": "message_delta",
               "delta": {"stop_reason": "end_turn", "stop_sequence": null},
               "usage": {"output_tokens": 9, "server_tool_use": {"web_search_requests": 1}}}),
        json!({"type": "message_stop"}),
    ]);
    let (items, body) = run_against(&anthropic(), anthropic_at, response).await;

    assert!(tool_of(&body, "web_search_20250305").is_some(), "{body}");
    let calls: Vec<&AgentStreamItem> = items
        .iter()
        .filter(|item| {
            matches!(
                item,
                AgentStreamItem::ToolStarted { .. } | AgentStreamItem::ToolEnded { .. }
            )
        })
        .collect();
    assert_eq!(
        calls,
        [
            &AgentStreamItem::ToolStarted {
                id: "srvtoolu_1".into(),
                call: search(Some("rust")),
            },
            &AgentStreamItem::ToolEnded {
                id: "srvtoolu_1".into(),
                call: search(Some("rust")),
                failed: false,
                denied: false,
            },
        ],
        "{items:?}"
    );
    assert_eq!(
        text_of(&items),
        "Let me look.Rust is a language. ([Rust Programming Language](<https://www.rust-lang.org/>))"
    );
    let Some(AgentStreamItem::Done(turn)) = items.last() else {
        panic!("the run finishes: {items:?}");
    };
    // The search's blocks stay in the turn, for the provider to read again.
    let kept = serde_json::to_string(&turn.messages).unwrap();
    assert!(kept.contains("srvtoolu_1"), "{kept}");
}

#[tokio::test]
async fn a_search_still_running_when_anthropic_pauses_the_turn_ends_failed_before_done() {
    let response = sse(&[
        json!({"type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-5-5",
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 5, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block":
            {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {}}}),
        json!({"type": "content_block_delta", "index": 0, "delta":
            {"type": "input_json_delta", "partial_json": "{\"query\": \"rust\"}"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta",
               "delta": {"stop_reason": "pause_turn", "stop_sequence": null},
               "usage": {"output_tokens": 3}}),
        json!({"type": "message_stop"}),
    ]);
    let (items, _) = run_against(&anthropic(), anthropic_at, response).await;
    assert_eq!(
        items.len(),
        3,
        "a start, its end and the run's end: {items:?}"
    );
    assert_eq!(
        items[0],
        AgentStreamItem::ToolStarted {
            id: "srvtoolu_1".into(),
            call: search(Some("rust")),
        }
    );
    assert_eq!(
        items[1],
        AgentStreamItem::ToolEnded {
            id: "srvtoolu_1".into(),
            call: search(Some("rust")),
            failed: true,
            denied: false,
        }
    );
    assert!(matches!(items[2], AgentStreamItem::Done(_)), "{items:?}");
}

#[test]
fn the_final_response_ends_every_open_hosted_search_in_start_order() {
    let mut mapper = ItemMapper::default();
    mapper.items(end(opaque(json!({
        "type": "server_tool_use", "id": "a", "name": "web_search",
        "input": {"query": "one"}}))));
    mapper.items(MultiTurnStreamItem::StreamAssistantItem(Item::Unknown(
        UnknownPayload::new(json!({
            "type": "response.web_search_call.in_progress", "item_id": "b"})),
    )));
    let response = rig_agent::agent::PromptResponse::new("", Default::default());
    let items = mapper.items(MultiTurnStreamItem::FinalResponse(response));
    let ended: Vec<(&str, bool)> = items
        .iter()
        .filter_map(|item| match item {
            AgentStreamItem::ToolEnded { id, failed, .. } => Some((id.as_str(), *failed)),
            _ => None,
        })
        .collect();
    assert_eq!(ended, [("a", true), ("b", true)]);
    assert!(matches!(items.last(), Some(AgentStreamItem::Done(_))));

    // Nothing is left open for a later run's end.
    let response = rig_agent::agent::PromptResponse::new("", Default::default());
    let items = mapper.items(MultiTurnStreamItem::FinalResponse(response));
    assert_eq!(items.len(), 1, "{items:?}");
}

#[tokio::test]
async fn an_openai_search_streams_as_a_tool_call() {
    let search_item = json!({"type": "web_search_call", "id": "ws_1", "status": "completed",
        "action": {"type": "search", "query": "rust"}});
    let text = "Rust is a language ([rust-lang.org](https://www.rust-lang.org/)).";
    let message = json!({"type": "message", "id": "msg_1", "role": "assistant",
        "status": "completed", "content": [{"type": "output_text", "text": text,
        "annotations": [{"type": "url_citation", "url": "https://www.rust-lang.org/",
                         "title": "Rust", "start_index": 19, "end_index": 63}]}]});
    let response = json!({"id": "resp_1", "object": "response", "status": "completed",
        "model": "gpt-5.2", "output": [search_item, message],
        "usage": {"input_tokens": 5, "output_tokens": 9, "total_tokens": 14}});
    let events = sse(&[
        json!({"type": "response.created", "response": {"id": "resp_1", "object": "response",
            "status": "in_progress", "model": "gpt-5.2", "output": []}}),
        json!({"type": "response.output_item.added", "output_index": 0,
            "item": {"type": "web_search_call", "id": "ws_1", "status": "in_progress"}}),
        json!({"type": "response.web_search_call.in_progress", "output_index": 0, "item_id": "ws_1"}),
        json!({"type": "response.web_search_call.searching", "output_index": 0, "item_id": "ws_1"}),
        json!({"type": "response.web_search_call.completed", "output_index": 0, "item_id": "ws_1"}),
        json!({"type": "response.output_item.done", "output_index": 0, "item": search_item}),
        json!({"type": "response.output_item.added", "output_index": 1,
            "item": {"type": "message", "id": "msg_1", "role": "assistant",
                     "status": "in_progress", "content": []}}),
        json!({"type": "response.output_text.delta", "output_index": 1, "item_id": "msg_1",
            "content_index": 0, "delta": text}),
        json!({"type": "response.output_item.done", "output_index": 1, "item": message}),
        json!({"type": "response.completed", "response": response}),
    ]);
    let (items, body) = run_against(&openai(), openai_at, events).await;

    assert!(tool_of(&body, "web_search").is_some(), "{body}");
    let calls: Vec<&AgentStreamItem> = items
        .iter()
        .filter(|item| {
            matches!(
                item,
                AgentStreamItem::ToolStarted { .. } | AgentStreamItem::ToolEnded { .. }
            )
        })
        .collect();
    // It starts with its progress, before its query is known, and ends
    // with the finished item, which names it.
    assert_eq!(
        calls,
        [
            &AgentStreamItem::ToolStarted {
                id: "ws_1".into(),
                call: search(None),
            },
            &AgentStreamItem::ToolEnded {
                id: "ws_1".into(),
                call: search(Some("rust")),
                failed: false,
                denied: false,
            },
        ],
        "{items:?}"
    );
    // The model linked its source itself: nothing is added.
    assert_eq!(text_of(&items), text);
    assert!(matches!(items.last(), Some(AgentStreamItem::Done(_))));
}

/// The end of a part holding `content`, as rig streams it.
fn end(content: AssistantContent) -> MultiTurnStreamItem {
    MultiTurnStreamItem::StreamAssistantItem(Item::Event(StreamEvent::End {
        part: Part::new(0),
        content,
    }))
}

fn opaque(item: serde_json::Value) -> AssistantContent {
    AssistantContent::Opaque(Opaque { item, replay: true })
}

#[test]
fn a_hosted_search_shows_in_the_status_and_ends_once() {
    let mut mapper = ItemMapper::default();
    let mut activity = ReplyActivity::default();
    let mut follow = |items: Vec<AgentStreamItem>| {
        for item in &items {
            activity.follow(item, std::time::Instant::now());
        }
        (items, activity.label())
    };

    let (items, label) = follow(mapper.items(end(opaque(json!({
        "type": "server_tool_use", "id": "s1", "name": "web_search",
        "input": {"query": "rust"}})))));
    assert_eq!(
        items,
        [AgentStreamItem::ToolStarted {
            id: "s1".into(),
            call: search(Some("rust")),
        }]
    );
    assert_eq!(label.as_deref(), Some("Searching the web for “rust”…"));

    // A failed search ends failed.
    let (items, label) = follow(
        mapper.items(end(opaque(json!({
        "type": "web_search_tool_result", "tool_use_id": "s1",
        "content": {"type": "web_search_tool_result_error", "error_code": "max_uses_exceeded"}})))),
    );
    assert_eq!(
        items,
        [AgentStreamItem::ToolEnded {
            id: "s1".into(),
            call: search(Some("rust")),
            failed: true,
            denied: false,
        }]
    );
    assert_eq!(label.as_deref(), Some(activity::THINKING));

    // OpenAI's finished search without its progress starts and ends it.
    let (items, _) = follow(mapper.items(end(opaque(json!({
        "type": "web_search_call", "id": "ws_9", "status": "failed",
        "action": {"type": "search", "query": "weather"}})))));
    assert_eq!(
        items,
        [
            AgentStreamItem::ToolStarted {
                id: "ws_9".into(),
                call: search(Some("weather")),
            },
            AgentStreamItem::ToolEnded {
                id: "ws_9".into(),
                call: search(Some("weather")),
                failed: true,
                denied: false,
            },
        ]
    );

    // Its progress, seen twice, starts it once.
    let progress = || {
        MultiTurnStreamItem::StreamAssistantItem(Item::Unknown(UnknownPayload::new(json!({
            "type": "response.web_search_call.in_progress", "item_id": "ws_2"}))))
    };
    let (items, label) = follow(mapper.items(progress()));
    assert_eq!(
        items,
        [AgentStreamItem::ToolStarted {
            id: "ws_2".into(),
            call: search(None),
        }]
    );
    assert_eq!(label.as_deref(), Some("Searching the web…"));
    assert_eq!(mapper.items(progress()), [AgentStreamItem::Other]);

    // Other provider items report nothing.
    for item in [
        json!({"type": "fallback", "to": {"model": "x"}}),
        json!({"type": "server_tool_use", "id": "c1", "name": "code_execution", "input": {}}),
        json!({"type": "compaction", "id": "cmp_1"}),
    ] {
        assert_eq!(mapper.items(end(opaque(item))), [AgentStreamItem::Other]);
    }
}

/// A text citing `sources` (url, title) as a whole.
fn cited(text: &str, sources: &[(&str, Option<&str>)]) -> Text {
    let sources = sources.iter().map(|(url, title)| {
        let source = Source::new(SourceLocation::Url {
            url: url.to_string(),
        });
        match title {
            Some(title) => source.title(*title),
            None => source,
        }
    });
    Text::new(text).with_citations([Citation::new(sources)])
}

#[test]
fn cited_web_pages_follow_their_text_as_links() {
    let links = |text: Text| cited_links(&text);
    assert_eq!(
        links(cited(
            "Rust is fast.",
            &[
                ("https://a.example/", Some("A [docs]")),
                ("https://b.example/x?y=<z>", None),
                ("https://a.example/", Some("A again")),
            ]
        ))
        .as_deref(),
        Some(
            " ([A \\[docs\\]](<https://a.example/>), \
             [https://b.example/x?y=\\<z\\>](<https://b.example/x?y=%3Cz%3E>))"
        )
    );
    // A paragraph's end gets them on their own line.
    assert_eq!(
        links(cited("Rust.\n", &[("https://a.example/", Some("A"))])).as_deref(),
        Some("([A](<https://a.example/>))\n\n")
    );
    // A page the text links already, and a text citing nothing, add nothing.
    assert_eq!(
        links(cited(
            "See [a](https://a.example/).",
            &[("https://a.example/", None)]
        )),
        None
    );
    assert_eq!(links(Text::new("Plain.")), None);

    // In the stream, the links come right after the text's end.
    let mut mapper = ItemMapper::default();
    assert_eq!(
        mapper.items(end(AssistantContent::Text(cited(
            "Fast.",
            &[("https://a.example/", Some("A"))]
        )))),
        [AgentStreamItem::Text(" ([A](<https://a.example/>))".into())]
    );
    assert_eq!(
        mapper.items(end(AssistantContent::text("Plain."))),
        [AgentStreamItem::Other]
    );
}
