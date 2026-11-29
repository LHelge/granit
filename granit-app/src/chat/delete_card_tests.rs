//! Headless tests of the delete confirmation: real agent runs on rig's
//! scripted model (no provider), whose delete tools act on the open cave
//! once the card's Delete is clicked.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AppContext as _, Entity, FocusHandle, Focusable as _, TestAppContext};
use granit_core::agent::Agent;
use granit_types::{AgentConfig, AgentMode};
use rig_agent::test_utils::{MockCompletionModel, MockStreamEvent};

use super::ChatPanel;
use crate::events::{CaveEvent, CaveEvents};
use crate::host::Host;
use crate::tests::{fixture_cave, App};

/// The fixture cave with the chat shown and no provider.
fn start(cx: &mut TestAppContext) -> (tempfile::TempDir, App, Entity<ChatPanel>) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| Host::core(cx).lock_config().agent.providers.clear());
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    (dir, app, chat)
}

/// Start a reply whose model calls `tool(args)`, then says "Done.". Its
/// tools act on the core's cave. Real time passes from here on (tokio).
fn reply_calling(
    chat: &Entity<ChatPanel>,
    tool: &str,
    args: serde_json::Value,
    cx: &mut TestAppContext,
) {
    let model = MockCompletionModel::from_stream_turns([
        vec![
            MockStreamEvent::tool_call("t1", tool, args),
            MockStreamEvent::final_response_with_default_usage(),
        ],
        vec![
            MockStreamEvent::text("Done."),
            MockStreamEvent::final_response_with_default_usage(),
        ],
    ]);
    let (agent, generation) = cx.update(|cx| {
        let core = Host::core(cx);
        let agent = Agent::with_model(
            model,
            core.shared_cave(),
            &AgentConfig::default(),
            "You are a test.",
        );
        (agent, core.agent_generation())
    });
    cx.executor().allow_parking();
    chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { agent.stream_with_history("Delete it", Vec::new()).await },
            "Delete it".into(),
            generation,
            cx,
        )
    });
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

/// Let whatever a cancelled run still does happen.
fn let_it_run(cx: &mut TestAppContext) {
    for _ in 0..10 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn question(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Option<String> {
    cx.read_entity(chat, |chat, _| chat.delete_question())
}

fn transcript(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> String {
    cx.read_entity(chat, |chat, _| chat.transcript().to_string())
}

fn streaming(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> bool {
    cx.read_entity(chat, |chat, _| chat.is_streaming())
}

/// Wait for the card, then draw it.
fn wait_for_card(app: &App, chat: &Entity<ChatPanel>, cx: &mut TestAppContext) {
    wait_until(cx, |cx| question(chat, cx).is_some());
    app.draw(cx);
}

fn drawn(app: &App, selector: &'static str, cx: &mut TestAppContext) -> bool {
    app.draw(cx);
    gpui::VisualTestContext::from_window(app.window, cx)
        .debug_bounds(selector)
        .is_some()
}

fn click(app: &App, selector: &'static str, cx: &mut TestAppContext) {
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    window.run_until_parked();
    app.draw(&mut window);
}

/// The cave events emitted from now on.
fn record_events(cx: &mut TestAppContext) -> (Rc<RefCell<Vec<CaveEvent>>>, gpui::Subscription) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let subscription = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(&CaveEvents::entity(cx), move |_, event: &CaveEvent, _| {
            events.borrow_mut().push(event.clone())
        })
    });
    (events, subscription)
}

/// The composer's focus handle.
fn composer(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> FocusHandle {
    cx.update(|cx| chat.read(cx).input.read(cx).focus_handle(cx))
}

/// The open note's editor's focus handle.
fn editor(app: &App, cx: &mut TestAppContext) -> FocusHandle {
    cx.update(|cx| {
        let editor = app
            .workspace
            .read(cx)
            .note_view()
            .read(cx)
            .editor()
            .cloned();
        editor.expect("a note is open").read(cx).focus_handle(cx)
    })
}

fn focus(app: &App, handle: &FocusHandle, cx: &mut TestAppContext) {
    cx.update_window(app.window, |_, window, cx| window.focus(handle, cx))
        .unwrap();
    app.draw(cx);
}

fn is_focused(app: &App, handle: &FocusHandle, cx: &mut TestAppContext) -> bool {
    cx.update_window(app.window, |_, window, _| handle.is_focused(window))
        .unwrap()
}

fn deny_focused(app: &App, chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> bool {
    cx.update_window(app.window, |_, window, cx| {
        chat.read(cx).deny_focused(window)
    })
    .unwrap()
}

#[gpui::test]
fn the_card_asks_and_delete_deletes(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    let (events, _subscription) = record_events(cx);
    assert!(!drawn(&app, "delete-confirm", cx));

    reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
    wait_for_card(&app, &chat, cx);

    assert_eq!(question(&chat, cx).as_deref(), Some("Delete the note a?"));
    assert!(drawn(&app, "delete-confirm", cx));
    assert!(drawn(&app, "delete-confirm-deny", cx));
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.status()).as_deref(),
        Some("Waiting for you…")
    );
    assert!(dir.path().join("a.md").exists(), "nothing yet");

    click(&app, "delete-confirm-allow", cx);
    assert!(!drawn(&app, "delete-confirm", cx), "answered");
    wait_until(cx, |cx| !streaming(&chat, cx));

    assert!(!dir.path().join("a.md").exists());
    let source = transcript(&chat, cx);
    assert!(source.contains("> `delete_note(a)`\n\nDone."), "{source}");
    assert!(events.borrow().contains(&CaveEvent::NotesChanged));
    assert!(
        cx.update(|cx| crate::cave_ops::read_note("a", cx).is_err()),
        "the cave lost it too"
    );
}

/// The slug of the note open in the main area.
fn open_note(app: &App, cx: &mut TestAppContext) -> Option<String> {
    cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.note_view().read(cx).slug().map(str::to_string)
    })
}

#[gpui::test]
fn the_note_name_opens_the_note_and_the_question_waits(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    assert_eq!(open_note(&app, cx), None);

    reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
    wait_for_card(&app, &chat, cx);
    assert!(drawn(&app, "delete-confirm-note", cx));

    click(&app, "delete-confirm-note", cx);
    let_it_run(cx);
    assert_eq!(open_note(&app, cx).as_deref(), Some("a"), "the note opens");
    assert_eq!(
        question(&chat, cx).as_deref(),
        Some("Delete the note a?"),
        "still asked"
    );
    assert!(drawn(&app, "delete-confirm", cx));
    assert!(streaming(&chat, cx));
    assert!(dir.path().join("a.md").exists());

    click(&app, "delete-confirm-deny", cx);
    wait_until(cx, |cx| !streaming(&chat, cx));
    assert!(dir.path().join("a.md").exists());
}

#[gpui::test]
fn deny_keeps_the_folder_and_says_so(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    std::fs::write(dir.path().join("sub/photo.png"), "png").unwrap();
    reply_calling(
        &chat,
        "delete_folder",
        serde_json::json!({ "path": "sub" }),
        cx,
    );
    wait_for_card(&app, &chat, cx);
    assert_eq!(
        question(&chat, cx).as_deref(),
        Some("Delete the folder sub with 1 note and 1 other file?")
    );
    assert!(!drawn(&app, "delete-confirm-note", cx), "no link");

    click(&app, "delete-confirm-deny", cx);
    wait_until(cx, |cx| !streaming(&chat, cx));

    assert!(dir.path().join("sub/b.md").exists());
    assert!(dir.path().join("sub/photo.png").exists());
    let source = transcript(&chat, cx);
    assert!(
        source.contains("> `delete_folder(sub)` — denied\n\nDone."),
        "{source}"
    );
    assert!(!source.contains("[!error]"), "a denial is no error");
}

#[gpui::test]
fn from_the_chat_deny_takes_the_focus_and_escape_gives_it_back(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    let composer = composer(&chat, cx);
    focus(&app, &composer, cx);

    reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
    wait_for_card(&app, &chat, cx);
    assert!(deny_focused(&app, &chat, cx), "Deny has the focus");

    cx.simulate_keystrokes(app.window, "escape");
    assert_eq!(question(&chat, cx), None);
    app.draw(cx);
    assert!(is_focused(&app, &composer, cx), "back in the composer");
    wait_until(cx, |cx| !streaming(&chat, cx));

    assert!(dir.path().join("a.md").exists());
    assert!(transcript(&chat, cx).contains("`delete_note(a)` — denied"));
}

#[gpui::test]
fn typing_in_a_note_keeps_the_focus_there(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("b".into()), cx)
    });
    cx.run_until_parked();
    app.draw(cx);
    let editor = editor(&app, cx);
    focus(&app, &editor, cx);

    reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
    wait_for_card(&app, &chat, cx);
    app.draw(cx);
    assert!(!deny_focused(&app, &chat, cx));
    assert!(is_focused(&app, &editor, cx), "the note keeps the focus");

    // A key typed in the note does not answer the card.
    cx.simulate_keystrokes(app.window, "space enter");
    assert_eq!(question(&chat, cx).as_deref(), Some("Delete the note a?"));

    click(&app, "delete-confirm-allow", cx);
    assert!(is_focused(&app, &editor, cx), "and has it after the answer");
    wait_until(cx, |cx| !streaming(&chat, cx));
    assert!(!dir.path().join("a.md").exists());
}

#[gpui::test]
fn a_question_shows_a_hidden_chat(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let visible = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| workspace.chat_visible())
    };
    assert!(!visible(cx));

    reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
    wait_for_card(&app, &chat, cx);
    assert!(visible(cx), "shown for the question");
    assert!(drawn(&app, "delete-confirm", cx));

    click(&app, "delete-confirm-allow", cx);
    wait_until(cx, |cx| !streaming(&chat, cx));
    assert!(!dir.path().join("a.md").exists());
}

#[gpui::test]
fn a_reply_ended_while_asking_deletes_nothing(cx: &mut TestAppContext) {
    let stops: [fn(&mut ChatPanel, &mut gpui::Context<ChatPanel>); 3] = [
        |chat, cx| chat.stop_by_user(cx),
        |chat, cx| chat.new_conversation(cx),
        |chat, cx| chat.select_mode(AgentMode::Ask, cx),
    ];
    for stop in stops {
        let (dir, app, chat) = start(cx);
        reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
        wait_for_card(&app, &chat, cx);

        chat.update(cx, stop);
        assert_eq!(question(&chat, cx), None, "the card goes");
        assert!(!drawn(&app, "delete-confirm", cx));
        assert!(!streaming(&chat, cx));
        let_it_run(cx);
        assert!(dir.path().join("a.md").exists());
    }
}

#[gpui::test]
fn a_cave_switch_while_asking_deletes_nothing(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(cx);
    reply_calling(&chat, "delete_note", serde_json::json!({ "slug": "a" }), cx);
    wait_for_card(&app, &chat, cx);

    let other = fixture_cave();
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    let other_path = other.path().to_path_buf();
    wait_until(cx, |cx| {
        cx.update(|cx| Host::cave_path(cx)) == Some(other_path.clone())
    });

    assert_eq!(question(&chat, cx), None, "the card goes");
    assert!(!drawn(&app, "delete-confirm", cx));
    assert!(!streaming(&chat, cx));
    let_it_run(cx);
    assert!(dir.path().join("a.md").exists());
    assert!(other.path().join("a.md").exists(), "nor in the new cave");
}
