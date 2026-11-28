//! The "About Granit" dialog: the version, the commit it was built from
//! and whether that tree had uncommitted changes, as in the Tauri app's
//! info modal. The commit and the dirty flag are set by `build.rs`
//! (`GRANIT_GIT_HASH`, `GRANIT_GIT_DIRTY`). Opened from the sidebar's info
//! button. Below the build, "Check for updates" runs the updater
//! ([`crate::updates`]) and shows its outcome.

use gpui::{
    div, px, App, AppContext as _, IntoElement, ParentElement, SharedString, Styled, Window,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex,
    tag::Tag,
    v_flex, ActiveTheme, Sizable, WindowExt as _,
};
use granit_types::AppMetadata;

use crate::assets::APP_LOGO;
use crate::ui;

/// The app's name, repository, version and build.
pub fn metadata() -> AppMetadata {
    AppMetadata::new(
        option_env!("GRANIT_GIT_HASH").unwrap_or("unknown"),
        option_env!("GRANIT_GIT_DIRTY").unwrap_or("false") == "true",
    )
}

/// Open the about dialog in `window`.
pub fn open(window: &mut Window, cx: &mut App) {
    let metadata = metadata();
    let year = granit_core::calendar::Month::current().year();
    let updates = cx.new(crate::updates::UpdateRow::new);
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title("About Granit")
            .w(px(420.))
            .child(details(&metadata, year, cx))
            // The update row, under a rule.
            .child(
                div()
                    .mt_4()
                    .pt_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(updates.clone()),
            )
    });
}

/// The dialog's body: the icon, name, version and commit as a compact
/// header, then what the app is and where it lives.
fn details(metadata: &AppMetadata, year: i32, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let url = metadata.repo_url.clone();
    let repository = Button::new("about-repository")
        .link()
        .small()
        .label(SharedString::from(metadata.repo_url.clone()))
        .on_click(move |_, _, cx| cx.open_url(&url));
    let build = h_flex()
        .gap_1p5()
        .text_size(ui::TEXT_META)
        .text_color(muted)
        .child(format!("Version {}", metadata.version))
        .child("·")
        .child(
            div()
                .font_family(theme.mono_font_family.clone())
                .child(metadata.git_commit_hash.clone()),
        )
        .children(
            metadata
                .git_dirty
                .then(|| Tag::warning().small().child("modified")),
        );
    v_flex()
        .gap_3()
        .text_size(ui::TEXT_UI)
        .child(
            h_flex()
                .gap_3()
                .child(
                    gpui::img(APP_LOGO)
                        .flex_none()
                        .size(px(48.))
                        .rounded(ui::RADIUS_CARD),
                )
                .child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(metadata.app_name.clone()),
                        )
                        .child(build),
                ),
        )
        .child(
            div()
                .text_color(muted)
                .child("Minimal desktop note-taking with an integrated AI agent."),
        )
        .child(h_flex().child(repository))
        .child(
            div()
                .text_size(ui::TEXT_META)
                .text_color(muted)
                .child(format!("Copyright © {year} LHelge")),
        )
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};
    use gpui_kit::component::WindowExt as _;

    use crate::host::HostOptions;
    use crate::tests::App;
    use crate::workspace::StartupCave;

    #[test]
    fn metadata_carries_the_build_of_build_rs() {
        let metadata = super::metadata();
        assert_eq!(metadata.version, env!("CARGO_PKG_VERSION"));
        // `build.rs` always sets both: a hash (or "unknown") and a flag.
        let hash = env!("GRANIT_GIT_HASH");
        assert_eq!(
            metadata.git_commit_hash,
            hash.chars().take(8).collect::<String>()
        );
        assert_eq!(metadata.git_dirty, env!("GRANIT_GIT_DIRTY") == "true");
        assert!(matches!(env!("GRANIT_GIT_DIRTY"), "true" | "false"));
    }

    #[gpui::test]
    fn the_about_dialog_opens_and_draws(cx: &mut TestAppContext) {
        let app = App::start(HostOptions::default(), StartupCave::None, cx);
        cx.update_window(app.window, |_, window, cx| super::open(window, cx))
            .unwrap();
        cx.run_until_parked();
        app.draw(cx);
        let open = cx
            .update_window(app.window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap();
        assert!(open, "the about dialog is shown");
    }
}
