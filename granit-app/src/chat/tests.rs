//! Headless tests of the chat panel: a canned agent stream (no network)
//! rendered into the view, its links, and the panel's controls.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    point, px, AppContext as _, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};
use gpui_kit::base::text::Link;
use granit_core::agent::{
    Agent, AgentError, AgentStream, AgentStreamItem, FinishedTurn, Message, TokenCounts, TurnUsage,
};
use granit_core::cave::{Cave, ResolvedLink};
use granit_types::{AgentConfig, AgentMode, AppConfig, ReasoningEffort, ToolCallInfo};

use super::links::LinkTarget;
use super::{selection_preview, ChatEvent, ChatPanel};
use crate::config_ops::{ConfigEvent, ConfigEvents};
use crate::events::CaveEvents;
use crate::host::Host;
use crate::tests::{fixture_cave, App};

/// Open the fixture cave (plus `cars.md` with a `{#volvo}` anchor) with
/// the chat shown. No provider is configured, so nothing is asked over the
/// network.
fn start(cx: &mut TestAppContext) -> (tempfile::TempDir, App, Entity<ChatPanel>) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("cars.md"), "# Volvo {#volvo}\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| Host::core(cx).lock_config().agent.providers.clear());
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    (dir, app, chat)
}

/// The error a reply fails with when the provider answers with `message`:
/// a real run of the core's agent on rig's scripted model, so the core tells
/// a context overflow from other failures as it does for a provider.
fn provider_failure(message: &str, cx: &mut TestAppContext) -> AgentError {
    use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

    let model = MockCompletionModel::from_stream_turns([vec![MockStreamEvent::error(message)]]);
    let cave = cx.update(|cx| Host::core(cx).shared_cave());
    let agent = Agent::with_model(model, cave, &AgentConfig::default(), "Test.");
    crate::runtime::handle().block_on(async move {
        let mut stream = match agent.stream_with_history("hi", Vec::new()).await {
            Ok(stream) => stream,
            Err(error) => return error,
        };
        while let Some(item) = stream.next_item().await {
            if let Err(error) = item {
                return error;
            }
        }
        panic!("the reply did not fail");
    })
}

/// Paint twice with time to parse in between: the first frame hands the
/// view its Markdown extensions, which reparses the text with them.
fn settle(app: &App, cx: &mut TestAppContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        app.draw(cx);
    }
    cx.run_until_parked();
}

fn text(chunk: &str) -> Result<AgentStreamItem, AgentError> {
    Ok(AgentStreamItem::Text(chunk.to_string()))
}

fn call(name: &str, param: &str) -> ToolCallInfo {
    ToolCallInfo {
        name: name.into(),
        param: Some(param.into()),
    }
}

fn tool_started(id: &str, name: &str, param: &str) -> Result<AgentStreamItem, AgentError> {
    Ok(AgentStreamItem::ToolStarted {
        id: id.into(),
        call: call(name, param),
    })
}

fn tool_ended(
    id: &str,
    name: &str,
    param: &str,
    failed: bool,
) -> Result<AgentStreamItem, AgentError> {
    Ok(AgentStreamItem::ToolEnded {
        id: id.into(),
        call: call(name, param),
        failed,
        denied: false,
    })
}

/// The config saved in the cave at `dir`.
fn saved_config(dir: &tempfile::TempDir) -> AppConfig {
    Cave::open(dir.path().to_path_buf())
        .unwrap()
        .load_config()
        .unwrap()
}

#[gpui::test]
async fn a_streamed_reply_renders_with_links_tools_and_code(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let events = Rc::new(Cell::new(0));
    let _counting = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(&CaveEvents::entity(cx), move |_, _, _| {
            events.set(events.get() + 1)
        })
    });

    let items = vec![
        text("Here is [["),
        text("a]] and [[Volvo|the car]] and [[ghost]].\n\n```\nlet x = \"[["),
        text("code]]\";\n```\n\n- [ ] a task\n"),
        tool_started("1", "read_note", "a"),
        tool_ended("1", "read_note", "a", false),
        text("Done, see `[[b]]`."),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            0,
            cx,
        );
        assert!(chat.is_streaming());
        chat.take_stream().unwrap()
    });
    // The stream is read on the tokio runtime, outside GPUI's test
    // executor.
    cx.executor().allow_parking();
    task.await;
    settle(&app, cx);

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with(
            "Here is [a](<wiki:a>) and [the car](<wiki:Volvo>) and [ghost](<wiki:ghost>)."
        ),
        "{source}"
    );
    assert!(source.contains("let x = \"[[code]]\";"), "{source}");
    assert!(
        source.contains("> [!tool]\n> `read_note(a)`\n\nDone, see `[[b]]`."),
        "{source}"
    );

    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    for expected in [
        "Here is a and the car and ghost.",
        "let x = \"[[code]]\";",
        "a task",
        "read_note(a)",
        "Done, see [[b]].",
    ] {
        assert!(rendered.contains(expected), "{expected:?} in {rendered:?}");
    }
    assert!(
        !rendered.contains("[!tool]"),
        "the surface marker is not text: {rendered:?}"
    );

    // The view parsed exactly the rewritten links, none from code.
    let parsed = cx.read_entity(&chat, |chat, _| chat.parsed_links());
    assert_eq!(parsed, vec!["wiki:Volvo", "wiki:a", "wiki:ghost"]);
    // Resolved links stay links, a broken one is drawn as text.
    let drawn = cx.read_entity(&chat, |chat, _| {
        ["wiki:a", "wiki:Volvo", "wiki:ghost"].map(|url| {
            chat.link_targets()
                .retarget(&Link::new(url))
                .map(|link| link.url.to_string())
        })
    });
    assert_eq!(
        drawn,
        [
            Some("wiki:a".to_string()),
            Some("wiki:Volvo".to_string()),
            None
        ]
    );
    // A click opens its note, an anchor at its note.
    let clicked = cx.read_entity(&chat, |chat, _| {
        ["wiki:a", "wiki:Volvo", "wiki:ghost"].map(|url| chat.link_targets().classify(url))
    });
    assert_eq!(
        clicked,
        [
            Some(LinkTarget::Note(ResolvedLink::note("a"))),
            Some(LinkTarget::Note(ResolvedLink::anchor("cars", "volvo"))),
            None
        ]
    );

    // The tool result and the end of the reply both refresh the views.
    assert_eq!(events.get(), 2);
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
}

#[gpui::test]
fn a_clicked_wiki_link_opens_its_note(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |_, cx| {
        cx.emit(ChatEvent::OpenNote {
            slug: "cars".into(),
            anchor: Some("volvo".into()),
        })
    });
    cx.run_until_parked();
    assert_eq!(app.active_note(cx).as_deref(), Some("cars"));
}

/// Show `reply` as the running reply, a single link that fills the
/// transcript's first line, click on its first characters and return what
/// the system was asked to open.
fn click_link_in_reply(reply: &str, cx: &mut TestAppContext) -> Option<String> {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text(reply, cx);
    });
    settle(&app, cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds("chat-conversation")
        .expect("the conversation is drawn");
    // Past the conversation's padding, on the link's first glyphs.
    window.simulate_click(
        bounds.origin + point(px(22.), px(20.)),
        Modifiers::default(),
    );
    window.run_until_parked();
    window.opened_url()
}

/// Show `reply`, which starts with a wiki-link, in a cave that also holds
/// `C# notes.md` with a `{#Heading}` anchor, click the link and return the
/// notes the chat asked the workspace to open.
fn click_wiki_link_in_reply(reply: &str, cx: &mut TestAppContext) -> Vec<ChatEvent> {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("C# notes.md"), "# Heading {#Heading}\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| Host::core(cx).lock_config().agent.providers.clear());
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
    let _listening = cx.update(|cx| {
        let opened = opened.clone();
        cx.subscribe(&chat, move |_, event: &ChatEvent, _| {
            if matches!(event, ChatEvent::OpenNote { .. }) {
                opened.borrow_mut().push(event.clone());
            }
        })
    });
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text(reply, cx);
    });
    settle(&app, cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds("chat-conversation")
        .expect("the conversation is drawn");
    // Past the conversation's padding, on the link's first glyphs.
    window.simulate_click(
        bounds.origin + point(px(22.), px(20.)),
        Modifiers::default(),
    );
    window.run_until_parked();
    let opened = opened.borrow().clone();
    opened
}

#[gpui::test]
fn a_clicked_link_to_a_note_named_with_a_hash_opens_that_note(cx: &mut TestAppContext) {
    assert_eq!(
        click_wiki_link_in_reply("[[C# notes]] is the note.\n\n", cx),
        vec![ChatEvent::OpenNote {
            slug: "C# notes".into(),
            anchor: None,
        }]
    );
}

#[gpui::test]
fn a_clicked_link_to_an_anchor_in_a_note_named_with_a_hash_opens_it_there(cx: &mut TestAppContext) {
    assert_eq!(
        click_wiki_link_in_reply("[[Heading]] is the heading.\n\n", cx),
        vec![ChatEvent::OpenNote {
            slug: "C# notes".into(),
            anchor: Some("Heading".into()),
        }]
    );
}

#[gpui::test]
fn a_clicked_web_link_in_a_reply_opens(cx: &mut TestAppContext) {
    assert_eq!(
        click_link_in_reply("[the example site](https://example.com)", cx).as_deref(),
        Some("https://example.com")
    );
}

#[gpui::test]
fn a_clicked_file_link_in_a_reply_opens_nothing(cx: &mut TestAppContext) {
    assert_eq!(
        click_link_in_reply("[the password file](file:///etc/passwd)", cx),
        None
    );
}

#[gpui::test]
fn a_clicked_custom_scheme_link_in_a_reply_opens_nothing(cx: &mut TestAppContext) {
    assert_eq!(
        click_link_in_reply("[open the project](VSCODE://file/etc/passwd)", cx),
        None
    );
}

#[gpui::test]
fn changing_the_mode_mid_stream_cancels_the_reply_and_resets_the_agent(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text("Partial", cx);
    });
    let generation = cx.update(|cx| Host::core(cx).agent_generation());

    chat.update(cx, |chat, cx| chat.select_mode(AgentMode::Ask, cx));
    cx.run_until_parked();

    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        ""
    );
    cx.update(|cx| {
        let core = Host::core(cx);
        assert_eq!(core.lock_config().agent.mode, AgentMode::Ask);
        assert!(core.agent_generation() > generation, "the agent was reset");
    });
    assert_eq!(
        saved_config(&dir).agent.mode,
        AgentMode::Ask,
        "the mode is saved"
    );
    app.draw(cx);
}

/// Click the element with the debug selector `selector`.
fn click(app: &App, selector: &'static str, cx: &mut TestAppContext) {
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    window.run_until_parked();
    app.draw(&mut window);
}

#[gpui::test]
fn the_header_segments_switch_the_mode(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    // The empty chat draws its hint.
    app.draw(cx);
    let mode = |cx: &mut TestAppContext| cx.update(|cx| Host::core(cx).lock_config().agent.mode);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text("Partial", cx);
    });
    app.draw(cx);

    click(&app, "chat-mode-ask", cx);
    assert_eq!(mode(cx), AgentMode::Ask);
    assert_eq!(saved_config(&dir).agent.mode, AgentMode::Ask);
    assert!(
        !cx.read_entity(&chat, |chat, _| chat.is_streaming()),
        "a mode change still cancels the reply"
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        "",
        "and clears the chat"
    );

    click(&app, "chat-mode-agent", cx);
    assert_eq!(mode(cx), AgentMode::Agent);
}

/// The provider picker shows the selected provider with its icon, and a
/// row of its menu (icon and name) selects another.
#[gpui::test]
fn the_provider_picker_selects_a_provider_from_its_menu(cx: &mut TestAppContext) {
    let (dir, app, _chat) = start(cx);
    cx.update(|cx| {
        crate::config_ops::update_config(cx, |config| {
            for kind in ["anthropic", "openai"] {
                config.agent.add_provider();
                let index = config.agent.providers.len() - 1;
                config.agent.set_provider_type(index, kind);
            }
            config.agent.selected_provider = 0;
        })
    })
    .unwrap();
    cx.run_until_parked();
    app.draw(cx);

    click(&app, "chat-provider", cx);
    click(&app, "chat-provider-1", cx);
    let selected = cx.update(|cx| Host::core(cx).lock_config().agent.selected_provider);
    assert_eq!(selected, 1);
    assert_eq!(saved_config(&dir).agent.selected_provider, 1);
}

/// The reasoning picker beside the model saves the effort and keeps the
/// conversation, and a running reply with it.
#[gpui::test]
fn the_reasoning_picker_saves_the_effort_and_keeps_the_conversation(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    let effort =
        |cx: &mut TestAppContext| cx.update(|cx| Host::core(cx).lock_config().agent.reasoning);
    assert_eq!(effort(cx), ReasoningEffort::Medium, "the default");
    // No provider: nothing but Auto, so no picker.
    app.draw(cx);
    {
        let mut window = VisualTestContext::from_window(app.window, cx);
        assert!(window.debug_bounds("chat-reasoning").is_none());
    }
    with_model(&chat, "claude-sonnet-4-6", cx);
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.reasoning_choices()),
        vec![
            ReasoningEffort::Auto,
            ReasoningEffort::Off,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High
        ]
    );
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    cx.update(|cx| {
        Host::core(cx).restore_history(vec![vec![
            Message::user("hi"),
            Message::assistant("Hello."),
        ]])
    });
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "more".into(), generation, cx);
        chat.on_reply_text("Partial", cx);
    });
    app.draw(cx);

    click(&app, "chat-reasoning", cx);
    click(&app, "chat-reasoning-high", cx);
    assert_eq!(effort(cx), ReasoningEffort::High);
    assert_eq!(saved_config(&dir).agent.reasoning, ReasoningEffort::High);
    assert!(
        cx.read_entity(&chat, |chat, _| chat.is_streaming()),
        "the reply goes on"
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        "Partial"
    );
    cx.update(|cx| {
        let core = Host::core(cx);
        assert_eq!(core.agent_generation(), generation, "not a reset");
        assert_eq!(core.history_turns().len(), 1, "the history is kept");
    });

    click(&app, "chat-reasoning", cx);
    click(&app, "chat-reasoning-auto", cx);
    assert_eq!(saved_config(&dir).agent.reasoning, ReasoningEffort::Auto);
}

/// Make Anthropic's `model` the model in use (no network: the facts come
/// from rig's catalog) and let the chat read its reasoning choices.
fn with_model(chat: &Entity<ChatPanel>, model: &str, cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::config_ops::update_config_quietly(cx, |config| {
            config.agent.add_provider();
            let index = config.agent.providers.len() - 1;
            config.agent.set_provider_type(index, "anthropic");
            config.agent.selected_provider = index;
            config.agent.selected_model = Some(model.to_string());
        })
    })
    .unwrap();
    chat.update(cx, |chat, cx| chat.refresh_reasoning(cx));
}

/// A model that does not take the stored effort is used at the nearest one
/// it does, without the setting changing; one that takes nothing but Auto
/// shows no picker.
#[gpui::test]
fn the_reasoning_picker_offers_what_the_model_takes(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    // Mistral Small takes Off and High only: the stored Medium shows Auto.
    cx.update(|cx| {
        crate::config_ops::update_config_quietly(cx, |config| {
            config.agent.add_provider();
            let index = config.agent.providers.len() - 1;
            config.agent.set_provider_type(index, "mistral");
            config.agent.selected_provider = index;
            config.agent.selected_model = Some("mistral-small-latest".into());
        })
    })
    .unwrap();
    chat.update(cx, |chat, cx| chat.refresh_reasoning(cx));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.reasoning_choices()),
        vec![
            ReasoningEffort::Auto,
            ReasoningEffort::Off,
            ReasoningEffort::High
        ]
    );
    app.draw(cx);
    click(&app, "chat-reasoning", cx);
    {
        let mut window = VisualTestContext::from_window(app.window, cx);
        assert!(window.debug_bounds("chat-reasoning-medium").is_none());
        assert!(window.debug_bounds("chat-reasoning-high").is_some());
    }
    click(&app, "chat-reasoning-high", cx);
    assert_eq!(saved_config(&dir).agent.reasoning, ReasoningEffort::High);

    // gpt-4o does not reason: no picker, the stored effort stays.
    cx.update(|cx| {
        crate::config_ops::update_config_quietly(cx, |config| {
            config.agent.add_provider();
            let index = config.agent.providers.len() - 1;
            config.agent.set_provider_type(index, "openai-api");
            config.agent.selected_provider = index;
            config.agent.selected_model = Some("gpt-4o".into());
        })
    })
    .unwrap();
    chat.update(cx, |chat, cx| chat.refresh_reasoning(cx));
    app.draw(cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    assert!(window.debug_bounds("chat-reasoning").is_none());
    assert_eq!(saved_config(&dir).agent.reasoning, ReasoningEffort::High);
}

/// The effort keeps its width in a narrow panel: the provider and model
/// names give way first.
#[gpui::test]
fn the_reasoning_picker_does_not_shrink(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    with_model(&chat, "claude-sonnet-4-6", cx);
    chat.update(cx, |chat, cx| {
        chat.set_models(
            vec![granit_types::ModelInfo {
                id: "claude-sonnet-4-6".into(),
                name: Some("A model with a very long name indeed, longer than the panel".into()),
            }],
            cx,
        )
    });
    let width = |panel: u16, cx: &mut TestAppContext| {
        cx.update(|cx| {
            crate::config_ops::update_config_quietly(cx, |config| config.agent_panel.width = panel)
        })
        .unwrap();
        app.draw(cx);
        let mut window = VisualTestContext::from_window(app.window, cx);
        window
            .debug_bounds("chat-reasoning")
            .expect("the picker is drawn")
            .size
            .width
    };
    // The default width, and the narrowest the panel's edge allows.
    let default = width(320, cx);
    let narrow = width(240, cx);
    assert!(default > gpui::px(40.), "{default:?}");
    assert_eq!(narrow, default);
}

#[gpui::test]
fn the_send_button_stops_a_running_reply(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), generation, cx);
        chat.on_reply_text("Partial", cx);
    });
    app.draw(cx);
    assert!(cx.read_entity(&chat, |chat, _| chat.is_streaming()));

    click(&app, "chat-send", cx);
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        "Partial",
        "what arrived is kept"
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.recorded().map(<[Message]>::to_vec)),
        Some(vec![Message::user("hi"), Message::assistant("Partial")]),
        "and the agent remembers the stopped turn as its prompt and text"
    );
}

#[gpui::test]
async fn a_finished_reply_records_the_messages_of_its_run(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    // What rig would hand back: the prompt, a tool call turn, its result
    // and the answer (stand-ins here; the chat passes them on as they are).
    let messages = vec![
        Message::user("hi"),
        Message::assistant("calling read_note"),
        Message::user("the note's text"),
        Message::assistant("Hello."),
    ];
    let items = vec![
        tool_started("1", "read_note", "a"),
        tool_ended("1", "read_note", "a", false),
        text("Hello."),
        Ok(AgentStreamItem::Done(FinishedTurn {
            messages: messages.clone(),
            ..FinishedTurn::default()
        })),
    ];
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            generation,
            cx,
        );
        chat.take_stream().unwrap()
    });
    cx.executor().allow_parking();
    task.await;
    settle(&app, cx);

    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.recorded().map(<[Message]>::to_vec)),
        Some(messages),
        "the whole turn is recorded, not just the prompt and the reply text"
    );
}

#[gpui::test]
async fn a_reply_of_a_reset_agent_is_not_recorded(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    let items = vec![
        text("Hello."),
        Ok(AgentStreamItem::Done(FinishedTurn {
            messages: vec![Message::user("hi"), Message::assistant("Hello.")],
            ..FinishedTurn::default()
        })),
    ];
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            generation + 1,
            cx,
        );
        chat.take_stream().unwrap()
    });
    cx.executor().allow_parking();
    task.await;
    settle(&app, cx);

    assert!(cx.read_entity(&chat, |chat, _| chat.recorded().is_none()));
}

#[gpui::test]
fn sending_without_a_provider_shows_the_error(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| chat.submit("Hello [[a]]".into(), cx));
    settle(&app, cx);

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with("> [!user]\n> Hello [a](<wiki:a>)\n\n> [!error]\n"),
        "{source}"
    );
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));

    // A new conversation starts empty.
    chat.update(cx, |chat, cx| chat.new_conversation(cx));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        ""
    );
}

#[gpui::test]
fn the_chat_toggle_is_remembered_in_the_cave(cx: &mut TestAppContext) {
    let (dir, app, _chat) = start(cx);
    assert!(cx.read_entity(&app.workspace, |workspace, _| workspace.chat_visible()));
    assert!(saved_config(&dir).agent_panel.visible);

    cx.simulate_keystrokes(app.window, crate::workspace::TOGGLE_CHAT_KEY);
    cx.run_until_parked();
    assert!(!cx.read_entity(&app.workspace, |workspace, _| workspace.chat_visible()));
    assert!(!saved_config(&dir).agent_panel.visible);
}

#[gpui::test]
fn re_picking_the_current_mode_keeps_the_conversation(cx: &mut TestAppContext) {
    let (_dir, _app, chat) = start(cx);
    let mode = cx.update(|cx| Host::core(cx).lock_config().agent.mode);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text("Partial", cx);
    });
    let generation = cx.update(|cx| Host::core(cx).agent_generation());

    chat.update(cx, |chat, cx| chat.select_mode(mode, cx));
    cx.run_until_parked();

    assert!(cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        "Partial"
    );
    assert_eq!(
        cx.update(|cx| Host::core(cx).agent_generation()),
        generation,
        "the agent is kept"
    );
}

#[gpui::test]
fn the_open_note_and_its_selection_reach_the_prompt(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    app.draw(cx);
    // The open note is offered, nothing is attached yet.
    assert!(cx.read_entity(&chat, |chat, _| chat.attached().is_empty()));
    chat.update(cx, |chat, cx| chat.submit("Plain".into(), cx));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        Some("Plain".to_string()),
        "the open note is not attached by default"
    );

    // Select from "Alpha" to the end of its line in the editor.
    let note_view = cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone());
    let editor = cx
        .read_entity(&note_view, |view, _| view.editor().cloned())
        .expect("the editor is installed");
    let body = "# A\n\nAlpha links [[b]].\n";
    cx.update_window(app.window, |_, window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_cursor(body.find("Alpha").unwrap(), cx);
            editor.focus(window, cx);
        })
    })
    .unwrap();
    app.draw(cx);
    cx.simulate_keystrokes(app.window, "shift-end");
    cx.run_until_parked();

    // The attach button asks the workspace, which reads the editor.
    chat.update(cx, |_, cx| cx.emit(ChatEvent::AttachActiveNote));
    cx.run_until_parked();
    app.draw(cx);
    let attached = cx.read_entity(&chat, |chat, _| chat.attached().to_vec());
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].slug, "a");
    assert_eq!(attached[0].content, body);
    assert_eq!(attached[0].selected.as_deref(), Some("Alpha links [[b]]."));

    // Attaching it again keeps the one attachment.
    chat.update(cx, |_, cx| cx.emit(ChatEvent::AttachActiveNote));
    cx.run_until_parked();
    assert_eq!(cx.read_entity(&chat, |chat, _| chat.attached().len()), 1);

    chat.update(cx, |chat, cx| chat.submit("Summarize it".into(), cx));
    let prompt = cx
        .read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string))
        .unwrap();
    for expected in [
        "<attached_note>\n<slug>a</slug>\n",
        "<selected_text>\nAlpha links [[b]].\n</selected_text>\n",
        "<content>\n# A\n\nAlpha links [[b]].\n\n</content>\n",
        "<user_request>\nSummarize it\n</user_request>",
    ] {
        assert!(prompt.contains(expected), "{expected:?} in {prompt:?}");
    }
    // The chat shows what was typed, not the attachments.
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(!source.contains("attached_note"), "{source}");

    // A removed attachment is no longer sent.
    chat.update(cx, |chat, cx| chat.detach("a", cx));
    chat.update(cx, |chat, cx| chat.submit("Again".into(), cx));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        Some("Again".to_string())
    );
    app.draw(cx);
}

#[gpui::test]
fn a_template_is_not_offered_for_attaching(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(
        dir.path().join(".granit/templates/meeting.md"),
        "# Meeting\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx);
        workspace.open_template("meeting".into(), cx)
    });
    assert_eq!(
        cx.read_entity(&app.workspace, |workspace, cx| workspace
            .open_template_slug(cx)),
        Some("meeting".to_string())
    );
    chat.update(cx, |_, cx| cx.emit(ChatEvent::AttachActiveNote));
    cx.run_until_parked();
    assert!(cx.read_entity(&chat, |chat, _| chat.attached().is_empty()));
}

#[test]
fn a_long_selection_is_shortened_to_one_line() {
    assert_eq!(selection_preview("  two\n words "), "two words");
    assert_eq!(
        selection_preview("a selection that is longer than the chip"),
        "a selection that is longer t…"
    );
}

#[gpui::test]
fn dragging_the_edge_resizes_the_panel_and_saves_the_width_once(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    assert_eq!(saved_config(&dir).agent_panel.width, 320);
    app.draw(cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    let viewport = window.update(|window, _| window.viewport_size());
    let edge = viewport.width - px(320.);
    let y = viewport.height / 2.;
    let saves = Rc::new(Cell::new(0));
    let _counting = window.update(|_, cx| {
        let saves = saves.clone();
        cx.subscribe(&ConfigEvents::entity(cx), move |_, _: &ConfigEvent, _| {
            saves.set(saves.get() + 1)
        })
    });

    window.simulate_mouse_move(point(edge + px(2.), y), None, Modifiers::default());
    window.simulate_mouse_down(
        point(edge + px(2.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    for x in [edge - px(20.), edge - px(80.)] {
        window.simulate_mouse_move(point(x, y), MouseButton::Left, Modifiers::default());
        app.draw(&mut window);
    }
    assert!(cx.read_entity(&chat, |chat, _| chat.resize().is_dragging()));
    assert_eq!(saves.get(), 0, "nothing is saved while dragging");
    assert_eq!(saved_config(&dir).agent_panel.width, 320);

    window.simulate_mouse_up(
        point(edge - px(80.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    app.draw(&mut window);
    assert!(!cx.read_entity(&chat, |chat, _| chat.resize().is_dragging()));
    assert_eq!(saves.get(), 1, "the width is saved once");
    assert_eq!(saved_config(&dir).agent_panel.width, 400);
    assert_eq!(
        cx.update(|cx| Host::core(cx).lock_config().agent_panel.width),
        400
    );
}

/// Stream `items` (ending with `Done`) into the chat and wait for the end.
async fn stream(
    app: &App,
    chat: &Entity<ChatPanel>,
    items: Vec<Result<AgentStreamItem, AgentError>>,
    cx: &mut TestAppContext,
) {
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            0,
            cx,
        );
        chat.take_stream().unwrap()
    });
    cx.executor().allow_parking();
    task.await;
    settle(app, cx);
}

#[gpui::test]
async fn indented_code_in_a_list_item_is_code_as_in_the_reader(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let items = vec![
        text("- item\n\n      [[x"),
        text("]]\n\nAfter [[a]]."),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    stream(&app, &chat, items, cx).await;

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert_eq!(
        source, "- item\n\n      [[x]]\n\nAfter [a](<wiki:a>).",
        "the list's code is left as written"
    );
    let parsed = cx.read_entity(&chat, |chat, _| chat.parsed_links());
    assert_eq!(parsed, vec!["wiki:a"]);
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(rendered.contains("[[x]]"), "{rendered:?}");
}

#[gpui::test]
async fn links_and_fences_split_across_chunks_are_decided_whole(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let items = vec![
        text("Before [[a"),
        text("|the "),
        text("note]] and `[[no"),
        text("t]]` then\n``"),
        text("`\n[[b]]\n`"),
        text("``\nAfter [["),
        text("c]]"),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    stream(&app, &chat, items, cx).await;

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert_eq!(
        source,
        "Before [the note](<wiki:a>) and `[[not]]` then\n```\n[[b]]\n```\nAfter [c](<wiki:c>)"
    );
    let parsed = cx.read_entity(&chat, |chat, _| chat.parsed_links());
    assert_eq!(parsed, vec!["wiki:a", "wiki:c"]);
}

#[gpui::test]
fn a_cave_switch_stops_the_reply_before_the_core_swaps_caves(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text("Partial", cx);
    });
    assert!(cx.read_entity(&chat, |chat, _| chat.is_streaming()));

    let other = fixture_cave();
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(other.path().to_path_buf())
    );
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.stopped_in()),
        Some(Some(dir.path().to_path_buf())),
        "the reply stopped while the old cave was still installed"
    );
}

#[gpui::test]
async fn link_labels_render_as_written(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let items = vec![
        text("See [[*x*]] and [[t|a\\b]], "),
        text("not [[a\\]]."),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            0,
            cx,
        );
        chat.take_stream().unwrap()
    });
    cx.executor().allow_parking();
    task.await;
    settle(&app, cx);

    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    // `\]` escapes the bracket, so the reader sees no link there either.
    assert!(
        rendered.contains("See *x* and a\\b, not [[a]]."),
        "{rendered:?}"
    );
    let parsed = cx.read_entity(&chat, |chat, _| chat.parsed_links());
    assert_eq!(parsed, vec!["wiki:*x*", "wiki:t"]);
}

#[gpui::test]
async fn an_edit_staged_by_a_tool_is_announced_with_its_result(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("b".into()), cx)
    });
    // What `edit_note` does on the tokio runtime before its result arrives.
    cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.stage_note_body("b", "# B\n\nStaged.\n"))
            .unwrap()
    });
    let reviewing = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, cx| {
            workspace.note_view().read(cx).reviewing()
        })
    };
    assert!(!reviewing(cx));

    stream(
        &app,
        &chat,
        vec![tool_ended("1", "edit_note", "b", false), text("Done.")],
        cx,
    )
    .await;

    assert!(reviewing(cx), "the open note shows the review");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("sub/b.md")).unwrap(),
        "# B\n",
        "nothing is written until the change is kept"
    );
}

#[gpui::test]
fn the_open_notes_edits_are_written_before_a_message_is_sent(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("b".into()), cx)
    });
    let editor = cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.note_view().read(cx).editor().cloned().unwrap()
    });
    cx.update_window(app.window, |_, window, cx| {
        editor.update(cx, |editor, cx| {
            let end = editor.text().len();
            editor.set_cursor(end, cx);
            gpui::EntityInputHandler::replace_text_in_range(editor, None, "typed\n", window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    let b = dir.path().join("sub/b.md");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "# B\n");

    // No provider is configured, so the message goes nowhere; the note is
    // written before that is found out.
    chat.update(cx, |chat, cx| chat.submit("hello".into(), cx));
    cx.run_until_parked();

    assert_eq!(std::fs::read_to_string(&b).unwrap(), "# B\ntyped\n");
}

/// Stage `body` for `slug` as a tool does, then stream that tool's result.
async fn stage_through_a_tool(
    app: &App,
    chat: &Entity<ChatPanel>,
    staged: &[(&str, &str)],
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        for (slug, body) in staged {
            Host::core(cx)
                .with_cave(|cave| cave.stage_note_body(slug, body))
                .unwrap();
        }
    });
    stream(
        app,
        chat,
        vec![tool_ended("1", "edit_note", "b", false)],
        cx,
    )
    .await;
}

fn card(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Vec<(String, Option<String>)> {
    cx.read_entity(chat, |chat, _| chat.review_card())
}

fn drawn(app: &App, selector: &'static str, cx: &mut TestAppContext) -> bool {
    app.draw(cx);
    gpui::VisualTestContext::from_window(app.window, cx)
        .debug_bounds(selector)
        .is_some()
}

#[gpui::test]
async fn the_review_card_lists_the_staged_notes_and_opens_them(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    assert!(!drawn(&app, "chat-review-card", cx));

    stage_through_a_tool(
        &app,
        &chat,
        &[("b", "# B\n\nStaged.\n"), ("a", "# A\n")],
        cx,
    )
    .await;

    assert!(drawn(&app, "chat-review-card", cx));
    assert_eq!(
        card(&chat, cx),
        vec![("a".to_string(), None), ("b".to_string(), None)]
    );

    // A row opens its note, which shows the review.
    click(&app, "chat-review-note-b", cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
    assert!(cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.note_view().read(cx).reviewing()
    }));

    // The staged changes belong to the cave, not to the conversation.
    chat.update(cx, |chat, cx| chat.new_conversation(cx));
    cx.run_until_parked();
    assert_eq!(card(&chat, cx).len(), 2);
    assert!(drawn(&app, "chat-review-card", cx));
}

#[gpui::test]
async fn the_review_cards_buttons_keep_or_reject_everything(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    let b = dir.path().join("sub/b.md");
    let staged = [
        ("b", "# B\n\nStaged.\n"),
        ("cars", "# Volvo {#volvo}\n\nFast.\n"),
    ];

    stage_through_a_tool(&app, &chat, &staged, cx).await;
    app.draw(cx);
    click(&app, "chat-review-reject-all", cx);
    assert!(card(&chat, cx).is_empty());
    assert!(!drawn(&app, "chat-review-card", cx));
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "# B\n");

    stage_through_a_tool(&app, &chat, &staged, cx).await;
    app.draw(cx);
    click(&app, "chat-review-keep-all", cx);
    assert!(card(&chat, cx).is_empty());
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "# B\n\nStaged.\n");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("cars.md")).unwrap(),
        "# Volvo {#volvo}\n\nFast.\n"
    );
}

#[gpui::test]
async fn a_note_that_cannot_be_kept_stays_on_the_card_with_its_error(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    stage_through_a_tool(
        &app,
        &chat,
        &[
            ("b", "# B\n\nStaged.\n"),
            ("cars", "# Volvo {#volvo}\n\nFast.\n"),
        ],
        cx,
    )
    .await;
    // `b` changes on disk under its staged edit.
    cx.update(|cx| crate::cave_ops::save_note("b", "# B\n\nMine.\n", cx))
        .unwrap();
    cx.run_until_parked();

    chat.update(cx, |chat, cx| chat.keep_all_staged(cx));
    cx.run_until_parked();

    let listed = card(&chat, cx);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, "b");
    assert!(listed[0].1.as_ref().unwrap().contains("changed on disk"));
    assert!(drawn(&app, "chat-review-card", cx));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("cars.md")).unwrap(),
        "# Volvo {#volvo}\n\nFast.\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("sub/b.md")).unwrap(),
        "# B\n\nMine.\n"
    );
}

fn status(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Option<String> {
    cx.read_entity(chat, |chat, _| chat.status())
}

/// Hand `item` to the running reply, as its stream would.
fn feed(
    chat: &Entity<ChatPanel>,
    item: Result<AgentStreamItem, AgentError>,
    cx: &mut TestAppContext,
) {
    chat.update(cx, |chat, cx| chat.on_item(item.unwrap(), cx));
}

#[gpui::test]
fn the_status_row_says_what_the_reply_is_doing(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    assert!(!drawn(&app, "chat-status", cx), "no reply runs");

    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    assert_eq!(status(&chat, cx).as_deref(), Some("Thinking…"));
    assert!(drawn(&app, "chat-status", cx));

    feed(&chat, tool_started("1", "read_note", "Volvo"), cx);
    assert_eq!(status(&chat, cx).as_deref(), Some("Reading Volvo…"));
    assert!(drawn(&app, "chat-status", cx));
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        !source.contains("read_note"),
        "a running call has no line yet"
    );

    feed(&chat, tool_ended("1", "read_note", "Volvo", false), cx);
    assert_eq!(status(&chat, cx).as_deref(), Some("Thinking…"));
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.ends_with("> [!tool]\n> `read_note(Volvo)`\n\n"),
        "{source}"
    );

    feed(&chat, text("It is fast."), cx);
    assert_eq!(status(&chat, cx), None, "text streams");
    assert!(!drawn(&app, "chat-status", cx));

    // The model writing a tool call after the text is thinking again.
    feed(&chat, Ok(AgentStreamItem::ToolCallOpened), cx);
    assert_eq!(status(&chat, cx).as_deref(), Some("Thinking…"));
    assert!(drawn(&app, "chat-status", cx));

    // A tool after the text brings the row back.
    feed(
        &chat,
        tool_started("2", "web_fetch", "https://www.example.com/x"),
        cx,
    );
    assert_eq!(status(&chat, cx).as_deref(), Some("Fetching example.com…"));

    chat.update(cx, |chat, cx| chat.stop_reply(cx));
    assert_eq!(status(&chat, cx), None, "a stopped reply has no status");
    assert!(!drawn(&app, "chat-status", cx));
}

#[gpui::test]
async fn a_failed_tool_call_says_so_and_the_row_goes_when_the_reply_ends(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let events = Rc::new(Cell::new(0));
    let _counting = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(&CaveEvents::entity(cx), move |_, _, _| {
            events.set(events.get() + 1)
        })
    });
    let items = vec![
        tool_started("1", "read_note", "a"),
        tool_started("2", "read_note", "ghost"),
        tool_ended("1", "read_note", "a", false),
        tool_ended("2", "read_note", "ghost", true),
        text("Only a exists."),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    stream(&app, &chat, items, cx).await;

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with(concat!(
            "> [!tool]\n> `read_note(a)`\n\n",
            "> [!tool]\n> `read_note(ghost)` — failed\n\n",
            "Only a exists.",
        )),
        "{source}"
    );
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(
        rendered.contains("read_note(ghost) — failed"),
        "{rendered:?}"
    );
    // Each tool end and the end of the reply refresh the views.
    assert_eq!(events.get(), 3);
    assert_eq!(status(&chat, cx), None);
    assert!(!drawn(&app, "chat-status", cx));
}

#[gpui::test]
fn calls_still_running_when_the_reply_is_stopped_show_as_stopped(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    feed(&chat, tool_started("1", "edit_note", "a"), cx);
    feed(&chat, tool_started("2", "read_note", "b"), cx);
    feed(&chat, tool_started("3", "web_fetch", "https://x.y"), cx);
    feed(&chat, tool_ended("2", "read_note", "b", false), cx);

    click(&app, "chat-send", cx);
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert_eq!(
        source,
        concat!(
            "> [!tool]\n> `read_note(b)`\n\n",
            "> [!tool]\n> `edit_note(a)` — stopped\n\n",
            "> [!tool]\n> `web_fetch(https://x.y)` — stopped\n\n",
        ),
        "the ended call first, then the running ones in start order"
    );
}

#[gpui::test]
async fn a_call_still_running_when_the_reply_fails_shows_as_stopped(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let items = vec![
        tool_started("1", "edit_note", "a"),
        Err(provider_failure("the model refused the request", cx)),
    ];
    stream(&app, &chat, items, cx).await;

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with("> [!tool]\n> `edit_note(a)` — stopped\n\n> [!error]\n"),
        "{source}"
    );
    assert_eq!(status(&chat, cx), None);
}

/// The transcript's list, and the bounds of its last row as last drawn.
fn last_row(
    chat: &Entity<ChatPanel>,
    cx: &mut TestAppContext,
) -> (gpui::ListState, gpui::Bounds<gpui::Pixels>) {
    let list = cx.read_entity(chat, |chat, cx| chat.view.read(cx).list_state().clone());
    let last = list
        .item_count()
        .checked_sub(1)
        .expect("the transcript has rows");
    let bounds = list
        .bounds_for_item(last)
        .expect("the last row is laid out");
    (list, bounds)
}

#[gpui::test]
fn the_status_row_sits_right_below_the_last_entry(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    feed(&chat, text("Let me look."), cx);
    feed(&chat, Ok(AgentStreamItem::ToolCallOpened), cx);
    settle(&app, cx);

    // A short conversation: the row follows its last entry, far above the
    // composer, not at the bottom of the panel.
    let (list, last) = last_row(&chat, cx);
    let row = bounds_of(&app, "chat-status", cx).expect("the row is drawn");
    let send = bounds_of(&app, "chat-send", cx).unwrap();
    assert!(
        (row.top() - (last.bottom() + super::after_last::GAP)).abs() < gpui::px(1.),
        "{row:?} after {last:?}"
    );
    assert!(
        row.bottom() < send.top() - gpui::px(200.),
        "{row:?} {send:?}"
    );
    // The thought tail grows the row downwards, still under the entry.
    feed(&chat, reasoning("One.\nTwo.\nThree."), cx);
    settle(&app, cx);
    let tail = bounds_of(&app, "chat-status-thought", cx).unwrap();
    let row = bounds_of(&app, "chat-status", cx).unwrap();
    assert!((row.top() - (last.bottom() + super::after_last::GAP)).abs() < gpui::px(1.));
    assert!(tail.top() >= row.top() && tail.bottom() <= row.bottom());
    // Nothing of it is in the document: not in the transcript, not in what
    // the view renders (and copies).
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(!source.contains("Thinking"), "{source}");
    assert!(!rendered.contains("Thinking"), "{rendered:?}");
    assert_eq!(list.item_count(), 1, "one block: the reply's text");

    // Text arrives: the row goes.
    feed(&chat, text(" More."), cx);
    settle(&app, cx);
    assert!(!drawn(&app, "chat-status", cx));
}

#[gpui::test]
fn a_long_conversation_keeps_following_the_bottom_above_the_status_row(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    // More than fits: the view follows the bottom.
    for n in 0..60 {
        feed(&chat, text(&format!("Paragraph {n}.\n\n")), cx);
    }
    feed(&chat, tool_started("1", "read_note", "Volvo"), cx);
    settle(&app, cx);

    let (list, last) = last_row(&chat, cx);
    assert!(list.is_following_tail());
    let row = bounds_of(&app, "chat-status", cx).expect("the row is drawn");
    // The last entry ends at the bottom of the list, right above the row.
    assert!(
        (last.bottom() - list.viewport_bounds().bottom()).abs() < gpui::px(1.),
        "{last:?} in {:?}",
        list.viewport_bounds()
    );
    assert!(row.top() >= last.bottom(), "no overlap: {row:?} {last:?}");
    assert!(
        row.top() - last.bottom() < gpui::px(13.),
        "{row:?} {last:?}"
    );

    // Scrolled back, the row keeps its slot under the list.
    list.scroll_by(gpui::px(-400.));
    settle(&app, cx);
    assert!(!list.is_following_tail());
    let row = bounds_of(&app, "chat-status", cx).unwrap();
    assert!(row.top() >= list.viewport_bounds().bottom(), "{row:?}");

    // Back at the end it follows again, and goes on following as the reply
    // streams once the row is gone.
    list.scroll_to_end();
    settle(&app, cx);
    assert!(list.is_following_tail());
    feed(&chat, tool_ended("1", "read_note", "Volvo", false), cx);
    for n in 0..20 {
        feed(&chat, text(&format!("More {n}.\n\n")), cx);
    }
    settle(&app, cx);
    assert!(!drawn(&app, "chat-status", cx));
    let (list, last) = last_row(&chat, cx);
    assert!(list.is_following_tail());
    assert!((last.bottom() - list.viewport_bounds().bottom()).abs() < gpui::px(1.));
}

#[gpui::test]
fn the_status_row_stops_repainting_once_the_reply_ends(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let next_frame = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap()
    };
    // Whatever else asked for a frame before the reply.
    app.draw(cx);
    next_frame(cx);
    app.draw(cx);
    let idle = next_frame(cx);

    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    app.draw(cx);
    assert!(next_frame(cx) > idle, "the row animates");

    chat.update(cx, |chat, cx| chat.stop_by_user(cx));
    app.draw(cx);
    next_frame(cx);
    app.draw(cx);
    assert_eq!(next_frame(cx), idle, "and asks for no frame once gone");
}

#[gpui::test]
async fn more_than_five_staged_notes_scroll_within_the_card(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    let names: Vec<String> = (0..8).map(|n| format!("n{n}")).collect();
    for name in &names {
        cx.update(|cx| crate::cave_ops::create_linked_note(name, cx))
            .unwrap();
    }
    let staged: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "x\n")).collect();
    stage_through_a_tool(&app, &chat, &staged, cx).await;
    app.draw(cx);

    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let card = window.debug_bounds("chat-review-card").unwrap();
    // The head, five rows and the buttons, not all eight rows.
    assert!(card.size.height < crate::ui::ROW_HEIGHT * 9., "{card:?}");
    assert!(card.size.height > crate::ui::ROW_HEIGHT * 7., "{card:?}");
    drop(dir);
}

fn reasoning(delta: &str) -> Result<AgentStreamItem, AgentError> {
    Ok(AgentStreamItem::Reasoning(delta.to_string()))
}

fn thought_tail(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Option<String> {
    cx.read_entity(chat, |chat, _| chat.thought_tail())
}

fn thoughts(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Vec<usize> {
    cx.read_entity(chat, |chat, _| chat.thoughts())
}

/// The debug selector of the thought at `at`, with `suffix`.
fn thought_selector(at: usize, suffix: &str) -> &'static str {
    Box::leak(format!("chat-thought-{at}{suffix}").into_boxed_str())
}

/// The bounds of what `selector` names, if it is drawn.
fn bounds_of(
    app: &App,
    selector: &'static str,
    cx: &mut TestAppContext,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    app.draw(cx);
    gpui::VisualTestContext::from_window(app.window, cx).debug_bounds(selector)
}

#[gpui::test]
fn a_thought_shows_in_the_status_row_then_as_a_line_that_opens(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "Why?".into(), generation, cx)
    });

    // The reasoning part opens: thinking, nothing to show under it yet.
    feed(&chat, reasoning(""), cx);
    assert_eq!(status(&chat, cx).as_deref(), Some("Thinking…"));
    assert_eq!(thought_tail(&chat, cx), None);
    assert!(!drawn(&app, "chat-status-thought", cx));

    feed(&chat, reasoning("First, the note.\n"), cx);
    assert_eq!(thought_tail(&chat, cx).as_deref(), Some("First, the note."));
    let label = bounds_of(&app, "chat-status-label", cx).unwrap();
    let one_line = bounds_of(&app, "chat-status-thought", cx).unwrap();
    let text_bounds = bounds_of(&app, "chat-status-thought-text", cx).unwrap();
    assert!(one_line.top() >= label.bottom(), "under the label");
    assert!(
        (text_bounds.left() - label.left()).abs() < gpui::px(1.),
        "aligned with the label's text: {text_bounds:?} {label:?}"
    );

    // Many lines: the row shows the newest four, clipped at the top.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    feed(
        &chat,
        reasoning("Then two.\nThree.\nFour.\nFive.\nSix."),
        cx,
    );
    assert_eq!(
        thought_tail(&chat, cx).as_deref(),
        Some("Three.\nFour.\nFive.\nSix.")
    );
    let tail = bounds_of(&app, "chat-status-thought", cx).unwrap();
    assert!(tail.size.height > one_line.size.height);
    assert!(tail.size.height <= gpui::px(16. * 4. + 0.5), "{tail:?}");

    // A long last line wraps past four lines: the top is cut off, the
    // newest text shows at the bottom.
    feed(
        &chat,
        reasoning(&" and then the model goes on thinking about it".repeat(12)),
        cx,
    );
    let tail = bounds_of(&app, "chat-status-thought", cx).unwrap();
    let text_bounds = bounds_of(&app, "chat-status-thought-text", cx).unwrap();
    assert!(tail.size.height <= gpui::px(16. * 4. + 0.5), "{tail:?}");
    assert!(
        text_bounds.top() < tail.top(),
        "{text_bounds:?} in {tail:?}"
    );
    assert!(
        (text_bounds.bottom() - tail.bottom()).abs() < gpui::px(1.),
        "{text_bounds:?} in {tail:?}"
    );
    assert!(
        cx.read_entity(&chat, |chat, _| chat.transcript().is_empty()),
        "nothing in the transcript while the model thinks"
    );

    // Text ends the thought: its line goes above the reply, which never
    // holds the reasoning.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    feed(&chat, text("Because."), cx);
    assert_eq!(status(&chat, cx), None);
    assert!(!drawn(&app, "chat-status", cx));
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with(concat!(
            "```granit-thought 3\nFirst, the note.\n",
            "Then two.\nThree.\nFour.\nFive.\nSix. and then",
        )),
        "{source}"
    );
    assert!(source.contains("thinking about it\n```\n\n"), "{source}");
    settle(&app, cx);
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(rendered.contains("Thought for 3 s"), "{rendered:?}");
    assert!(
        !rendered.contains("First, the note."),
        "folded: {rendered:?}"
    );

    // A click opens the reasoning under the line, a second closes it.
    let at = thoughts(&chat, cx)[0];
    let line = thought_selector(at, "");
    let open = thought_selector(at, "-reasoning");
    assert!(drawn(&app, line, cx));
    assert!(!drawn(&app, open, cx));
    let before = bounds_of(&app, line, cx).unwrap();
    click(&app, line, cx);
    assert!(cx.read_entity(&chat, |chat, _| chat.is_thought_open(at)));
    let reasoning_bounds = bounds_of(&app, open, cx).expect("the reasoning is drawn");
    let after = bounds_of(&app, line, cx).unwrap();
    assert!(reasoning_bounds.top() >= after.bottom(), "under its line");
    assert_eq!(after.top(), before.top(), "the line stays where it was");
    click(&app, line, cx);
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_thought_open(at)));
    assert!(!drawn(&app, open, cx));

    // Stopped: the agent remembers the prompt and the text, no reasoning.
    chat.update(cx, |chat, cx| chat.stop_by_user(cx));
    let recorded = cx.read_entity(&chat, |chat, _| chat.recorded().map(<[Message]>::to_vec));
    assert_eq!(
        recorded,
        Some(vec![Message::user("Why?"), Message::assistant("Because.")])
    );
}

#[gpui::test]
fn opening_a_thought_at_the_bottom_keeps_its_line_in_place(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    // More than fits: the view follows the bottom.
    for n in 0..60 {
        feed(&chat, text(&format!("Paragraph {n}.\n\n")), cx);
    }
    feed(&chat, reasoning(&"A long thought.\n\n".repeat(30)), cx);
    feed(&chat, text("Done."), cx);
    chat.update(cx, |chat, cx| chat.stop_by_user(cx));
    settle(&app, cx);

    let at = thoughts(&chat, cx)[0];
    let line = thought_selector(at, "");
    let before = bounds_of(&app, line, cx).expect("the line is in view at the bottom");
    click(&app, line, cx);
    settle(&app, cx);
    let after = bounds_of(&app, line, cx).expect("the line is still in view");
    assert_eq!(after.top(), before.top(), "the transcript did not move");
    assert!(drawn(&app, thought_selector(at, "-reasoning"), cx));
}

#[gpui::test]
fn interleaved_redacted_and_stopped_thoughts_each_get_a_line(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    feed(&chat, reasoning("Look it up."), cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(65));
    feed(&chat, Ok(AgentStreamItem::ToolCallOpened), cx);
    feed(&chat, tool_started("1", "read_note", "a"), cx);
    feed(&chat, tool_ended("1", "read_note", "a", false), cx);
    // A redacted thought streams no text.
    feed(&chat, reasoning(""), cx);
    feed(&chat, text("Found it."), cx);
    // A thought still running when the reply stops is kept.
    feed(&chat, reasoning("And also"), cx);
    chat.update(cx, |chat, cx| chat.stop_by_user(cx));

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with(concat!(
            "```granit-thought 65\nLook it up.\n```\n\n",
            "> [!tool]\n> `read_note(a)`\n\n",
            "```granit-thought 0\n```\n\n",
            "Found it.\n\n",
            "```granit-thought 0\nAnd also\n```\n\n",
        )),
        "{source}"
    );
    assert_eq!(thoughts(&chat, cx).len(), 3);
    settle(&app, cx);
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(rendered.contains("Thought for 1 min 5 s"), "{rendered:?}");

    // The redacted one has nothing to open.
    let redacted = thoughts(&chat, cx)[1];
    click(&app, thought_selector(redacted, ""), cx);
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_thought_open(redacted)));
    assert!(!drawn(&app, thought_selector(redacted, "-reasoning"), cx));

    // A new conversation clears them with the transcript.
    chat.update(cx, |chat, cx| chat.new_conversation(cx));
    assert!(thoughts(&chat, cx).is_empty());
}

/// Rig opens a reasoning part with its first text, and one with none
/// (redacted, or Anthropic's thinking with its display omitted) only as it
/// closes: its first item comes when the thought is over. The label still
/// counts from when the model began, the message's send or a tool's end.
#[gpui::test]
fn a_thought_is_timed_from_when_the_model_began_not_its_first_item(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx)
    });
    let advance = |secs, cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(secs))
    };
    // Twelve seconds of thinking with nothing streamed, then the part
    // opens and closes right before the text.
    advance(12, cx);
    feed(&chat, Ok(AgentStreamItem::Other), cx);
    feed(&chat, reasoning(""), cx);
    feed(&chat, text("Let me look."), cx);
    // A tool, then a streamed thought that starts after a while.
    feed(&chat, Ok(AgentStreamItem::ToolCallOpened), cx);
    feed(&chat, tool_started("1", "read_note", "a"), cx);
    advance(3, cx);
    feed(&chat, tool_ended("1", "read_note", "a", false), cx);
    advance(4, cx);
    feed(&chat, reasoning(""), cx);
    feed(&chat, reasoning("It says"), cx);
    advance(5, cx);
    feed(&chat, reasoning(" 42."), cx);
    advance(2, cx);
    feed(&chat, text("42."), cx);
    chat.update(cx, |chat, cx| chat.stop_by_user(cx));

    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with("```granit-thought 12\n```\n\nLet me look."),
        "{source}"
    );
    assert!(
        source.contains("```granit-thought 11\nIt says 42.\n```\n\n42."),
        "{source}"
    );
    settle(&app, cx);
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(rendered.contains("Thought for 12 s"), "{rendered:?}");
    assert!(rendered.contains("Thought for 11 s"), "{rendered:?}");
}

#[gpui::test]
async fn a_streamed_reply_with_reasoning_ends_its_thought_when_it_finishes(
    cx: &mut TestAppContext,
) {
    let (_dir, app, chat) = start(cx);
    let items = vec![
        reasoning(""),
        reasoning("Only thinking."),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    stream(&app, &chat, items, cx).await;
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.contains("```granit-thought 0\nOnly thinking.\n```\n"),
        "{source}"
    );
    assert_eq!(status(&chat, cx), None);
}

/// A finished reply that used `input` tokens (`cached` of them from the
/// cache) and `output`, with a last request of `context` tokens on a model
/// whose window is `window`.
fn done_with_usage(
    input: u64,
    cached: u64,
    output: u64,
    context: u64,
    window: Option<u64>,
) -> Result<AgentStreamItem, AgentError> {
    Ok(AgentStreamItem::Done(FinishedTurn {
        usage: TurnUsage {
            tokens: TokenCounts {
                input: Some(input),
                cached: Some(cached),
                output: Some(output),
                reasoning: None,
            },
            context: Some(context),
            context_window: window,
            cost: Some(0.21),
        },
        // A finished run always committed its prompt and answer.
        messages: vec![Message::user("hi"), Message::assistant("Reply.")],
    }))
}

/// Stream `items` as a reply of the current agent and wait for the end.
async fn stream_reply(
    app: &App,
    chat: &Entity<ChatPanel>,
    items: Vec<Result<AgentStreamItem, AgentError>>,
    cx: &mut TestAppContext,
) {
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            generation,
            cx,
        );
        chat.take_stream().unwrap()
    });
    cx.executor().allow_parking();
    task.await;
    settle(app, cx);
}

fn meter(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Option<String> {
    cx.read_entity(chat, |chat, _| chat.usage().label())
}

#[gpui::test]
async fn the_meter_follows_the_conversations_usage(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    assert!(!drawn(&app, "chat-usage", cx), "hidden before any reply");

    // A provider that reports no usage leaves it hidden.
    stream_reply(
        &app,
        &chat,
        vec![
            text("Hi."),
            Ok(AgentStreamItem::Done(FinishedTurn::default())),
        ],
        cx,
    )
    .await;
    assert_eq!(meter(&chat, cx), None);
    assert!(!drawn(&app, "chat-usage", cx));

    // Two replies: their counts add up, the context is the last one's.
    stream_reply(
        &app,
        &chat,
        vec![
            text("One."),
            done_with_usage(40_000, 0, 1_000, 30_000, Some(200_000)),
        ],
        cx,
    )
    .await;
    stream_reply(
        &app,
        &chat,
        vec![
            text("Two."),
            done_with_usage(44_200, 40_000, 2_100, 84_200, Some(200_000)),
        ],
        cx,
    )
    .await;
    assert_eq!(meter(&chat, cx).as_deref(), Some("42%"));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.usage().tooltip()),
        [
            "Context: 84.2k of 200k tokens",
            "This conversation: 84.2k in (40.0k cached) · 3.1k out",
            "About $0.42",
        ]
    );
    assert!(drawn(&app, "chat-usage", cx));

    // A stopped reply has no usage: the numbers stay.
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "more".into(), generation, cx);
        chat.on_reply_text("Partial", cx);
        chat.stop_by_user(cx);
    });
    assert_eq!(meter(&chat, cx).as_deref(), Some("42%"));
    // So does a failed one.
    stream_reply(&app, &chat, vec![Err(provider_failure("boom", cx))], cx).await;
    assert_eq!(meter(&chat, cx).as_deref(), Some("42%"));

    // A new conversation starts the meter over.
    chat.update(cx, |chat, cx| chat.new_conversation(cx));
    assert_eq!(meter(&chat, cx), None);
    assert!(!drawn(&app, "chat-usage", cx));

    // A model the catalog does not know shows the tokens.
    stream_reply(
        &app,
        &chat,
        vec![done_with_usage(18_400, 0, 10, 18_400, None)],
        cx,
    )
    .await;
    assert_eq!(meter(&chat, cx).as_deref(), Some("18.4k"));
    assert!(drawn(&app, "chat-usage", cx));
}

#[gpui::test]
async fn a_mode_change_and_a_cave_switch_reset_the_meter(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let full = || vec![done_with_usage(170_000, 0, 10, 170_000, Some(200_000))];
    stream_reply(&app, &chat, full(), cx).await;
    assert_eq!(meter(&chat, cx).as_deref(), Some("85%"));
    assert!(cx.read_entity(&chat, |chat, _| chat.usage().near_limit()));

    let mode = cx.update(|cx| Host::core(cx).lock_config().agent.mode);
    let other_mode = match mode {
        AgentMode::Ask => AgentMode::Agent,
        AgentMode::Agent => AgentMode::Ask,
    };
    chat.update(cx, |chat, cx| chat.select_mode(other_mode, cx));
    cx.run_until_parked();
    assert_eq!(meter(&chat, cx), None, "a mode change starts over");

    stream_reply(&app, &chat, full(), cx).await;
    assert!(meter(&chat, cx).is_some());
    let other = fixture_cave();
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    cx.run_until_parked();
    assert_eq!(meter(&chat, cx), None, "another cave starts over");
}

#[gpui::test]
async fn the_meter_stays_left_of_the_send_button_in_the_narrowest_panel(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    cx.update(|cx| crate::config_ops::update_config(cx, |config| config.agent_panel.width = 240))
        .unwrap();
    stream_reply(
        &app,
        &chat,
        vec![done_with_usage(
            1_500_000,
            0,
            10,
            1_234_567,
            Some(2_000_000),
        )],
        cx,
    )
    .await;
    app.draw(cx);
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let meter = window
        .debug_bounds("chat-usage")
        .expect("the meter is drawn");
    let send = window.debug_bounds("chat-send").expect("the send button");
    assert!(meter.right() <= send.left(), "{meter:?} {send:?}");
    assert!(
        meter.size.width >= px(36.),
        "the bar keeps its width: {meter:?}"
    );
}

#[gpui::test]
async fn after_a_skill_change_the_totals_follow_the_new_agents_history(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let turn = || {
        vec![
            text("Reply."),
            done_with_usage(10_000, 0, 100, 10_000, Some(200_000)),
        ]
    };
    stream_reply(&app, &chat, turn(), cx).await;
    stream_reply(&app, &chat, turn(), cx).await;
    let input =
        |cx: &mut TestAppContext| cx.read_entity(&chat, |chat, _| chat.usage().tokens.input);
    assert_eq!(input(cx), Some(20_000));

    // A new skill resets the agent (its history goes) but leaves the chat.
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    cx.update(|cx| crate::cave_ops::create_agent_doc(crate::events::AgentDocKind::Skill, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| Host::core(cx).agent_generation()) > generation);
    assert!(!cx
        .read_entity(&chat, |chat, _| chat.transcript().to_string())
        .is_empty());

    // The next reply's totals are its own.
    stream_reply(&app, &chat, turn(), cx).await;
    assert_eq!(input(cx), Some(10_000));
    assert_eq!(cx.read_entity(&chat, |chat, _| chat.usage().turns), 1);
}

#[gpui::test]
async fn the_overflow_error_suggests_a_new_conversation(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let overflow = provider_failure("prompt is too long: 214000 tokens > 200000 maximum", cx);
    assert!(
        matches!(overflow, AgentError::ContextOverflow(_)),
        "{overflow:?}"
    );
    stream_reply(&app, &chat, vec![Err(overflow)], cx).await;
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(source.contains("> [!error]"), "{source}");
    assert!(source.contains("Start a new conversation"), "{source}");
    assert!(!source.contains("214000"), "{source}");
}

/// Type `text` into the composer and press Enter, as a person would.
fn type_and_enter(app: &App, chat: &Entity<ChatPanel>, text: &str, cx: &mut TestAppContext) {
    cx.update_window(app.window, |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.set_input(text, window, cx);
            chat.on_enter(window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
}

/// Put `text` in the composer without sending it.
fn type_text(app: &App, chat: &Entity<ChatPanel>, text: &str, cx: &mut TestAppContext) {
    cx.update_window(app.window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_input(text, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

/// [`start`], with a task named `clear` in the cave when `clear_task`.
fn start_with_tasks(
    clear_task: bool,
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, App, Entity<ChatPanel>) {
    let dir = fixture_cave();
    let tasks = dir.path().join(".granit/agent/tasks");
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(
        tasks.join("clean-up.md"),
        "---\ndescription: Tidy a note\n---\n\nTidy it.\n",
    )
    .unwrap();
    if clear_task {
        std::fs::write(
            tasks.join("clear.md"),
            "---\ndescription: Clear the text\n---\n\nMake this clearer: {{ input }}\n",
        )
        .unwrap();
    }
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| Host::core(cx).lock_config().agent.providers.clear());
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    // A listed model, so Enter sends; with no API key the agent then
    // fails to build, after the prompt is made.
    with_model(&chat, "claude-sonnet-4-5", cx);
    chat.update(cx, |chat, cx| {
        chat.set_models(
            vec![granit_types::ModelInfo {
                id: "claude-sonnet-4-5".into(),
                name: None,
            }],
            cx,
        )
    });
    (dir, app, chat)
}

#[gpui::test]
fn clear_alone_starts_a_new_conversation_without_sending_anything(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    chat.update(cx, |chat, cx| chat.submit("Hello".into(), cx));
    cx.run_until_parked();
    cx.update(|cx| {
        Host::core(cx).restore_history(vec![vec![
            Message::user("Hello"),
            Message::assistant("Hi."),
        ]])
    });
    chat.update(cx, |chat, _| chat.last_prompt = None);

    type_and_enter(&app, &chat, "  /clear \n", cx);

    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        "",
        "the transcript is empty, with no /clear bubble"
    );
    assert!(cx.update(|cx| Host::core(cx).history_turns().is_empty()));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        None,
        "nothing went to the model"
    );
    assert_eq!(cx.read_entity(&chat, |chat, cx| chat.input_text(cx)), "");
}

#[gpui::test]
fn clear_stops_a_streaming_reply_like_the_button(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(cx);
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), generation, cx);
        chat.on_reply_text("Partial", cx);
    });
    app.draw(cx);
    // Only the built-ins are offered while the reply runs.
    type_text(&app, &chat, "/", cx);
    assert_eq!(
        cx.read_entity(&chat, |chat, cx| chat.suggested(cx)),
        vec!["clear"]
    );
    // A plain message waits for the reply to end.
    type_and_enter(&app, &chat, "later", cx);
    assert!(cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    assert_eq!(
        cx.read_entity(&chat, |chat, cx| chat.input_text(cx)),
        "later"
    );

    type_and_enter(&app, &chat, "/clear", cx);

    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        ""
    );
    assert!(
        cx.read_entity(&chat, |chat, _| chat.recorded().is_none()),
        "the stopped reply is dropped with the conversation"
    );
    assert_eq!(cx.read_entity(&chat, |chat, cx| chat.input_text(cx)), "");
}

#[gpui::test]
fn clear_with_text_and_no_clear_task_is_a_plain_message(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start_with_tasks(false, cx);
    type_and_enter(&app, &chat, "/clear the notes", cx);
    // No provider: the message fails to send but is shown as typed.
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        Some("/clear the notes".to_string())
    );
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(
        source.starts_with("> [!user]\n> /clear the notes\n"),
        "{source}"
    );
}

#[gpui::test]
fn clear_with_text_runs_a_clear_task_which_clear_alone_shadows(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start_with_tasks(true, cx);
    assert!(cx
        .read_entity(&chat, |chat, _| chat.task_names())
        .contains(&"clear".to_string()));
    type_and_enter(&app, &chat, "/clear the notes", cx);
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string))
            .as_deref()
            .map(str::trim),
        Some("Make this clearer: the notes"),
        "the task is rendered with the rest as its input"
    );

    chat.update(cx, |chat, _| chat.last_prompt = None);
    type_and_enter(&app, &chat, "/clear", cx);
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        None,
        "typed alone, the built-in runs instead of the task"
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        ""
    );
}

#[gpui::test]
fn the_completion_list_offers_clear_beside_the_tasks(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start_with_tasks(true, cx);
    type_text(&app, &chat, "/cl", cx);
    assert_eq!(
        cx.read_entity(&chat, |chat, cx| chat.suggested(cx)),
        vec!["clear", "clean-up"],
        "the built-in first, the task of its name left out"
    );
    app.draw(cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    assert!(window.debug_bounds("chat-command-clear").is_some());
    assert!(window.debug_bounds("chat-task-clean-up").is_some());
    assert!(window.debug_bounds("chat-task-clear").is_none());

    // Picking the built-in completes it; Enter then runs it.
    type_and_enter(&app, &chat, "/cl", cx);
    assert_eq!(
        cx.read_entity(&chat, |chat, cx| chat.input_text(cx)),
        "/clear "
    );
    chat.update(cx, |chat, cx| chat.submit("Hello".into(), cx));
    cx.run_until_parked();
    cx.update_window(app.window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.on_enter(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        ""
    );
}
