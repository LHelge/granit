//! Headless tests of the saved conversation: a cave's chat comes back when
//! the cave opens again (`chat_ops`, `.granit/conversation.json`). Replies
//! are canned streams or rig's scripted model; no provider is asked.

use std::path::Path;
use std::time::Duration;

use gpui::{AppContext as _, Entity, EntityInputHandler as _, TestAppContext};
use granit_core::agent::{
    Agent, AgentError, AgentStream, AgentStreamItem, FinishedTurn, Message, TokenCounts, TurnUsage,
};
use granit_core::cave::conversation::{
    conversation_path, save_conversation, HeldWith, SavedConversation,
};
use granit_core::cave::Cave;
use granit_types::AgentConfig;
use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

use super::ChatPanel;
use crate::host::{Host, HostOptions};
use crate::tests::{fixture_cave, App};
use crate::workspace::StartupCave;

/// Open the cave at `dir` with conversations saved (or not) and the chat
/// shown. The default config's local Ollama is selected but never asked:
/// models are not listed, and replies come from canned streams or an agent
/// a test installs.
fn start(dir: &Path, save: bool, cx: &mut TestAppContext) -> (App, Entity<ChatPanel>) {
    let options = HostOptions {
        save_conversation: save,
        ..HostOptions::default()
    };
    let app = App::start(options, StartupCave::Open(dir.to_path_buf()), cx);
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    (app, chat)
}

/// Install an agent over rig's scripted `model` in the core, as
/// `ensure_agent` would build one.
fn install_agent(model: MockCompletionModel, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let core = Host::core(cx);
        let agent = Agent::with_model(
            model,
            core.shared_cave(),
            &AgentConfig::default(),
            "You are a test.",
        );
        core.install_agent(agent);
    });
}

fn text(chunk: &str) -> Result<AgentStreamItem, AgentError> {
    Ok(AgentStreamItem::Text(chunk.to_string()))
}

/// The turn the canned reply finishes with.
fn first_turn() -> Vec<Message> {
    vec![
        Message::user("Hi there"),
        Message::assistant("Hello there, see a."),
    ]
}

/// Stream a canned reply (a thought, then text with a link) that finishes
/// with [`first_turn`] and some usage, and wait for its end.
async fn canned_reply(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) {
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    chat.update(cx, |chat, cx| {
        let shown = chat.transcript.push_user("Hi there");
        chat.push_view(shown, cx);
    });
    let items = vec![
        Ok(AgentStreamItem::Reasoning("Let me think.".into())),
        text("Hello there, see [[a]]."),
        Ok(AgentStreamItem::Done(FinishedTurn {
            messages: first_turn(),
            usage: TurnUsage {
                tokens: TokenCounts {
                    input: Some(500),
                    output: Some(20),
                    ..TokenCounts::default()
                },
                context: Some(500),
                context_window: Some(10_000),
                cost: None,
            },
        })),
    ];
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "Hi there".into(),
            generation,
            cx,
        );
        chat.take_stream().unwrap()
    });
    cx.executor().allow_parking();
    task.await;
    cx.run_until_parked();
}

/// Open the cave at `path` in the running app and let it settle.
fn open(app: &App, path: &Path, cx: &mut TestAppContext) {
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(path.to_path_buf(), cx)
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)).as_deref(),
        Some(path),
        "the cave opened"
    );
}

fn transcript(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> String {
    cx.read_entity(chat, |chat, _| chat.transcript().to_string())
}

/// Let tokio work finish until `done` holds (real time passes).
fn wait_until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out");
}

#[gpui::test]
async fn a_conversation_is_back_when_the_cave_opens_again(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let (app, chat) = start(dir.path(), true, cx);
    install_agent(
        MockCompletionModel::from_stream_turns(Vec::<Vec<_>>::new()),
        cx,
    );
    canned_reply(&chat, cx).await;

    let saved_transcript = transcript(&chat, cx);
    assert!(
        saved_transcript.contains("```granit-thought"),
        "{saved_transcript}"
    );
    let saved_usage = cx.read_entity(&chat, |chat, _| *chat.usage());
    assert!(
        conversation_path(dir.path()).is_file(),
        "saved after the turn"
    );

    // Another cave shows its own (empty) chat; this cave's comes back.
    open(&app, other.path(), cx);
    assert_eq!(transcript(&chat, cx), "");
    open(&app, dir.path(), cx);
    app.draw(cx);
    cx.run_until_parked();
    app.draw(cx);

    assert_eq!(transcript(&chat, cx), saved_transcript, "shown as it was");
    let thoughts = cx.read_entity(&chat, |chat, _| chat.thoughts());
    assert_eq!(thoughts.len(), 1);
    assert!(
        !cx.read_entity(&chat, |chat, _| chat.is_thought_open(thoughts[0])),
        "its thought is closed"
    );
    // The view draws the thought's line at the offset the transcript found
    // again, so a click on it opens it.
    let line: &'static str = Box::leak(format!("chat-thought-{}", thoughts[0]).into_boxed_str());
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds(line)
        .expect("the thought's line is drawn");
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    window.run_until_parked();
    assert!(cx.read_entity(&chat, |chat, _| chat.is_thought_open(thoughts[0])));
    let rendered = cx.read_entity(&chat, |chat, cx| chat.rendered_text(cx));
    assert!(rendered.contains("Hello there, see a."), "{rendered:?}");
    let resolved = cx.read_entity(&chat, |chat, _| chat.link_targets().get("a").cloned());
    assert_eq!(
        resolved,
        Some(granit_core::cave::ResolvedLink::note("a")),
        "its links resolve in the cave"
    );
    let (usage, generation) = cx.read_entity(&chat, |chat, cx| {
        (*chat.usage(), Host::core(cx).agent_generation())
    });
    assert_eq!(usage.tokens, saved_usage.tokens);
    assert_eq!(usage.context, saved_usage.context);
    assert_eq!(
        usage.generation,
        Some(generation),
        "the next reply adds to it"
    );
    assert_eq!(
        cx.update(|cx| Host::core(cx).history_turns()),
        vec![first_turn()],
        "the history waits for the agent"
    );

    // A follow-up message sends that history to the model.
    let model = MockCompletionModel::from_stream_turns([vec![
        MockStreamEvent::text("Again."),
        MockStreamEvent::final_response_with_default_usage(),
    ]]);
    install_agent(model.clone(), cx);
    chat.update(cx, |chat, cx| chat.submit("More".into(), cx));
    wait_until(cx, |cx| {
        !cx.read_entity(&chat, |chat, _| chat.is_streaming())
    });
    let requests = model.requests();
    let sent = format!("{:?}", requests.last().unwrap().chat_history);
    assert!(sent.contains("Hi there"), "{sent}");
    assert!(sent.contains("Hello there, see a."), "{sent}");
    let turns = cx.update(|cx| Host::core(cx).history_turns());
    assert_eq!(turns.len(), 2, "the follow-up is added to it");

    // And that is saved too.
    cx.update(crate::chat_ops::flush);
    let saved = std::fs::read_to_string(conversation_path(dir.path())).unwrap();
    assert!(saved.contains("Again."), "{saved}");
}

/// The RAG index arrives seconds after a cave opens, and the core then
/// rebuilds the agent with it (`refresh_agent`, as `CoreState::build_vector_index`
/// does): the restored conversation must survive that, in the agent, the
/// meter and the saved file.
#[gpui::test]
async fn a_restored_conversation_survives_the_index_arriving(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let (app, chat) = start(dir.path(), true, cx);
    install_agent(
        MockCompletionModel::from_stream_turns(Vec::<Vec<_>>::new()),
        cx,
    );
    canned_reply(&chat, cx).await;
    open(&app, other.path(), cx);
    open(&app, dir.path(), cx);
    let saved_usage = cx.read_entity(&chat, |chat, _| *chat.usage());
    let generation = cx.update(|cx| Host::core(cx).agent_generation());

    // The index arrives before any agent is built, then again after one
    // was (a rebuild), with a cave event in between that re-saves when
    // the generation moved.
    cx.update(|cx| Host::core(cx).refresh_agent());
    install_agent(
        MockCompletionModel::from_stream_turns(Vec::<Vec<_>>::new()),
        cx,
    );
    cx.update(|cx| Host::core(cx).refresh_agent());
    cx.update(|cx| crate::events::CaveEvents::emit(crate::events::CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    cx.update(crate::chat_ops::flush);
    assert_eq!(
        cx.update(|cx| Host::core(cx).agent_generation()),
        generation
    );
    assert_eq!(
        cx.update(|cx| Host::core(cx).history_turns()),
        vec![first_turn()]
    );
    let file = std::fs::read_to_string(conversation_path(dir.path())).unwrap();
    assert!(
        file.contains("\"Hi there\""),
        "the file keeps its history: {file}"
    );

    // The agent built with the index gets the history and sends it.
    let model = MockCompletionModel::from_stream_turns([vec![
        MockStreamEvent::text("Again."),
        MockStreamEvent::final_response_with_default_usage(),
    ]]);
    install_agent(model.clone(), cx);
    chat.update(cx, |chat, cx| chat.submit("More".into(), cx));
    wait_until(cx, |cx| {
        !cx.read_entity(&chat, |chat, _| chat.is_streaming())
    });
    let sent = format!("{:?}", model.requests().last().unwrap().chat_history);
    assert!(sent.contains("Hello there, see a."), "{sent}");
    let usage = cx.read_entity(&chat, |chat, _| *chat.usage());
    assert_eq!(usage.generation, Some(generation));
    assert!(
        usage.tokens.input.unwrap_or(0) >= saved_usage.tokens.input.unwrap(),
        "the meter goes on from its totals: {usage:?}"
    );
    cx.update(crate::chat_ops::flush);
    let file = std::fs::read_to_string(conversation_path(dir.path())).unwrap();
    assert!(
        file.contains("\"Hi there\"") && file.contains("Again."),
        "{file}"
    );
}

#[gpui::test]
async fn a_conversation_of_another_model_is_dropped(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let (app, chat) = start(dir.path(), true, cx);
    canned_reply(&chat, cx).await;
    open(&app, other.path(), cx);
    assert!(conversation_path(dir.path()).is_file());

    // The model is changed by hand in the closed cave's config.
    let cave = Cave::open(dir.path().to_path_buf()).unwrap();
    let mut config = cave.load_config().unwrap();
    config.agent.selected_model = Some("another-model".into());
    cave.save_config(&config).unwrap();

    open(&app, dir.path(), cx);
    assert_eq!(transcript(&chat, cx), "");
    assert!(cx.update(|cx| Host::core(cx).history_turns()).is_empty());
    assert!(
        !conversation_path(dir.path()).exists(),
        "and its file deleted"
    );
}

#[gpui::test]
fn a_corrupt_conversation_is_ignored_and_removed(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let path = conversation_path(dir.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ \"version\": 1, \"transcript\": ").unwrap();

    let (_app, chat) = start(dir.path(), true, cx);
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)).as_deref(),
        Some(dir.path()),
        "the cave opens all the same"
    );
    assert_eq!(transcript(&chat, cx), "");
    assert!(!path.exists());
}

#[gpui::test]
async fn new_conversation_deletes_the_saved_one(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let (_app, chat) = start(dir.path(), true, cx);
    canned_reply(&chat, cx).await;
    assert!(conversation_path(dir.path()).is_file());

    chat.update(cx, |chat, cx| chat.new_conversation(cx));
    cx.run_until_parked();
    assert!(!conversation_path(dir.path()).exists());
}

#[gpui::test]
async fn clear_typed_in_the_composer_deletes_the_saved_one(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let (app, chat) = start(dir.path(), true, cx);
    canned_reply(&chat, cx).await;
    assert!(conversation_path(dir.path()).is_file());
    assert!(!cx.update(|cx| Host::core(cx).history_turns().is_empty()));

    cx.update_window(app.window, |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.set_input("/clear", window, cx);
            chat.on_enter(window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!conversation_path(dir.path()).exists());
    assert_eq!(transcript(&chat, cx), "");
    assert!(cx.update(|cx| Host::core(cx).history_turns().is_empty()));
}

#[gpui::test]
async fn a_mode_change_deletes_the_saved_one(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let (_app, chat) = start(dir.path(), true, cx);
    canned_reply(&chat, cx).await;
    assert!(conversation_path(dir.path()).is_file());

    chat.update(cx, |chat, cx| {
        chat.select_mode(granit_types::AgentMode::Ask, cx)
    });
    cx.run_until_parked();
    assert!(!conversation_path(dir.path()).exists());
}

#[gpui::test]
fn a_cave_switch_mid_reply_saves_what_arrived_for_the_old_cave(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let (app, chat) = start(dir.path(), true, cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text("Partial", cx);
    });
    open(&app, other.path(), cx);

    let saved = std::fs::read_to_string(conversation_path(dir.path())).unwrap();
    assert!(saved.contains("Partial"), "{saved}");
    assert!(!conversation_path(other.path()).exists());
}

/// Give the cave at `dir` a saved conversation of its own, held with the
/// default config, and return the file's contents.
fn seed_conversation(dir: &Path, transcript: &str) -> String {
    std::fs::create_dir_all(dir.join(".granit")).unwrap();
    let saved = SavedConversation::new(
        HeldWith::of(&AgentConfig::default()).unwrap(),
        transcript.into(),
        Vec::new(),
        Default::default(),
    );
    save_conversation(dir, &saved).unwrap();
    std::fs::read_to_string(conversation_path(dir)).unwrap()
}

const OTHER_TRANSCRIPT: &str = "> [!user]\n> The other cave's own\n\n";

/// Switch to `other` and, while it is being prepared, run `meanwhile`: what
/// the switch then writes for the old cave runs right before the core
/// installs `other`, and its events reach the chat after that.
fn switch_with(
    app: &App,
    other: &Path,
    meanwhile: impl FnOnce(&mut gpui::Window, &mut gpui::App),
    cx: &mut TestAppContext,
) {
    cx.update_window(app.window, |_, window, cx| {
        app.workspace.update(cx, |workspace, cx| {
            workspace.open_cave(other.to_path_buf(), cx)
        });
        meanwhile(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| Host::cave_path(cx)).as_deref(), Some(other));
}

#[gpui::test]
async fn a_note_edited_during_a_switch_leaves_the_other_caves_conversation(
    cx: &mut TestAppContext,
) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let other_file = seed_conversation(other.path(), OTHER_TRANSCRIPT);
    let (app, chat) = start(dir.path(), true, cx);
    // With a history, so a save made after the switch would differ.
    install_agent(
        MockCompletionModel::from_stream_turns(Vec::<Vec<_>>::new()),
        cx,
    );
    canned_reply(&chat, cx).await;
    let own_file = std::fs::read_to_string(conversation_path(dir.path())).unwrap();
    assert!(own_file.contains("Hi there"), "{own_file}");
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("b".into()), cx)
    });
    app.draw(cx);
    let editor = cx
        .read_entity(&app.workspace, |workspace, cx| {
            workspace.note_view().read(cx).editor().cloned()
        })
        .expect("the editor is installed");

    // The note's edit is written before the other cave is installed, and
    // announced after.
    switch_with(
        &app,
        other.path(),
        |window, cx| {
            editor.update(cx, |editor, cx| {
                let end = editor.text().len();
                editor.set_cursor(end, cx);
                editor.replace_text_in_range(None, "late", window, cx);
            });
        },
        cx,
    );
    cx.update(crate::chat_ops::flush);

    assert_eq!(
        std::fs::read_to_string(dir.path().join("sub/b.md")).unwrap(),
        "# B\nlate"
    );
    assert_eq!(
        std::fs::read_to_string(conversation_path(other.path())).unwrap(),
        other_file,
        "the other cave keeps its own conversation"
    );
    assert_eq!(transcript(&chat, cx), OTHER_TRANSCRIPT, "and shows it");
    assert_eq!(
        std::fs::read_to_string(conversation_path(dir.path())).unwrap(),
        own_file,
        "this cave's stays saved for it"
    );
}

#[gpui::test]
async fn an_agent_setting_flushed_during_a_switch_leaves_the_other_caves_conversation(
    cx: &mut TestAppContext,
) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let other_file = seed_conversation(other.path(), OTHER_TRANSCRIPT);
    let (app, chat) = start(dir.path(), true, cx);
    canned_reply(&chat, cx).await;
    let own_file = std::fs::read_to_string(conversation_path(dir.path())).unwrap();

    // Typed while the other cave is prepared: committed right before it is
    // installed, its `ConfigEvent { agent }` heard after.
    switch_with(
        &app,
        other.path(),
        |_, cx| crate::config_ops::edit_config(cx, |config| config.agent.max_history = 42),
        cx,
    );
    cx.update(crate::chat_ops::flush);

    assert_eq!(
        Cave::open(dir.path().to_path_buf())
            .unwrap()
            .load_config()
            .unwrap()
            .agent
            .max_history,
        42,
        "the edit went to the old cave"
    );
    assert_eq!(
        std::fs::read_to_string(conversation_path(other.path())).unwrap(),
        other_file,
        "the other cave's conversation is not deleted"
    );
    assert_eq!(transcript(&chat, cx), OTHER_TRANSCRIPT);
    assert_eq!(
        std::fs::read_to_string(conversation_path(dir.path())).unwrap(),
        own_file,
        "this cave's stays saved for it"
    );
}

/// What the window's close and the app's quit run: the reply stops and the
/// conversation is on disk before they return.
#[gpui::test]
fn leaving_mid_reply_writes_what_arrived_at_once(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let (_app, chat) = start(dir.path(), true, cx);
    chat.update(cx, |chat, cx| {
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
        chat.on_reply_text("Partial", cx);
        chat.leave(cx);
        assert!(!chat.is_streaming());
    });
    let saved = std::fs::read_to_string(conversation_path(dir.path())).unwrap();
    assert!(saved.contains("Partial"), "{saved}");
}

#[gpui::test]
async fn without_the_option_nothing_is_saved(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let (_app, chat) = start(dir.path(), false, cx);
    canned_reply(&chat, cx).await;
    cx.update(crate::chat_ops::flush);
    assert!(!conversation_path(dir.path()).exists());
}
