//! Headless tests of the composer's model picker: the models are handed to
//! the panel as a listing would (no provider is asked), then the picker is
//! driven with the mouse and the keyboard.

use gpui::{AppContext as _, Entity, TestAppContext};
use granit_types::ModelInfo;

use crate::chat::ChatPanel;
use crate::host::Host;
use crate::tests::{fixture_cave, App};

fn model(id: &str, name: Option<&str>) -> ModelInfo {
    ModelInfo {
        id: id.into(),
        name: name.map(String::from),
    }
}

/// The fixture cave with the chat shown, no provider, and `models` listed
/// in the picker.
fn start(
    models: Vec<ModelInfo>,
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, App, Entity<ChatPanel>) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| Host::core(cx).lock_config().agent.providers.clear());
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    chat.update(cx, |chat, cx| chat.set_models(models, cx));
    cx.run_until_parked();
    app.draw(cx);
    (dir, app, chat)
}

fn models() -> Vec<ModelInfo> {
    vec![
        model(
            "anthropic/claude-sonnet-5.5",
            Some("Anthropic: Claude Sonnet 5.5"),
        ),
        model(
            "anthropic/claude-haiku-5.5",
            Some("Anthropic: Claude Haiku 5.5"),
        ),
        model("openai/gpt-6.2-sol", Some("OpenAI: GPT-6.2 Sol")),
        model("qwen3.5:9b", None),
    ]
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

fn settle(app: &App, cx: &mut TestAppContext) {
    cx.run_until_parked();
    app.draw(cx);
    cx.run_until_parked();
    app.draw(cx);
}

fn is_open(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> bool {
    cx.read_entity(chat, |chat, _| chat.model_picker().is_open())
}

fn shown(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Vec<String> {
    cx.read_entity(chat, |chat, cx| chat.model_picker().shown_ids(cx))
}

fn highlighted(chat: &Entity<ChatPanel>, cx: &mut TestAppContext) -> Option<usize> {
    cx.read_entity(chat, |chat, cx| chat.model_picker().highlighted(cx))
}

fn selected_model(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| Host::core(cx).lock_config().agent.selected_model.clone())
}

fn drawn(app: &App, selector: &'static str, cx: &mut TestAppContext) -> bool {
    gpui::VisualTestContext::from_window(app.window, cx)
        .debug_bounds(selector)
        .is_some()
}

/// Opening puts the focus in the search field; typing filters by name and
/// id, ignoring case; Down and Enter pick a model, which is saved, and the
/// popover closes.
#[gpui::test]
fn typing_filters_the_models_and_the_keyboard_picks_one(cx: &mut TestAppContext) {
    let (dir, app, chat) = start(models(), cx);
    click(&app, "chat-model", cx);
    assert!(is_open(&chat, cx));
    assert!(
        cx.update_window(app.window, |_, window, cx| {
            chat.read(cx).model_picker().search_focused(window, cx)
        })
        .unwrap(),
        "the search field has the focus"
    );
    assert_eq!(shown(&chat, cx).len(), 4, "every model before typing");

    cx.simulate_input(app.window, "CLAUDE");
    settle(&app, cx);
    assert_eq!(
        shown(&chat, cx),
        ["anthropic/claude-sonnet-5.5", "anthropic/claude-haiku-5.5"]
    );
    assert_eq!(highlighted(&chat, cx), Some(0));

    cx.simulate_keystrokes(app.window, "down");
    settle(&app, cx);
    assert_eq!(highlighted(&chat, cx), Some(1));
    cx.simulate_keystrokes(app.window, "enter");
    settle(&app, cx);
    assert_eq!(
        selected_model(cx).as_deref(),
        Some("anthropic/claude-haiku-5.5")
    );
    let saved = granit_core::cave::Cave::open(dir.path().to_path_buf())
        .unwrap()
        .load_config()
        .unwrap();
    assert_eq!(
        saved.agent.selected_model.as_deref(),
        Some("anthropic/claude-haiku-5.5"),
        "the pick is saved"
    );
    assert!(!is_open(&chat, cx), "a pick closes the picker");

    // The id matches too, and the next opening starts without a query.
    click(&app, "chat-model", cx);
    assert_eq!(shown(&chat, cx).len(), 4, "the query is gone");
    cx.simulate_input(app.window, "qwen3.5:");
    settle(&app, cx);
    assert_eq!(shown(&chat, cx), ["qwen3.5:9b"]);
}

/// A click on a row picks its model.
#[gpui::test]
fn a_click_on_a_row_picks_its_model(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(models(), cx);
    click(&app, "chat-model", cx);
    settle(&app, cx);
    click(&app, "chat-model-row-2", cx);
    assert_eq!(selected_model(cx).as_deref(), Some("openai/gpt-6.2-sol"));
    assert!(!is_open(&chat, cx));
}

/// Listing the models again empties the list: an open picker closes, and
/// stays closed (its query gone) when the models arrive.
#[gpui::test]
fn emptying_the_list_closes_the_picker(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(models(), cx);
    click(&app, "chat-model", cx);
    cx.simulate_input(app.window, "son");
    settle(&app, cx);
    assert!(is_open(&chat, cx));

    chat.update(cx, |chat, cx| chat.load_models(cx));
    settle(&app, cx);
    assert!(!is_open(&chat, cx), "no models, no picker");

    chat.update(cx, |chat, cx| chat.set_models(models(), cx));
    settle(&app, cx);
    assert!(!is_open(&chat, cx), "the models arriving do not open it");
    assert!(
        !drawn(&app, "chat-model-row-0", cx),
        "and its popover is not drawn"
    );
    click(&app, "chat-model", cx);
    assert!(is_open(&chat, cx));
    assert_eq!(shown(&chat, cx).len(), 4, "the old query is gone");
}

/// A search that finds nothing says so in one line; Escape closes the
/// picker and changes nothing.
#[gpui::test]
fn no_match_says_so_and_escape_closes(cx: &mut TestAppContext) {
    let (_dir, app, chat) = start(models(), cx);
    click(&app, "chat-model", cx);
    cx.simulate_input(app.window, "zzz");
    settle(&app, cx);
    assert!(shown(&chat, cx).is_empty());
    assert!(drawn(&app, "chat-model-empty", cx), "the empty line");

    cx.simulate_keystrokes(app.window, "escape");
    settle(&app, cx);
    assert!(!is_open(&chat, cx), "Escape closes the picker");
    assert!(!drawn(&app, "chat-model-empty", cx));
    assert_eq!(selected_model(cx), None, "and picks nothing");
}

/// The model in use is highlighted and scrolled into view when the picker
/// opens, far down a long list.
#[gpui::test]
fn the_model_in_use_is_highlighted_and_scrolled_into_view(cx: &mut TestAppContext) {
    let many = (0..50)
        .map(|i| model(&format!("model-{i:02}"), None))
        .collect();
    let (_dir, app, chat) = start(many, cx);
    cx.update(|cx| crate::agent_ops::select_model("model-40".into(), cx))
        .unwrap();
    app.draw(cx);
    click(&app, "chat-model", cx);
    settle(&app, cx);
    assert_eq!(highlighted(&chat, cx), Some(40));
    assert!(drawn(&app, "chat-model-row-40", cx), "the row is in view");
    assert!(
        !drawn(&app, "chat-model-row-0", cx),
        "the top of the list is scrolled away"
    );
}

/// In the narrowest panel a long model name truncates: the button ends
/// before the send button.
#[gpui::test]
fn a_long_model_name_truncates_in_the_narrowest_panel(cx: &mut TestAppContext) {
    let long = "A model with a very long name that would never fit in the footer";
    let (_dir, app, _chat) = start(vec![model("long", Some(long))], cx);
    cx.update(|cx| {
        crate::config_ops::update_config(cx, |config| config.agent_panel.width = 240).unwrap();
        crate::agent_ops::select_model("long".into(), cx).unwrap();
    });
    settle(&app, cx);
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let button = window.debug_bounds("chat-model").expect("the model button");
    let send = window.debug_bounds("chat-send").expect("the send button");
    assert!(button.right() <= send.left(), "{button:?} {send:?}");
}
