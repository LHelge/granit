//! Headless window tests of the sidebar panels against a fixture cave:
//! switching tabs, the todos (opening and toggling), the tags, the search,
//! the calendar of daily notes, the templates, the favorites, and the
//! agent's skills and tasks.

use std::path::Path;

use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler as _, TestAppContext, VisualTestContext,
    Window,
};

use super::{
    AgentFilesPanel, CalendarPanel, FavoritesPanel, SearchPanel, SidebarTab, TagsPanel,
    TemplatesPanel, TodosPanel,
};
use crate::events::{AgentDocKind, CaveEvent, CaveEvents};
use crate::host::Host;
use crate::tests::App;
use granit_core::calendar::{today_slug, Month};

const NOTE_A: &str =
    "---\ntags: [work, home]\n---\n# A\n\n- [ ] buy milk\n- [x] paid rent\nThe needle is here.\n";
const NOTE_B: &str = "---\ntags: [work]\n---\n# B\n- [ ] call Bob\nanother Needle\n";

/// A cave with two tagged notes with todos and one daily note.
fn panel_cave() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), NOTE_A).unwrap();
    std::fs::create_dir_all(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/b.md"), NOTE_B).unwrap();
    std::fs::create_dir_all(dir.path().join("Daily")).unwrap();
    std::fs::write(dir.path().join("Daily/2026-11-02.md"), "# Monday\n").unwrap();
    dir
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

/// Run `f` on a panel with the window, then let effects settle.
fn update<T: 'static, R>(
    app: &App,
    panel: &Entity<T>,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
) -> R {
    let result = cx
        .update_window(app.window, |_, window, cx| {
            panel.update(cx, |panel, cx| f(panel, window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    result
}

fn show(app: &App, tab: SidebarTab, cx: &mut TestAppContext) {
    app.update_workspace(cx, |workspace, cx| workspace.show_tab(tab, cx));
}

fn todos(app: &App, cx: &mut TestAppContext) -> Entity<TodosPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.todos().clone())
}

fn tags(app: &App, cx: &mut TestAppContext) -> Entity<TagsPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.tags().clone())
}

fn search(app: &App, cx: &mut TestAppContext) -> Entity<SearchPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.search().clone())
}

fn calendar(app: &App, cx: &mut TestAppContext) -> Entity<CalendarPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.calendar().clone())
}

fn todo_rows(app: &App, cx: &mut TestAppContext) -> Vec<String> {
    let panel = todos(app, cx);
    cx.read_entity(&panel, |panel, cx| panel.visible_rows(cx))
}

fn search_rows(app: &App, cx: &mut TestAppContext) -> Vec<String> {
    let panel = search(app, cx);
    cx.read_entity(&panel, |panel, cx| panel.visible_rows(cx))
}

/// The caret offset in the open note's editor.
fn cursor(app: &App, cx: &mut TestAppContext) -> usize {
    let view = cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone());
    let editor = cx
        .read_entity(&view, |view, _| view.editor().cloned())
        .expect("the editor is installed");
    cx.read_entity(&editor, |editor, _| editor.cursor())
}

/// Let the debounced search run.
fn settle_search(cx: &mut TestAppContext) {
    cx.executor().advance_clock(super::search::SEARCH_DELAY * 4);
    cx.run_until_parked();
}

#[gpui::test]
fn the_selected_tab_is_the_sidebar_panel(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    app.draw(cx);
    for tab in SidebarTab::ALL {
        show(&app, tab, cx);
        let shown = cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab());
        assert_eq!(shown, tab);
        app.draw(cx);
    }
}

#[gpui::test]
fn the_search_key_shows_the_search_panel(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    app.draw(cx);
    cx.simulate_keystrokes(app.window, crate::workspace::SEARCH_NOTES_KEY);
    cx.run_until_parked();
    let shown = cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab());
    assert_eq!(shown, SidebarTab::Search);
    app.draw(cx);
}

#[gpui::test]
fn todos_list_open_tasks_by_note_and_open_a_todo_at_its_line(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Todos, cx);

    assert_eq!(
        todo_rows(&app, cx),
        ["a", "[ ] buy milk", "b", "[ ] call Bob", "Completed (1)"]
    );
    let panel = todos(&app, cx);
    update(&app, &panel, cx, |panel, _, cx| panel.click_row(4, cx));
    assert_eq!(
        todo_rows(&app, cx),
        [
            "a",
            "[ ] buy milk",
            "b",
            "[ ] call Bob",
            "Completed (1)",
            "a",
            "[x] paid rent"
        ]
    );
    app.draw(cx);

    update(&app, &panel, cx, |panel, _, cx| panel.click_row(3, cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
    // `call Bob` is body line 1, after `# B\n`.
    assert_eq!(cursor(&app, cx), "# B\n".len());

    update(&app, &panel, cx, |panel, _, cx| panel.click_row(0, cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("a"));
}

#[gpui::test]
fn toggling_a_todo_edits_its_note_and_refreshes_the_list(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Todos, cx);
    let panel = todos(&app, cx);

    update(&app, &panel, cx, |panel, _, cx| panel.click_checkbox(1, cx));

    let saved = read(dir.path(), "a.md");
    assert!(saved.starts_with("---\ntags: [work, home]\n"), "{saved}");
    assert!(saved.ends_with("---\n# A\n\n- [x] buy milk\n- [x] paid rent\nThe needle is here.\n"));
    assert_eq!(todo_rows(&app, cx), ["b", "[ ] call Bob", "Completed (2)"]);
}

#[gpui::test]
fn a_click_just_beside_the_checkbox_ticks_the_todo(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Todos, cx);
    app.draw(cx);
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let hit = window
        .debug_bounds("todo-hit-1")
        .expect("the todo's checkbox is drawn");
    assert!(hit.size.width >= gpui::px(20.) && hit.size.height >= gpui::px(20.));
    // The corner of the square, outside the box drawn in its middle.
    let corner = hit.origin + gpui::point(gpui::px(1.), gpui::px(1.));
    window.simulate_click(corner, gpui::Modifiers::default());
    window.run_until_parked();

    assert!(read(dir.path(), "a.md").contains("- [x] buy milk"));
    assert_eq!(app.active_note(&mut window), None, "the note did not open");
}

#[gpui::test]
fn toggling_a_todo_of_the_open_note_keeps_its_pending_edits(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    show(&app, SidebarTab::Todos, cx);
    let panel = todos(&app, cx);

    // Two lines typed above the todos and not saved yet move them down.
    let view = cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone());
    let editor = cx
        .read_entity(&view, |view, _| view.editor().cloned())
        .unwrap();
    update(&app, &editor, cx, |editor, window, cx| {
        editor.set_cursor("# A\n\n".len(), cx);
        editor.replace_text_in_range(None, "typed\n\n", window, cx);
    });
    update(&app, &panel, cx, |panel, _, cx| panel.click_checkbox(1, cx));

    let saved = read(dir.path(), "a.md");
    assert!(
        saved.ends_with("# A\n\ntyped\n\n- [x] buy milk\n- [x] paid rent\nThe needle is here.\n"),
        "{saved}"
    );
    let shown = app.shown_body(cx).unwrap();
    assert!(
        shown.contains("typed\n\n- [x] buy milk"),
        "the editor reloaded: {shown}"
    );
    let error = cx.read_entity(&panel, |panel, _| panel.error().cloned());
    assert_eq!(error, None);
}

#[gpui::test]
fn a_hidden_todos_panel_refreshes_when_shown(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Todos, cx);
    show(&app, SidebarTab::Notes, cx);

    // An agent tool adds a todo while the panel is hidden.
    std::fs::write(dir.path().join("sub/b.md"), "- [ ] new\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    assert_eq!(todo_rows(&app, cx)[2], "b", "not rerun while hidden");
    assert_eq!(todo_rows(&app, cx)[3], "[ ] call Bob");

    show(&app, SidebarTab::Todos, cx);
    assert_eq!(
        todo_rows(&app, cx),
        ["a", "[ ] buy milk", "b", "[ ] new", "Completed (1)"]
    );
}

#[gpui::test]
fn tags_list_their_counts_and_a_selected_tag_lists_its_notes(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Tags, cx);
    let panel = tags(&app, cx);
    let rows = |cx: &mut TestAppContext| cx.read_entity(&panel, |panel, cx| panel.visible_rows(cx));

    assert_eq!(rows(cx), ["home (1)", "work (2)"]);
    update(&app, &panel, cx, |panel, _, cx| panel.click_row(1, cx));
    assert_eq!(rows(cx), ["home (1)", "work (2)", "  a", "  b"]);
    app.draw(cx);

    update(&app, &panel, cx, |panel, _, cx| panel.click_row(3, cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));

    // Another tag replaces the expanded one; a click on it folds it.
    update(&app, &panel, cx, |panel, _, cx| panel.click_row(0, cx));
    assert_eq!(rows(cx), ["home (1)", "  a", "work (2)"]);
    update(&app, &panel, cx, |panel, _, cx| panel.click_row(0, cx));
    assert_eq!(rows(cx), ["home (1)", "work (2)"]);

    // A tag added by a save shows up.
    std::fs::write(dir.path().join("sub/b.md"), "---\ntags: [new]\n---\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), ["home (1)", "new (1)", "work (1)"]);
}

#[gpui::test]
fn search_results_follow_the_query_and_open_the_note_at_the_match(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Search, cx);
    let panel = search(&app, cx);
    assert!(search_rows(&app, cx).is_empty());
    app.draw(cx);

    update(&app, &panel, cx, |panel, window, cx| {
        panel.set_query("needle", window, cx)
    });
    settle_search(cx);
    assert_eq!(
        search_rows(&app, cx),
        [
            "a (1)",
            "  The needle is here.",
            "b (1)",
            "  another Needle"
        ]
    );
    app.draw(cx);

    // Typing more narrows the results.
    update(&app, &panel, cx, |panel, window, cx| {
        panel.set_query("another needle", window, cx)
    });
    settle_search(cx);
    assert_eq!(search_rows(&app, cx), ["b (1)", "  another Needle"]);

    update(&app, &panel, cx, |panel, _, cx| panel.click_row(1, cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
    assert_eq!(cursor(&app, cx), "# B\n- [ ] call Bob\n".len());

    // A save that adds a match reruns the query.
    std::fs::write(dir.path().join("a.md"), "Another needle\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    settle_search(cx);
    assert_eq!(
        search_rows(&app, cx),
        ["a (1)", "  Another needle", "b (1)", "  another Needle"]
    );

    update(&app, &panel, cx, |panel, window, cx| {
        panel.set_query("", window, cx)
    });
    settle_search(cx);
    assert!(search_rows(&app, cx).is_empty());
}

#[gpui::test]
fn opening_a_note_from_a_panel_closes_the_settings(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Tags, cx);
    let workspace = app.workspace.clone();
    cx.update_window(app.window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    let open = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| {
            workspace.settings().is_some()
        })
    };
    assert!(open(cx));

    let panel = tags(&app, cx);
    update(&app, &panel, cx, |panel, _, cx| panel.click_row(1, cx));
    update(&app, &panel, cx, |panel, _, cx| panel.click_row(2, cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("a"));
    assert!(!open(cx), "the note replaces the settings");
    app.draw(cx);
}

#[gpui::test]
fn a_rerun_for_an_old_query_does_not_bring_its_results_back(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Search, cx);
    let panel = search(&app, cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.set_query("needle", window, cx)
    });
    settle_search(cx);
    assert!(!search_rows(&app, cx).is_empty());

    // A cave change reruns "needle"; the box is cleared before it finishes.
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    update(&app, &panel, cx, |panel, window, cx| {
        panel.set_query("", window, cx)
    });
    settle_search(cx);
    assert!(search_rows(&app, cx).is_empty());
}

#[gpui::test]
fn the_calendar_marks_daily_notes_and_opens_or_creates_a_day(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    let panel = calendar(&app, cx);
    let shown = cx.read_entity(&panel, |panel, _| panel.month());
    assert_eq!(shown, Month::current(), "the calendar starts at this month");

    let november = Month::new(2026, 11).unwrap();
    update(&app, &panel, cx, |panel, _, cx| {
        panel.show_month(november, cx)
    });
    let marked = cx.read_entity(&panel, |panel, _| panel.marked_days());
    assert_eq!(marked, ["2026-11-02"]);
    app.draw(cx);

    // An existing day opens.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.open_day("2026-11-02", cx)
    });
    assert_eq!(app.active_note(cx).as_deref(), Some("2026-11-02"));
    assert_eq!(app.shown_body(cx).as_deref(), Some("# Monday\n"));

    // A missing day is created in the daily-note folder and opens.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.open_day("2026-11-20", cx)
    });
    assert_eq!(app.active_note(cx).as_deref(), Some("2026-11-20"));
    assert!(dir.path().join("Daily/2026-11-20.md").exists());
    let marked = cx.read_entity(&panel, |panel, _| panel.marked_days());
    assert_eq!(marked, ["2026-11-02", "2026-11-20"]);
    let explorer_rows = app.rows(cx);
    assert!(
        explorer_rows.contains(&"Daily".to_string()),
        "{explorer_rows:?}"
    );
    app.draw(cx);

    // A day that is no date is refused and the error shown.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.open_day("../escape", cx)
    });
    let error = cx.read_entity(&panel, |panel, _| panel.error().cloned());
    assert!(error.is_some_and(|error| error.contains("invalid daily-note date")));
    assert_eq!(app.active_note(cx).as_deref(), Some("2026-11-20"));
    app.draw(cx);
}

#[gpui::test]
fn todays_daily_note_comes_from_the_template(cx: &mut TestAppContext) {
    let dir = panel_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(
        dir.path().join(".granit/templates/day.md"),
        "# {{ date }}\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| {
        Host::core(cx).lock_config().daily_note_template_slug = Some("day".into());
    });

    let meta = cx
        .update(|cx| crate::cave_ops::open_daily_note(None, cx))
        .unwrap();
    cx.run_until_parked();

    let today = today_slug();
    assert_eq!(meta.slug, today);
    let body = cx
        .update(|cx| crate::cave_ops::read_note(&today, cx))
        .unwrap()
        .content;
    assert_eq!(body, format!("# {today}\n"));
    let panel = calendar(&app, cx);
    let marked = cx.read_entity(&panel, |panel, _| panel.marked_days());
    assert!(marked.contains(&today), "{marked:?}");
}

#[gpui::test]
fn the_daily_note_button_opens_todays_note_creating_it_once(cx: &mut TestAppContext) {
    let dir = panel_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(
        dir.path().join(".granit/templates/day.md"),
        "---\ntags: [journal]\n---\n# {{ date }}\n\n{% if day %}Back to [[{{ slug }}]]{% endif %}\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| {
        crate::config_ops::update_config(cx, |config| {
            config.daily_note_template_slug = Some("day".into())
        })
    })
    .unwrap();
    cx.run_until_parked();
    let panel = calendar(&app, cx);
    // The calendar shows another month; the button comes back to this one.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.show_month(Month::new(2001, 1).unwrap(), cx)
    });
    app.draw(cx);

    update(&app, &panel, cx, |panel, _, cx| panel.open_today(cx));

    let today = today_slug();
    assert_eq!(app.active_note(cx).as_deref(), Some(today.as_str()));
    assert_eq!(app.core_active_note(cx).as_deref(), Some(today.as_str()));
    let file = format!("Daily/{today}.md");
    let raw = read(dir.path(), &file);
    assert!(
        raw.contains("journal"),
        "the template's tags are copied: {raw}"
    );
    assert_eq!(
        app.shown_body(cx),
        Some(format!("# {today}\n\nBack to [[{today}]]\n")),
        "the body is the rendered template"
    );
    let shown = cx.read_entity(&panel, |panel, _| panel.month());
    assert_eq!(shown, Month::current());
    assert!(cx
        .read_entity(&panel, |panel, _| panel.marked_days())
        .contains(&today));
    app.draw(cx);

    // An existing day's note is opened as it is, never re-rendered.
    std::fs::write(dir.path().join(&file), "# kept\n").unwrap();
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    update(&app, &panel, cx, |panel, _, cx| panel.open_today(cx));
    assert_eq!(app.active_note(cx).as_deref(), Some(today.as_str()));
    assert_eq!(app.shown_body(cx).as_deref(), Some("# kept\n"));
    assert_eq!(read(dir.path(), &file), "# kept\n");
}

/// Whether the calendar's month grid was drawn.
fn calendar_grid_drawn(app: &App, cx: &mut TestAppContext) -> bool {
    app.draw(cx);
    VisualTestContext::from_window(app.window, cx)
        .debug_bounds("calendar-grid")
        .is_some()
}

fn saved_calendar_visible(dir: &Path) -> bool {
    granit_core::cave::Cave::open(dir.to_path_buf())
        .unwrap()
        .load_config()
        .unwrap()
        .sidebar
        .calendar_visible
}

#[gpui::test]
fn the_calendar_folds_and_stays_folded_in_the_cave(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    let panel = calendar(&app, cx);
    assert!(cx.read_entity(&panel, |panel, _| panel.unfolded()));
    assert!(calendar_grid_drawn(&app, cx), "a new cave shows the grid");

    update(&app, &panel, cx, |panel, _, cx| panel.toggle_fold(cx));
    assert!(!cx.read_entity(&panel, |panel, _| panel.unfolded()));
    assert!(!saved_calendar_visible(dir.path()), "saved folded");
    assert!(!calendar_grid_drawn(&app, cx), "folded, only the header");

    // Every tab shows the calendar's header.
    for tab in SidebarTab::ALL {
        show(&app, tab, cx);
        app.draw(cx);
        assert!(VisualTestContext::from_window(app.window, cx)
            .debug_bounds("calendar")
            .is_some());
    }

    // Reopened, the cave's calendar is still folded.
    let reopened = App::with_cave(dir.path(), cx);
    let panel = calendar(&reopened, cx);
    assert!(!cx.read_entity(&panel, |panel, _| panel.unfolded()));
    assert!(!calendar_grid_drawn(&reopened, cx));

    update(&reopened, &panel, cx, |panel, _, cx| panel.toggle_fold(cx));
    assert!(saved_calendar_visible(dir.path()));
    assert!(calendar_grid_drawn(&reopened, cx));
}

#[gpui::test]
fn a_short_window_hides_the_grid_without_folding_it(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    assert!(calendar_grid_drawn(&app, cx));

    let window = VisualTestContext::from_window(app.window, cx);
    window.simulate_resize(gpui::size(gpui::px(900.), gpui::px(300.)));
    cx.run_until_parked();
    assert!(!calendar_grid_drawn(&app, cx), "no room for the grid");
    let panel = calendar(&app, cx);
    assert!(cx.read_entity(&panel, |panel, _| panel.unfolded()));
    assert!(saved_calendar_visible(dir.path()), "the setting is kept");

    let window = VisualTestContext::from_window(app.window, cx);
    window.simulate_resize(gpui::size(gpui::px(900.), gpui::px(800.)));
    cx.run_until_parked();
    assert!(calendar_grid_drawn(&app, cx), "the grid is back");
}

#[gpui::test]
fn a_folded_calendar_reads_the_daily_notes_when_unfolded(cx: &mut TestAppContext) {
    let dir = panel_cave();
    let app = App::with_cave(dir.path(), cx);
    let panel = calendar(&app, cx);
    let november = Month::new(2026, 11).unwrap();
    update(&app, &panel, cx, |panel, _, cx| {
        panel.show_month(november, cx);
        panel.toggle_fold(cx);
    });

    // A daily note is added while the calendar is folded.
    cx.update(|cx| crate::cave_ops::open_daily_note(Some("2026-11-03"), cx))
        .unwrap();
    cx.run_until_parked();
    assert!(dir.path().join("Daily/2026-11-03.md").exists());
    let marked = cx.read_entity(&panel, |panel, _| panel.marked_days());
    assert_eq!(marked, ["2026-11-02"], "not reread while folded");

    update(&app, &panel, cx, |panel, _, cx| panel.toggle_fold(cx));
    let marked = cx.read_entity(&panel, |panel, _| panel.marked_days());
    assert_eq!(marked, ["2026-11-02", "2026-11-03"], "reread when unfolded");
}

fn templates(app: &App, cx: &mut TestAppContext) -> Entity<TemplatesPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.templates().clone())
}

fn open_template(app: &App, cx: &mut TestAppContext) -> Option<String> {
    cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.open_template_slug(cx)
    })
}

#[gpui::test]
fn templates_are_created_renamed_opened_and_deleted(cx: &mut TestAppContext) {
    let dir = panel_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(
        dir.path().join(".granit/templates/meeting.md"),
        "# Meeting\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    show(&app, SidebarTab::Templates, cx);
    app.draw(cx);
    let panel = templates(&app, cx);
    assert_eq!(
        cx.read_entity(&panel, |panel, _| panel.slugs()),
        ["meeting"]
    );

    // A click opens the template; no note is active meanwhile.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.open("meeting".into(), cx)
    });
    assert_eq!(open_template(&app, cx).as_deref(), Some("meeting"));
    assert_eq!(app.shown_body(cx).as_deref(), Some("# Meeting\n"));
    assert_eq!(app.active_note(cx), None);
    assert_eq!(app.core_active_note(cx), None);
    app.draw(cx);

    // New: created, opened and named inline.
    update(&app, &panel, cx, |panel, window, cx| {
        panel.new_template(window, cx)
    });
    assert!(dir.path().join(".granit/templates/untitled.md").exists());
    assert_eq!(open_template(&app, cx).as_deref(), Some("untitled"));
    let renaming = cx.read_entity(&panel, |panel, cx| panel.renaming(cx));
    assert_eq!(renaming, Some(("untitled".to_string(), "untitled".into())));
    app.draw(cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.type_and_commit("standup", window, cx)
    });
    assert!(dir.path().join(".granit/templates/standup.md").exists());
    assert!(!dir.path().join(".granit/templates/untitled.md").exists());
    assert_eq!(
        cx.read_entity(&panel, |panel, _| panel.slugs()),
        ["meeting", "standup"]
    );
    assert_eq!(
        open_template(&app, cx).as_deref(),
        Some("standup"),
        "the editor follows"
    );

    // A name taken by another template is refused and shown.
    update(&app, &panel, cx, |panel, window, cx| {
        panel.start_rename("standup".into(), window, cx);
        panel.type_and_commit("meeting", window, cx)
    });
    assert!(cx.read_entity(&panel, |panel, _| panel.error().is_some()));
    assert!(dir.path().join(".granit/templates/standup.md").exists());

    // Deleting the open template closes it.
    update(&app, &panel, cx, |panel, _, cx| panel.delete("standup", cx));
    assert!(!dir.path().join(".granit/templates/standup.md").exists());
    assert_eq!(open_template(&app, cx), None);
    assert_eq!(app.shown_body(cx), None);
    assert_eq!(
        cx.read_entity(&panel, |panel, _| panel.slugs()),
        ["meeting"]
    );
    app.draw(cx);
}

fn favorites(app: &App, cx: &mut TestAppContext) -> Entity<FavoritesPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.favorites().clone())
}

#[gpui::test]
fn favorites_list_the_starred_notes_and_open_them(cx: &mut TestAppContext) {
    let dir = panel_cave();
    std::fs::write(
        dir.path().join("sub/b.md"),
        "---\nfavorite: true\n---\n# B\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("star.md"),
        "---\nfavorite: true\n---\n# Star\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("plain.md"), "---\nfavorite: false\n---\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Favorites, cx);
    app.draw(cx);
    let panel = favorites(&app, cx);
    let slugs = |cx: &mut TestAppContext| cx.read_entity(&panel, |panel, _| panel.slugs());
    assert_eq!(slugs(cx), ["b", "star"]);

    // A click opens the note, which the list then shows as open.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.open("star".into(), cx)
    });
    assert_eq!(app.active_note(cx).as_deref(), Some("star"));
    let active = cx.read_entity(&panel, |panel, _| panel.active().map(str::to_string));
    assert_eq!(active.as_deref(), Some("star"));
    app.draw(cx);

    // A note starred by a save shows up; one unstarred leaves.
    std::fs::write(dir.path().join("a.md"), "---\nfavorite: true\n---\n# A\n").unwrap();
    std::fs::write(dir.path().join("star.md"), "# Star\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    assert_eq!(slugs(cx), ["a", "b"]);

    // While hidden the list is not reread; it catches up once shown.
    show(&app, SidebarTab::Notes, cx);
    std::fs::write(dir.path().join("plain.md"), "---\nfavorite: true\n---\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    assert_eq!(slugs(cx), ["a", "b"]);
    show(&app, SidebarTab::Favorites, cx);
    assert_eq!(slugs(cx), ["a", "b", "plain"]);
    app.draw(cx);
}

#[gpui::test]
fn favorites_change_once_the_background_read_lands(cx: &mut TestAppContext) {
    let dir = panel_cave();
    std::fs::write(dir.path().join("star.md"), "---\nfavorite: true\n---\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Favorites, cx);
    let panel = favorites(&app, cx);
    let slugs = |cx: &mut TestAppContext| cx.read_entity(&panel, |panel, _| panel.slugs());
    assert_eq!(slugs(cx), ["star"]);

    // The event only starts the read: the list changes when it lands.
    std::fs::write(dir.path().join("a.md"), "---\nfavorite: true\n---\n# A\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    assert_eq!(slugs(cx), ["star"], "not read on the event's thread");
    cx.run_until_parked();
    assert_eq!(slugs(cx), ["a", "star"]);

    // A read in flight when a change finds the panel hidden is dropped:
    // the hidden panel is stale, and rereads once shown.
    std::fs::write(dir.path().join("star.md"), "# Star\n").unwrap();
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    app.workspace.update(cx, |workspace, cx| {
        workspace.show_tab(SidebarTab::Notes, cx)
    });
    cx.update(|cx| CaveEvents::emit(CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    assert_eq!(slugs(cx), ["a", "star"], "the dropped read changed nothing");
    show(&app, SidebarTab::Favorites, cx);
    assert_eq!(slugs(cx), ["a"]);
}

fn agent_files(app: &App, cx: &mut TestAppContext) -> Entity<AgentFilesPanel> {
    cx.read_entity(&app.workspace, |workspace, _| {
        workspace.agent_files().clone()
    })
}

fn open_agent_doc(app: &App, cx: &mut TestAppContext) -> Option<(AgentDocKind, String)> {
    cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.open_agent_doc_name(cx)
    })
}

fn agent_generation(cx: &mut TestAppContext) -> u64 {
    cx.update(|cx| Host::core(cx).agent_generation())
}

fn chat_tasks(app: &App, cx: &mut TestAppContext) -> Vec<String> {
    cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.chat().read(cx).task_names()
    })
}

/// A cave with one hand-written skill (with a reference file) and one task.
fn agent_cave() -> tempfile::TempDir {
    let dir = panel_cave();
    let skill = dir.path().join(".granit/agent/skills/pdf");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: pdf\ndescription: Handle PDFs\n---\n\nRead the PDF.\n",
    )
    .unwrap();
    std::fs::write(skill.join("forms.md"), "reference").unwrap();
    let tasks = dir.path().join(".granit/agent/tasks");
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(
        tasks.join("summarize.md"),
        "---\ndescription: Sum up\n---\n\nSummarize {{ input }}\n",
    )
    .unwrap();
    dir
}

#[gpui::test]
fn skills_are_created_renamed_opened_and_deleted(cx: &mut TestAppContext) {
    let dir = agent_cave();
    let skills = dir.path().join(".granit/agent/skills");
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    show(&app, SidebarTab::Agent, cx);
    app.draw(cx);
    let panel = agent_files(&app, cx);
    let names = |cx: &mut TestAppContext| {
        cx.read_entity(&panel, |panel, _| panel.names(AgentDocKind::Skill))
    };
    assert_eq!(names(cx), ["pdf"]);
    assert_eq!(
        cx.read_entity(&panel, |panel, _| panel.descriptions(AgentDocKind::Skill)),
        ["Handle PDFs"]
    );

    // A click opens the skill's body; no note is active meanwhile.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.open(AgentDocKind::Skill, "pdf".into(), cx)
    });
    assert_eq!(
        open_agent_doc(&app, cx),
        Some((AgentDocKind::Skill, "pdf".into()))
    );
    assert_eq!(app.shown_body(cx).as_deref(), Some("Read the PDF.\n"));
    assert_eq!(app.active_note(cx), None);
    assert_eq!(app.core_active_note(cx), None);
    app.draw(cx);

    // New: created, opened and named inline; every change resets the agent
    // (the system prompt lists the skills), as in the Tauri app.
    let generation = agent_generation(cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.new_doc(AgentDocKind::Skill, window, cx)
    });
    assert!(skills.join("untitled-skill/SKILL.md").exists());
    assert_eq!(agent_generation(cx), generation + 1);
    assert_eq!(
        open_agent_doc(&app, cx),
        Some((AgentDocKind::Skill, "untitled-skill".into()))
    );
    let renaming = cx.read_entity(&panel, |panel, cx| panel.renaming(cx));
    assert_eq!(
        renaming,
        Some((
            AgentDocKind::Skill,
            "untitled-skill".to_string(),
            "untitled-skill".into()
        ))
    );
    app.draw(cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.type_and_commit("notes-helper", window, cx)
    });
    assert!(!skills.join("untitled-skill").exists());
    let raw = read(&skills, "notes-helper/SKILL.md");
    assert!(raw.starts_with("---\nname: notes-helper\n"), "{raw}");
    assert_eq!(agent_generation(cx), generation + 2);
    assert_eq!(names(cx), ["notes-helper", "pdf"]);
    assert_eq!(
        open_agent_doc(&app, cx),
        Some((AgentDocKind::Skill, "notes-helper".into())),
        "the editor follows"
    );

    // A name taken by another skill, or not a valid skill name, is refused
    // and shown.
    for name in ["pdf", "Not Valid"] {
        update(&app, &panel, cx, |panel, window, cx| {
            panel.start_rename(AgentDocKind::Skill, "notes-helper".into(), window, cx);
            panel.type_and_commit(name, window, cx)
        });
        assert!(cx.read_entity(&panel, |panel, _| panel.error().is_some()));
        assert!(skills.join("notes-helper/SKILL.md").exists());
    }

    // Renaming a skill that is not open moves its whole folder.
    update(&app, &panel, cx, |panel, window, cx| {
        panel.start_rename(AgentDocKind::Skill, "pdf".into(), window, cx);
        panel.type_and_commit("pdf-forms", window, cx)
    });
    assert_eq!(read(&skills, "pdf-forms/forms.md"), "reference");
    assert_eq!(
        read(&skills, "pdf-forms/SKILL.md"),
        "---\nname: pdf-forms\ndescription: Handle PDFs\n---\n\nRead the PDF.\n"
    );

    // Deleting the open skill closes it.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.delete(AgentDocKind::Skill, "notes-helper", cx)
    });
    assert!(!skills.join("notes-helper").exists());
    assert_eq!(open_agent_doc(&app, cx), None);
    assert_eq!(app.shown_body(cx), None);
    assert_eq!(names(cx), ["pdf-forms"]);
    app.draw(cx);
}

#[gpui::test]
fn tasks_are_created_renamed_and_deleted_and_the_chat_follows(cx: &mut TestAppContext) {
    let dir = agent_cave();
    let tasks = dir.path().join(".granit/agent/tasks");
    let app = App::with_cave(dir.path(), cx);
    show(&app, SidebarTab::Agent, cx);
    app.draw(cx);
    let panel = agent_files(&app, cx);
    let names = |cx: &mut TestAppContext| {
        cx.read_entity(&panel, |panel, _| panel.names(AgentDocKind::Task))
    };
    assert_eq!(names(cx), ["summarize"]);
    assert_eq!(chat_tasks(&app, cx), ["summarize"]);

    // Tasks are rendered when sent, so changing one keeps the agent.
    let generation = agent_generation(cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.new_doc(AgentDocKind::Task, window, cx)
    });
    assert!(tasks.join("untitled-task.md").exists());
    assert_eq!(
        open_agent_doc(&app, cx),
        Some((AgentDocKind::Task, "untitled-task".into()))
    );
    assert_eq!(chat_tasks(&app, cx), ["summarize", "untitled-task"]);
    app.draw(cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.type_and_commit("weekly review", window, cx)
    });
    assert!(tasks.join("weekly review.md").exists());
    assert!(!tasks.join("untitled-task.md").exists());
    assert_eq!(names(cx), ["summarize", "weekly review"]);
    assert_eq!(chat_tasks(&app, cx), ["summarize", "weekly review"]);
    assert_eq!(
        open_agent_doc(&app, cx),
        Some((AgentDocKind::Task, "weekly review".into())),
        "the editor follows"
    );

    // A taken name is refused.
    update(&app, &panel, cx, |panel, window, cx| {
        panel.start_rename(AgentDocKind::Task, "weekly review".into(), window, cx);
        panel.type_and_commit("summarize", window, cx)
    });
    assert!(cx.read_entity(&panel, |panel, _| panel.error().is_some()));

    // Deleting the open task closes it and drops it from the chat.
    update(&app, &panel, cx, |panel, _, cx| {
        panel.delete(AgentDocKind::Task, "weekly review", cx)
    });
    assert!(!tasks.join("weekly review.md").exists());
    assert_eq!(open_agent_doc(&app, cx), None);
    assert_eq!(names(cx), ["summarize"]);
    assert_eq!(chat_tasks(&app, cx), ["summarize"]);
    assert_eq!(
        agent_generation(cx),
        generation,
        "no task change resets the agent"
    );

    // The help folds out with the task variables.
    update(&app, &panel, cx, |panel, _, cx| panel.toggle_help(cx));
    app.draw(cx);
}

/// The agent cave open with the agent files shown and no provider, so a
/// message reaches no model; `summarize`'s body gets a fixed text.
fn run_task_app(cx: &mut TestAppContext) -> (tempfile::TempDir, App) {
    let dir = agent_cave();
    std::fs::write(
        dir.path().join(".granit/agent/tasks/summarize.md"),
        "---\ndescription: Sum up\n---\n\nSummarize the open note.\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| Host::core(cx).lock_config().agent.providers.clear());
    show(&app, SidebarTab::Agent, cx);
    app.draw(cx);
    (dir, app)
}

/// Hover the row of the task `summarize` (its actions show only on hover),
/// then click its run button.
fn click_run(app: &App, cx: &mut TestAppContext) {
    app.draw(cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    let row = window
        .debug_bounds("agent-task-summarize")
        .expect("the task's row is drawn");
    assert!(
        window.debug_bounds("agent-task-run-summarize").is_none(),
        "the run button hides until the row is hovered"
    );
    window.simulate_mouse_move(row.center(), None, gpui::Modifiers::default());
    window.run_until_parked();
    app.draw(&mut window);
    let button = window
        .debug_bounds("agent-task-run-summarize")
        .expect("the hovered row shows its run button");
    window.simulate_click(button.center(), gpui::Modifiers::default());
    window.run_until_parked();
}

fn chat(app: &App, cx: &mut TestAppContext) -> Entity<crate::chat::ChatPanel> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone())
}

#[gpui::test]
fn the_run_button_sends_the_task_in_the_chat(cx: &mut TestAppContext) {
    let (_dir, app) = run_task_app(cx);
    let chat = chat(&app, cx);
    assert!(!cx.read_entity(&app.workspace, |workspace, _| workspace.chat_visible()));
    // A draft in the composer stays as typed.
    update(&app, &chat, cx, |chat, window, cx| {
        chat.set_input("my draft", window, cx)
    });

    click_run(&app, cx);

    assert!(
        cx.read_entity(&app.workspace, |workspace, _| workspace.chat_visible()),
        "the chat is shown"
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string))
            .as_deref()
            .map(str::trim),
        Some("Summarize the open note.")
    );
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(source.starts_with("> [!user]\n> /summarize\n"), "{source}");
    assert_eq!(
        cx.read_entity(&chat, |chat, cx| chat.input_text(cx)),
        "my draft"
    );
    assert_eq!(open_agent_doc(&app, cx), None, "the task is not opened");
}

#[gpui::test]
fn the_run_button_sends_nothing_while_a_reply_runs(cx: &mut TestAppContext) {
    let (_dir, app) = run_task_app(cx);
    let chat = chat(&app, cx);
    update(&app, &chat, cx, |chat, window, cx| {
        chat.set_input("my draft", window, cx);
        chat.run_stream(std::future::pending(), "hi".into(), 0, cx);
    });

    click_run(&app, cx);

    assert!(
        cx.read_entity(&chat, |chat, _| chat.is_streaming()),
        "the reply goes on"
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        None
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        ""
    );
    assert_eq!(
        cx.read_entity(&chat, |chat, cx| chat.input_text(cx)),
        "my draft"
    );
}

#[gpui::test]
fn a_run_task_writes_the_open_notes_edits_first(cx: &mut TestAppContext) {
    let (dir, app) = run_task_app(cx);
    let chat = chat(&app, cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    let editor = cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.note_view().read(cx).editor().cloned().unwrap()
    });
    cx.update_window(app.window, |_, window, cx| {
        editor.update(cx, |editor, cx| {
            let end = editor.text().len();
            editor.set_cursor(end, cx);
            editor.replace_text_in_range(None, "typed\n", window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!read(dir.path(), "a.md").ends_with("typed\n"));

    app.update_workspace(cx, |workspace, cx| workspace.run_task("summarize", cx));

    assert!(read(dir.path(), "a.md").ends_with("typed\n"));
    assert!(cx
        .read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string))
        .is_some());
}

#[gpui::test]
fn running_a_deleted_task_shows_the_task_error(cx: &mut TestAppContext) {
    let (dir, app) = run_task_app(cx);
    let chat = chat(&app, cx);
    // Deleted behind the panel's back, after its row was drawn.
    std::fs::remove_file(dir.path().join(".granit/agent/tasks/summarize.md")).unwrap();
    let panel = agent_files(&app, cx);
    update(&app, &panel, cx, |panel, _, cx| {
        panel.run_task("summarize".into(), cx)
    });

    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.last_prompt().map(str::to_string)),
        None
    );
    let source = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(source.contains("> [!error]\n> Task error"), "{source}");
    assert!(!cx.read_entity(&chat, |chat, _| chat.is_streaming()));
}

/// Whether the element with the debug selector `selector` is drawn.
fn drawn(app: &App, selector: &'static str, cx: &mut TestAppContext) -> bool {
    app.draw(cx);
    gpui::VisualTestContext::from_window(app.window, cx)
        .debug_bounds(selector)
        .is_some()
}

#[gpui::test]
fn notes_waiting_for_review_are_marked_in_the_sidebar(cx: &mut TestAppContext) {
    let dir = panel_cave();
    std::fs::write(
        dir.path().join("sub/b.md"),
        format!("---\nfavorite: true\n---\n{NOTE_B}"),
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    let review_count = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| workspace.review_count())
    };
    assert!(!drawn(&app, "footer-review", cx));

    // The agent stages an edit of `b`, in the collapsed folder `sub`.
    cx.update(|cx| {
        crate::host::Host::core(cx)
            .with_cave(|cave| cave.stage_note_body("b", "# B\n\nStaged.\n"))
            .unwrap();
        crate::review_ops::announce(cx);
    });
    cx.run_until_parked();

    // The collapsed folder carries the dot, and the footer counts the note.
    assert!(drawn(&app, "review-dot-folder:sub", cx));
    assert!(!drawn(&app, "review-dot-note:b", cx));
    assert!(!drawn(&app, "review-dot-note:a", cx));
    assert_eq!(review_count(cx), 1);
    assert!(drawn(&app, "footer-review", cx));

    // The footer opens the first such note, which expands its folder: the
    // dot is on the note now, not on the open folder.
    app.update_workspace(cx, |workspace, cx| workspace.open_first_review(cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
    assert!(drawn(&app, "review-dot-note:b", cx));
    assert!(!drawn(&app, "review-dot-folder:sub", cx));

    // The favorites and the search results mark it too.
    show(&app, SidebarTab::Favorites, cx);
    assert!(drawn(&app, "favorite-review-b", cx));
    show(&app, SidebarTab::Search, cx);
    let panel = search(&app, cx);
    update(&app, &panel, cx, |panel, window, cx| {
        panel.set_query("needle", window, cx)
    });
    settle_search(cx);
    assert!(drawn(&app, "search-review-b", cx));
    assert!(!drawn(&app, "search-review-a", cx));

    // Kept: every mark goes.
    assert!(cx.update(crate::review_ops::keep_everything).is_empty());
    cx.run_until_parked();
    settle_search(cx);
    assert!(!drawn(&app, "search-review-b", cx));
    assert!(!drawn(&app, "footer-review", cx));
    assert_eq!(review_count(cx), 0);
    show(&app, SidebarTab::Favorites, cx);
    assert!(!drawn(&app, "favorite-review-b", cx));
    show(&app, SidebarTab::Notes, cx);
    assert!(!drawn(&app, "review-dot-note:b", cx));
}

#[test]
fn an_unread_panel_reads_when_first_shown_and_not_again() {
    let mut freshness = super::Freshness::unread();
    assert!(!freshness.show(false), "hidden, it waits");
    assert!(freshness.show(true), "shown, it reads");
    assert!(!freshness.show(true), "shown again, nothing new to read");
}

#[test]
fn a_change_while_shown_reads_at_once() {
    let mut freshness = super::Freshness::default();
    freshness.show(true);
    assert!(freshness.changed());
    freshness.show(false);
    assert!(
        !freshness.show(true),
        "the change was read when it happened"
    );
}

#[test]
fn a_change_while_hidden_reads_once_shown() {
    let mut freshness = super::Freshness::default();
    assert!(!freshness.show(true), "nothing to read yet");
    freshness.show(false);
    assert!(!freshness.changed(), "hidden, it does not read");
    assert!(freshness.show(true), "shown, it reads the change");
    assert!(!freshness.show(true));
}

#[test]
fn a_failed_operation_fills_the_error_line_and_a_success_clears_it() {
    let mut error = None;
    let failed: Result<(), _> = Err(granit_core::cave::CaveError::NoCaveOpen);
    assert_eq!(super::report(&mut error, "Renaming the note", failed), None);
    let shown = error.clone().expect("the failure is shown");
    assert!(shown.starts_with("Renaming the note failed: "), "{shown}");
    assert_eq!(
        super::report(&mut error, "Renaming the note", Ok(7)),
        Some(7)
    );
    assert_eq!(error, None);
}
