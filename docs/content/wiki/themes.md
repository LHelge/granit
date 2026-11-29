---
title: Themes & Fonts
category: Reference
tags: [themes, fonts, appearance]
---

Granit uses the four [Catppuccin](https://catppuccin.com) flavours, Latte for light and your choice of Frappé, Macchiato or Mocha for dark, with one of Catppuccin's accent colours, and lets you pick the fonts of your notes and of the agent chat, all stored per cave in `.granit/config.yml` and set on the **Appearance** page of the settings (`Cmd/Ctrl+,`). For the full configuration reference, see [[configuration]].

# Themes

The **Theme** setting, a three-part switch on the settings' Appearance page, picks the mode:

| Setting | Id | Theme |
| --- | --- | --- |
| System | `system` | Light or dark, whichever matches the operating system's appearance |
| Light | `light` | Catppuccin Latte |
| Dark | `dark` | The dark flavour below |

The default is `system`, which also switches the theme when the operating system changes between light and dark. Picking a theme in the settings applies it at once and writes its id to the `theme` key of the current cave's config.

Below it, the four flavours are shown as cards, each a small picture of the window in that flavour's colours and your accent. Latte is the light flavour and is always ringed; click one of the three dark cards to choose which flavour the dark mode shows, from lightest to darkest:

| Setting | Id | Background |
| --- | --- | --- |
| Frappé | `frappe` | Blue-grey (the default) |
| Macchiato | `macchiato` | Deeper blue-grey |
| Mocha | `mocha` | Near black |

It is stored in the `dark_flavour` key and applies at once while the theme is dark. Chosen while the theme is light, it is saved and shows the next time the theme is dark (or the system turns dark). A missing or unknown value reads as `frappe`.

```yml
theme: dark
dark_flavour: mocha
```

Because the theme is stored per cave, different caves can use different themes.

> [!NOTE]
> Earlier versions of Granit offered a longer list of themes. A cave that still names one of them keeps that value until you pick a new theme: a known dark theme (such as `catppuccin-mocha` or `tokyo-night`) shows as dark, a known light one as light, and anything else follows the system. The old name never chooses the flavour: a cave with `theme: catppuccin-mocha` shows Frappé until you click the Mocha card.

# Accent

The **Accent** setting, 14 round swatches in two rows (hover one for its name; the chosen one is ringed), picks the colour of links, the selected row in the sidebar and lists, the caret in text fields, primary buttons and focus rings, from Catppuccin's 14 accents: Rosewater, Flamingo, Pink, Mauve, Red, Maroon, Peach, Yellow, Green, Teal, Sky, Sapphire, Blue and Lavender. Each flavour has its own shade of every accent, so one choice covers light and dark. The default is Mauve.

It is stored per cave in the `accent` key (the lowercase name) and applies at once. A missing or unknown value reads as `mauve`.

```yml
accent: blue
```

The text drawn on the accent, as on a primary button, keeps a contrast of at least 4.5:1: Latte's base or the dark flavours' crust where that reads, else Latte's text colour, black or white.

Code blocks are highlighted with each flavour's Catppuccin syntax colours. In Latte, the yellow, peach, sky, pink and green tokens use darker shades of the same hues, because the palette's own do not read well on a light surface.

In a note, links, checked task boxes and the tint of selected text follow the accent. The accent does not change the colours of code highlighting, the selection in text fields, or the info, success, warning and danger colours. With Red, Yellow, Green or Blue as the accent, a primary button can therefore look like a danger, warning, success or info one.

# Fonts

Two surfaces have their own font, each a family and a size in pixels:

| Setting | Config key | Surface | Default family | Default size |
| --- | --- | --- | --- | --- |
| Note font | `reading_font` | The note editor | `sans-serif` | `16` |
| Chat font | `agent_font` | The agent chat panel | `sans-serif` | `14` |

The family picker is searchable and lists the theme's own sans-serif and monospace fonts (stored as `sans-serif` and `monospace`) followed by every font installed on your system, each drawn in its own typeface, with a preview line below. Sizes go from 8 to 48. Code in notes uses the code font.

The **Code font** is a family only (`code_font_family`, default `monospace`, the theme's own). It is used for inline code and code blocks in notes and in the chat, and for the app's other monospaced text. Choosing "Theme monospace font" for the note or chat font gives them the code font too.

# Sizes {#sizes}

Three sliders on the Appearance page size parts of the window; each part follows its slider while you drag it.

| Setting | Config key | What it sizes | Range | Default |
| --- | --- | --- | --- | --- |
| Rail icons | `rail_icon_size` | The icons of the rail at the window's edge | 14–28 | `16` |
| Button icons | `icon_size` | The icon buttons: daily note, new note and folder, hide sidebar, find, copy and the like; the buttons grow with their icons | 14–24 | `16` |
| Sidebar items | `sidebar_item_size` | The text of the rows in the sidebar's lists (notes, templates, favorites, search results, …); a row's icon, favorite star, folder arrow and height follow its text | 11–18 | `13` |

All sizes are in pixels. The "Sidebar items" size also applies to the other lists drawn the same way, such as the `/task` list and the notes to review in the chat. Icons inside menus, dialogs and the settings keep their size.

A font block looks like this:

```yml
reading_font:
  font_family: "Georgia"
  font_size: 16
agent_font:
  font_family: "Inter"
  font_size: 14
```

The generic names `serif`, `system-ui` and `ui-sans-serif` show in the theme's sans-serif font, and `ui-monospace` in its monospace font. A `markdown_font` key from earlier versions, which set the font of a separate source editor, is kept in the config but no longer used.
