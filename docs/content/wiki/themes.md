---
title: Themes & Fonts
category: Reference
tags: [themes, fonts, appearance]
---

Granit has a light and a dark theme and lets you pick the fonts of your notes and of the agent chat, all stored per cave in `.granit/config.yml` and set on the **Appearance** page of the settings (`Cmd/Ctrl+,`). For the full configuration reference, see [[configuration]].

# Themes

| Setting | Id | Theme |
| --- | --- | --- |
| Follow the system | `system` | Latte or Frappé, whichever matches the operating system's appearance |
| Catppuccin Latte (light) | `light` | [Catppuccin](https://catppuccin.com) Latte |
| Catppuccin Frappé (dark) | `dark` | Catppuccin Frappé |

The default is `system`, which also switches the theme when the operating system changes between light and dark. Picking a theme in the settings applies it at once and writes its id to the `theme` key of the current cave's config:

```yml
theme: dark
```

Because the theme is stored per cave, different caves can use different themes.

> [!NOTE]
> Earlier versions of Granit offered a longer list of themes. A cave that still names one of them keeps that value until you pick a new theme: a known dark theme (such as `catppuccin-mocha` or `tokyo-night`) shows as dark, a known light one as light, and anything else follows the system.

# Fonts

Two surfaces have their own font, each a family and a size in pixels:

| Setting | Config key | Surface | Default family | Default size |
| --- | --- | --- | --- | --- |
| Note font | `reading_font` | The note editor | `sans-serif` | `16` |
| Chat font | `agent_font` | The agent chat panel | `sans-serif` | `14` |

The family picker is searchable and lists the theme's own sans-serif and monospace fonts (stored as `sans-serif` and `monospace`) followed by every font installed on your system, each drawn in its own typeface, with a preview line below. Sizes go from 8 to 48. Code in notes always uses the theme's monospace font.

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
