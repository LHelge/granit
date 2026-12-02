//! The Notes page: where daily notes go and the template they start from,
//! and the folder pasted and dropped images are saved in.

use gpui::{App, SharedString};
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use granit_types::AppConfig;

use super::fields::{folder_choices, folder_field, FolderChoices};
use super::{getter, CaveLists, SettingsCtx};
use crate::assets::AppIcon;
use crate::host::Host;

/// The Notes page; `lists` are the cave's folders and templates, read by
/// the view off the UI thread.
pub fn page(ctx: &SettingsCtx, lists: &CaveLists, cx: &App) -> SettingPage {
    let folders = lists.folders.clone();
    let config = Host::core(cx).lock_config().clone();
    let current = config.daily_note_folder.clone();
    let images = images_folder_choices(folders.clone(), &config);

    let mut folder_options: Vec<(SharedString, SharedString)> = folders
        .into_iter()
        .map(|folder| (folder.clone().into(), folder.into()))
        .collect();
    // The configured folder stays selectable before it exists (the default
    // `Daily` is created with the first daily note).
    if !folder_options
        .iter()
        .any(|(value, _)| value.as_ref() == current)
    {
        folder_options.insert(0, (current.clone().into(), current.into()));
    }
    let mut template_options: Vec<(SharedString, SharedString)> =
        vec![(SharedString::default(), "No template".into())];
    template_options.extend(
        lists
            .templates
            .iter()
            .map(|slug| (slug.clone().into(), slug.clone().into())),
    );

    SettingPage::new("Notes")
        .icon(AppIcon::NotebookPen)
        .resettable(false)
        .group(
            SettingGroup::new()
                .title("Daily notes")
                .item(
                    SettingItem::new(
                        "Folder",
                        SettingField::scrollable_dropdown(
                            folder_options,
                            getter(|config| config.daily_note_folder.clone().into()),
                            ctx.setter(|config, value: SharedString| {
                                config.daily_note_folder = value.to_string();
                            }),
                        ),
                    )
                    .description("Where daily notes are stored, relative to the cave."),
                )
                .item(
                    SettingItem::new(
                        "Template",
                        SettingField::scrollable_dropdown(
                            template_options,
                            getter(|config| {
                                config
                                    .daily_note_template_slug
                                    .clone()
                                    .unwrap_or_default()
                                    .into()
                            }),
                            ctx.setter(|config, value: SharedString| {
                                config.daily_note_template_slug =
                                    (!value.is_empty()).then(|| value.to_string());
                            }),
                        ),
                    )
                    .description("A template from .granit/templates for new daily notes."),
                ),
        )
        .group(SettingGroup::new().title("Images").item(
            SettingItem::new("Images folder", images_folder_field(ctx, images)).description(
                "Where pasted and dropped images are saved. With none, an image is saved \
                     beside its note.",
            ),
        ))
}

/// The images folder picker's choices ([`folder_choices`] of the normalized
/// setting): "None", then the cave's folders.
pub(super) fn images_folder_choices(folders: Vec<String>, config: &AppConfig) -> FolderChoices {
    folder_choices(folders, config.images_folder())
}

/// The images folder picker ([`folder_field`]; selectors `images-folder`,
/// `images-folder-none`, `images-folder-<folder>`).
fn images_folder_field(ctx: &SettingsCtx, choices: FolderChoices) -> SettingField<SharedString> {
    folder_field(
        ctx,
        "images-folder",
        "Images folder",
        choices,
        AppConfig::images_folder,
        |config, folder| config.images_folder = folder,
    )
}
