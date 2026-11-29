//! The Appearance page: the theme mode, the flavour cards, the accent
//! swatches, the editor font and the chat font.

use gpui::SharedString;
use gpui_kit::component::setting::{NumberFieldOptions, SettingGroup, SettingItem, SettingPage};
use granit_types::{
    Accent, AppConfig, DarkFlavour, FontConfig, ThemeChoice, ICON_SIZE, RAIL_ICON_SIZE,
    SIDEBAR_ITEM_SIZE,
};

use super::fields::{
    accent_swatches, font_field, number_field, size_field, theme_cards, theme_mode_field,
};
use super::{getter, SettingsCtx};
use crate::assets::AppIcon;

/// The smallest and largest font size offered.
const FONT_SIZES: (f64, f64) = (8., 48.);

pub fn page(ctx: &SettingsCtx, fonts: &[SharedString]) -> SettingPage {
    SettingPage::new("Appearance")
        .icon(AppIcon::Palette)
        .resettable(false)
        .group(
            SettingGroup::new()
                .title("Theme")
                .item(
                    SettingItem::new(
                        "Theme",
                        theme_mode_field(
                            getter(|config| config.theme_choice()),
                            ctx.setter(|config, choice: ThemeChoice| {
                                config.set_theme_choice(choice)
                            }),
                        ),
                    )
                    .description("Follow the system, or always use the light or the dark flavour."),
                )
                .item(
                    SettingItem::new(
                        "Flavour",
                        theme_cards(
                            getter(|config| (config.dark_flavour, config.accent)),
                            ctx.setter(|config, flavour: DarkFlavour| {
                                config.dark_flavour = flavour
                            }),
                        ),
                    )
                    .layout(gpui::Axis::Vertical)
                    .description(
                        "Latte is the light flavour. The dark flavour picked here (Frappé, \
                         Macchiato or Mocha) is the one \"System\" and \"Dark\" show.",
                    ),
                )
                .item(
                    SettingItem::new(
                        "Accent",
                        accent_swatches(
                            getter(|config| config.accent),
                            ctx.setter(|config, accent: Accent| config.accent = accent),
                        ),
                    )
                    .description(
                        "The accent colour of links, the selected row, primary buttons and \
                         focus rings, in light and dark.",
                    ),
                ),
        )
        .group(
            SettingGroup::new()
                .title("Sizes")
                .description("The icons and rows follow a slider while you drag it.")
                .item(
                    SettingItem::new(
                        "Rail icons",
                        size_field(
                            "size-rail-icons",
                            "Rail icon size",
                            RAIL_ICON_SIZE,
                            getter(|config| config.rail_icon_size()),
                            |sizes, size| sizes.rail_icon = size,
                            ctx.setter(|config, size: u8| config.rail_icon_size = size),
                        ),
                    )
                    .description("The icons of the rail at the window's edge."),
                )
                .item(
                    SettingItem::new(
                        "Button icons",
                        size_field(
                            "size-button-icons",
                            "Button icon size",
                            ICON_SIZE,
                            getter(|config| config.icon_size()),
                            |sizes, size| sizes.icon = size,
                            ctx.setter(|config, size: u8| config.icon_size = size),
                        ),
                    )
                    .description(
                        "The icon buttons: daily note, new note and folder, hide sidebar, \
                         find, copy and the like. The buttons grow with their icons.",
                    ),
                )
                .item(
                    SettingItem::new(
                        "Sidebar items",
                        size_field(
                            "size-sidebar-items",
                            "Sidebar item size",
                            SIDEBAR_ITEM_SIZE,
                            getter(|config| config.sidebar_item_size()),
                            |sizes, size| sizes.row_text = size,
                            ctx.setter(|config, size: u8| config.sidebar_item_size = size),
                        ),
                    )
                    .description(
                        "The text size of the rows in the sidebar's lists (notes, templates, \
                         favorites, …); a row's icon and height follow it.",
                    ),
                ),
        )
        .group(font_group(
            ctx,
            fonts,
            "Note font",
            "The text of notes; code in them stays monospace.",
            |config| &config.reading_font,
            |config| &mut config.reading_font,
        ))
        .group(
            SettingGroup::new()
                .title("Code font")
                .description(
                    "Inline code and code blocks, in notes and in the chat, and other \
                     monospaced text.",
                )
                .item(SettingItem::new(
                    "Family",
                    font_field(
                        "font-family-Code font",
                        "Code font family",
                        fonts.to_vec(),
                        getter(|config| FontConfig {
                            font_family: config.code_font_family.clone(),
                            font_size: 14,
                        }),
                        ctx.setter(|config, value: SharedString| {
                            config.code_font_family = value.to_string();
                        }),
                    ),
                )),
        )
        .group(font_group(
            ctx,
            fonts,
            "Chat font",
            "The agent chat panel's text.",
            |config| &config.agent_font,
            |config| &mut config.agent_font,
        ))
}

/// The family and size of one font setting.
fn font_group(
    ctx: &SettingsCtx,
    fonts: &[SharedString],
    title: &'static str,
    description: &'static str,
    font: fn(&AppConfig) -> &FontConfig,
    font_mut: fn(&mut AppConfig) -> &mut FontConfig,
) -> SettingGroup {
    SettingGroup::new()
        .title(title)
        .description(description)
        .item(SettingItem::new(
            "Family",
            font_field(
                format!("font-family-{title}"),
                format!("{title} family"),
                fonts.to_vec(),
                getter(move |config| font(config).clone()),
                ctx.setter(move |config, value: SharedString| {
                    font_mut(config).font_family = value.to_string();
                }),
            ),
        ))
        .item(SettingItem::new(
            "Size",
            number_field(
                format!("font-size-{title}"),
                format!("{title} size"),
                NumberFieldOptions {
                    min: FONT_SIZES.0,
                    max: FONT_SIZES.1,
                    step: 1.,
                },
                getter(move |config| f64::from(font(config).font_size)),
                ctx.typed_setter(move |config, value: f64| {
                    font_mut(config).font_size = value.round() as u8;
                }),
            ),
        ))
}
