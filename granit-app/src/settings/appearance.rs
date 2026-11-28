//! The Appearance page: the theme mode, the flavour cards, the accent
//! swatches, the editor font and the chat font.

use gpui::SharedString;
use gpui_kit::component::setting::{NumberFieldOptions, SettingGroup, SettingItem, SettingPage};
use granit_types::{Accent, AppConfig, DarkFlavour, FontConfig, ThemeChoice};

use super::fields::{accent_swatches, font_field, number_field, theme_cards, theme_mode_field};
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
        .group(font_group(
            ctx,
            fonts,
            "Note font",
            "The text of notes; code in them stays monospace.",
            |config| &config.reading_font,
            |config| &mut config.reading_font,
        ))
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
