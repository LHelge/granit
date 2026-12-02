---
title: Presentations
category: Notes & Writing
tags: [presentations, slides, notes]
---

Any note can be shown as a slide deck in your web browser. The slides follow the editor as you type, so you can fix a typo during a talk without leaving the slide you are on.

# Presenting a note

Open the note and click **Present** in the bar above it, or press `Cmd/Ctrl+Shift+P`. Granit opens the note's slides in your default browser. The button is shown for notes only, not for templates or the agent's skills and tasks, and it is disabled while the agent's changes to the note wait for review.

The slides are served by Granit itself, on your own computer only: the address is a `127.0.0.1` address with a random part that no other program or web page can guess. Presenting the same note again opens the same deck. The deck lives as long as Granit runs; it ends (the page says so) when you open another cave, restore the cave from a backup, or rename or delete the note.

While the note is presented, every change you make in the editor reaches the slides a moment after you stop typing, including changes not saved yet. The browser also follows the cursor: it shows the slide the cursor is in, with all of its [[#steps|steps]], so you can write a deck without clicking between windows. If you switch to another note, the deck keeps its last text and follows again when you come back to the note. A template set on the note outside the picker, for example by the agent, reaches the deck as well.

Following is per browser tab. Once you move through the slides in a tab yourself, with a key or a click, that tab stops following the cursor and stays where you put it, so a deck shown to an audience is not moved by the editor; press `L` in it to follow again. The choice survives a reload of the tab.

# Writing slides

A slide ends at a horizontal rule: a line with `---`, `***` or `___`. A note without one is a single slide.

```markdown
# Quarterly review

Where we are.

---

## Numbers

- Revenue up 12%
- Two new customers

<!-- Mention the delayed contract here. -->

---

## Next steps
```

Leave a blank line above the `---`: directly under a line of text, Markdown reads it as the underline of a heading instead. A `---` inside a code block or a table never splits a slide, and empty slides are skipped.

On slides, wiki-links show as their text, task checkboxes are shown but cannot be clicked, and local images load from the cave as in the editor (see [[notes-and-markdown#local-images]]). A fenced `mermaid` block is drawn as its diagram (see [[#diagrams]]). Raw HTML is shown as text, except HTML comments, which are left out: use them for speaker notes that only you see in the note.

A fenced code block names its language after the opening fence (` ```rust `, ` ```python `, ` ```sh `; a name or a file extension, in any case) and is then syntax-highlighted on the slide; a block with no language or one Granit does not know is shown as plain code. See [[#code]] for the colours.

# In the browser

| Key | Action |
| --- | --- |
| `→`, `↓`, `Page Down`, `Space` | Next slide |
| `←`, `↑`, `Page Up` | Previous slide |
| `Home` / `End` | First / last slide |
| `F` or `F11` | Full screen on and off |
| `L` | Follow the editor's cursor again |

A click on the right half of a slide goes forward, on the left half back; a link on a slide opens in a new tab. The slide number is part of the address (`#3`), so a reload stays on the same slide (a tab that follows the cursor goes back to the cursor's slide). Slides are laid out on a 1280 × 720 canvas that is scaled to fit the window; what does not fit a slide is cut off.

# Templates {#templates}

The look of a deck is a CSS file in the cave's `.granit/presentations/` folder. A note picks one with the `presentation` field of its frontmatter, the file name without `.css`:

```markdown
---
presentation: talk
---
```

uses `.granit/presentations/talk.css`. Other files in the folder, such as fonts or a logo, can be referenced from the CSS by their relative path. A note without the field, or naming a template that does not exist, gets Granit's [[#built-in-template|built-in template]]. An edited template shows when you reload the page.

You can also pick the template in the app: the small arrow beside the **Present** button lists **Default** and the templates in `.granit/presentations/`, with a check on the one the note uses. Picking one writes the `presentation` field and changes nothing else in the note (it first saves what you typed); **Default** removes the field. A template the note names but the folder does not have is listed as well, marked "not found". A deck that is being presented switches to the new look at once, without a reload.

## The built-in template {#built-in-template}

The built-in template is what **Default** shows: a calm look with an amber accent. It follows your system's light or dark mode and needs no downloaded fonts (it uses Inter, Space Grotesk and JetBrains Mono when they are installed, else the system's own). Slides fade into each other, and the blocks of a slide just entered rise into place one after another, so the heading comes first and the rest follows within half a second. Along the bottom of each slide it draws the current chapter (the latest level-1 heading), a progress line and the slide number. A [[#steps|step-by-step list]] is a numbered list of rows: each step rises in on its key press, and earlier steps dim. A highlighted code block is headed by its language. A `title` slide puts the heading large at the bottom left under a field of dots, the paragraph after it as the subtitle and a last paragraph as the byline; `section` and `quote` slides sit on a deeper background, and a `split` slide puts its heading across the top with the two columns under it.

To make it yours, create a CSS file in `.granit/presentations/` that imports it and changes a few [[#custom-properties|properties]]:

```css
@import url("../builtin/default.css");

:root {
  color-scheme: dark;            /* pin dark (or light) instead of following the system */
  --accent: #7fd1a0;
  --font-heading: Georgia, serif;
  --transition: fade;
  --transition-duration: 300ms;
}

/* Any rule of yours wins over the built-in ones. */
.slide h1 {
  text-transform: uppercase;
}
```

The import has to be the first rule of the file. Leave it out to start from the bare defaults described below instead.

Besides the shared properties, the built-in template reads `--strong` (headings and bold text), `--slide-bg-deep` (the background of `section`, `quote` and `image` slides), `--accent-hi` (the current slide's part of the progress line), `--track` (the rest of the line), `--code-inline` (inline code), `--block-gap` (the space between blocks), `--measure` (the widest a paragraph or list gets) and `--rise` (the length and easing of the rise). Its colours are set with `light-dark()`, so set a colour once for both modes, or with `light-dark(<light>, <dark>)` to keep following the system.

Older versions of Granit put `default-dark.css` and `default-light.css` into each cave. If your cave has them they still work as templates of your own, and you can delete them.

### A deck to try it with

Paste this into a note and present it: it shows every layout, box and step, and a diagram. Put any picture beside the note as `picture.png`.

````markdown
# Notes that turn into slides {.title}

One Markdown note, split on rules.

---

# Getting started {.section}

Three things to know before the first deck.

---

## How a deck is built {.steps}

1. Write a note in plain Markdown
2. Put a rule between slides
3. Press Present and keep typing

---

## Boxes are GitHub alerts

> [!NOTE]
> Background the audience may want.

> [!TIP]
> A shortcut worth remembering.

> [!IMPORTANT]
> The one thing to take away.

---

## More boxes

> [!WARNING]
> Something that bites if ignored.

> [!CAUTION]
> Do not do this in production.

- [x] A finished task
- [ ] An open one

---

## Text left, picture right {.split}

A split slide sends its image to the right half.

![](picture.png)

---

## Text left, list right {.split}

Without an image, the last block moves over.

- One
- Two
- Three

---

## Code and tables

```rust
let url = server.present("Quarterly review")?;
```

| Layout | Use |
| --- | --- |
| `title` | The first slide |
| `quote` | One sentence |

---

## A diagram

```mermaid
flowchart LR
    Note[Write a note] --> Rules{Rules between slides?}
    Rules -->|yes| Deck[Present it]
    Rules -->|no| Note
```

---

## One thought, centred {.center}

Nothing else on the slide.

---

## Words to live by {.quote}

> Make it work, make it right, make it fast.

Kent Beck

---

## A picture says it {.image}

![](picture.png)
````

## Writing a template

The page is a plain HTML document. A built-in stylesheet with the mechanics (which slide shows, scaling, clipping) and modest defaults (see [[#custom-properties]]) comes first, then your template, so any rule of yours wins.

- Each slide is a `<section class="slide">` in `<body>`; the one shown also has the class `active`, and the slide entered last by moving through the deck (or the first one shown) has `entered`, so a template can animate its content in with `.slide.entered > *` (an edit of the note never replays it). Its content is the slide's Markdown rendered as HTML: `h1`–`h6`, `p`, `ul`, `ol`, `blockquote`, `pre > code`, `table`, `img` and so on.
- Each section carries `data-index` (from 0) and `data-number` (from 1).
- Custom properties on `<body>`: `--slide-count` (a number), `--deck-title` (the note's name), `--deck-created` and `--deck-modified` (the note's frontmatter dates as `YYYY-MM-DD`, empty when missing), and `--slide-width` / `--slide-height` (the canvas, 1280 × 720 pixels).
- Custom properties on each section: `--slide-index` and `--slide-number` (numbers), `--slide-heading` (the slide's first heading) and `--slide-chapter` (the latest top-level `#` heading up to and including the slide); empty strings when there is none.

The numbers work in `calc()` and `counter-reset`, the strings in `content:`, for example a footer with the slide number:

```css
.slide::after {
  counter-reset: slide var(--slide-number);
  content: var(--deck-title) " · " counter(slide);
  position: absolute;
  bottom: 24px;
  right: 40px;
}
```

When the note changes, the page replaces only the slides whose content changed, so a template must not rely on state kept in a slide's elements.

## Transitions {#transitions}

Slides change instantly unless the template picks a transition with the `--transition` property, on `:root` for the whole deck or on a slide class for some slides: `none` (the default), `fade`, `slide` or `zoom`. `--transition-duration` sets its length (default `400ms`). The slide being entered decides which transition runs.

```css
:root {
  --transition: fade;
  --transition-duration: 300ms;
}

/* Slides whose first heading has {.chapter} slide in. */
.slide.chapter {
  --transition: slide;
}
```

`slide` moves the deck left going forward and right going back; `zoom` grows the old slide away going forward and shrinks it going back. Transitions run in browsers with view transitions (current Chrome, Edge, Safari and Firefox); elsewhere, and when the system asks for reduced motion, the slide changes instantly. While a transition runs, `<html>` has `data-transition` (the name) and `data-direction` (`forward` or `back`), so a template can write its own animations for `::view-transition-old(root)` and `::view-transition-new(root)`. Pressing a key during a transition finishes it at once and goes on, so no slide is skipped.

An element with a `view-transition-name` moves smoothly from its place on one slide to its place on the next, for example the heading:

```css
.slide h1,
.slide h2 {
  view-transition-name: slide-heading;
}
```

A live update after an edit never runs a transition.

## Step-by-step lists {#steps}

Put `{.steps}` after a slide's first heading to show its list one item at a time:

```markdown
## Next steps {.steps}

- Hire two engineers
- Ship the beta
  - Nested items appear with their parent
- Plan the launch
```

On such a slide each forward key or click on the right half shows the next top-level list item, and only after the last one goes to the next slide. Going back hides the items again one by one; a slide entered going back, or with `End`, shows all of its items, one entered going forward, or with `Home`, none. A reload starts the slide with no items shown. A `{.steps}` slide without a list is an ordinary slide. When you edit the slide being shown, it keeps the items it was showing (at most as many as it now has).

The page gives each such item the class `step`, the shown ones also `step-shown`, and the item shown last also `step-current`. By default hidden items are transparent and slightly lower, keep their room on the slide, and fade and rise in; a template overrides that with its own rules, for example to dim earlier items:

```css
.step.step-shown:not(.step-current) {
  opacity: 0.6;
}
```

The built-in rules sit in a CSS cascade layer, so any rule in your template wins over them whatever its specificity. The class names `slide`, `active` and `entered` are reserved and dropped from a heading's `{.…}`; `steps` works as described here, and any other name is yours to style.

## Boxes {#boxes}

GitHub alerts become coloured boxes on a slide:

```markdown
> [!TIP]
> Press `F` for full screen.
```

The five types are `NOTE`, `TIP`, `IMPORTANT`, `WARNING` and `CAUTION`. A box has a fill tinted with its type's colour, rounded corners and the type's name as a small label on top. A box inside a `{.steps}` list item appears with its item.

In the page a box is a `<div class="markdown-alert markdown-alert-tip">` (the type in lower case), whose first child is a `<p class="markdown-alert-title">` holding an icon (an inline `<svg>`, hidden by default) and the type's name, followed by the box's content. The same markup as in Granit's own rendering of a note, so a template can style `.markdown-alert-title svg` back in. The colours come from the `--box-…` properties below.

## Layouts {#layouts}

Put a layout class after a slide's first heading to arrange the slide. Classes combine, for example `{.split .steps}`.

| Class | Layout |
| --- | --- |
| `title` | A title slide: everything centred, the heading large, the text after it muted. |
| `section` | A chapter divider: the heading large and marked with the accent, centred top to bottom. |
| `center` | The content centred both ways. |
| `split` | Two halves: the heading and text on the left, the first paragraph with an image filling the right half edge to edge. Without an image, the slide's last block moves to the right, so a heading and one paragraph split too; a slide that is nothing but its heading stays one column. |
| `quote` | One large blockquote; its attribution (the paragraph after it, or the quote's own last paragraph) small and muted. |
| `image` | The first paragraph with an image fills the whole slide; the rest of the slide's text sits over it at the bottom. |

```markdown
# Quarterly review {.title}

Q3 2026

---

# Results {.section}

---

## Ask {.center}

Questions?

---

## The new editor {.split}

- Live preview
- Wiki-links

![](editor.png)

---

## Before and after {.split}

It used to take three steps.

- Now it takes one

---

## Words to live by {.quote}

> Simplicity is prerequisite for reliability.

— Edsger W. Dijkstra

---

## Our office {.image}

![](office.jpg)

Stockholm, since 2024
```

Images on consecutive lines are one paragraph, so in `split` they share the right half. In `image`, only the first image of the paragraph is shown.

These class names are the built-in layouts; any rule of your template on them, such as `.slide.title`, still wins.

## Custom properties {#custom-properties}

The built-in look reads its colours, fonts and spacing from custom properties, so a template can be a few lines of variables on `:root`:

```css
:root {
  --slide-bg: #fdfaf3;
  --slide-fg: #222;
  --accent: #c2410c;
  --muted: #6b6b6b;
  --surface: #f1ece1;
  --line: #ddd5c4;
  --font-body: "Inter", sans-serif;
}
```

The defaults in this table are those of the bare component layer, which a template that does not import the built-in one starts from; the built-in template sets its own.

| Property | Default | Used for |
| --- | --- | --- |
| `--slide-bg` | `#15171c` | The slide and the area around it |
| `--slide-fg` | `#e8e6e1` | Text |
| `--accent` | `#f2a65a` | Links, the `section` mark, checkboxes |
| `--muted` | `#9a9ca3` | Secondary text: blockquotes, the `title` subtitle, the `quote` attribution |
| `--surface` | `#1e2128` | The fill of code blocks and inline code |
| `--line` | `#2c3038` | Rules, table lines, the blockquote bar |
| `--font-body` | `system-ui, -apple-system, 'Segoe UI', sans-serif` | Text |
| `--font-heading` | the value of `--font-body` | Headings and the `quote` text |
| `--font-code` | `ui-monospace, 'SF Mono', Menlo, Consolas, monospace` | Code |
| `--slide-padding-x` / `--slide-padding-y` | `72px` / `56px` | The space between the slide's edge and its content |
| `--slide-gap` | `48px` | The space between the halves of a `split` slide |
| `--box-radius` | `14px` | The corners of boxes and code blocks |
| `--box-note`, `--box-tip`, `--box-important`, `--box-warning`, `--box-caution` | `#6ea8fe`, `#7ccf8a`, `#b69cff`, `#f2c15a`, `#f27a6e` | Each box type's label; its fill mixes 14% of it into `--slide-bg` |
| `--code-comment` | the value of `--muted` | Comments in [[#code|highlighted code]] |
| `--code-keyword` | the value of `--box-important` | Keywords |
| `--code-string` | the value of `--box-warning` | Strings |
| `--code-number` | the value of `--box-caution` | Numbers |
| `--code-function` | the value of `--box-tip` | Function names |
| `--code-type` | the value of `--box-note` | Type names |
| `--code-constant` | the value of `--box-caution` | Other constants |
| `--code-punctuation` | the value of `--slide-fg` | Punctuation and operators |

Set them on `:root` for the whole deck, or on a slide class for some slides. The built-in rules are in a CSS cascade layer like the transitions and steps, so a rule of your template on any element wins over them too.

## Code {#code}

A code block in a known language is `<pre data-lang="rust"><code class="language-rust">`, and its text is wrapped in `<span>`s with one of eight classes; text none of them covers (names of variables, for one) stays bare, in the text colour.

| Class | Property | Covers |
| --- | --- | --- |
| `tok-comment` | `--code-comment` | Comments |
| `tok-keyword` | `--code-keyword` | Keywords and storage words such as `fn`, `let`, `def`, `pub`, `i32` |
| `tok-string` | `--code-string` | Strings and characters, quotes included |
| `tok-number` | `--code-number` | Numbers |
| `tok-function` | `--code-function` | Function names, defined or called |
| `tok-type` | `--code-type` | Type, class and trait names |
| `tok-constant` | `--code-constant` | Other constants: `true`, `None`, `self`, escapes |
| `tok-punctuation` | `--code-punctuation` | Punctuation and operators |

The built-in template colours comments muted, keywords amber, types and functions blue, strings green and numbers and constants red, and leaves punctuation in the text colour; each of its colours is easy to read on the code block's fill in both light and dark mode. Change the properties to recolour the code, or style the classes for more (`.slide .tok-comment { font-style: italic; }`). Code longer than 32 KB is shown plain.

## Diagrams {#diagrams}

A fenced `mermaid` block on a slide is drawn as its diagram, the same types the editor draws (see [[notes-and-markdown#diagrams]]). Granit draws it before the page gets it, so the page loads no Mermaid script. A diagram with an error, one Granit does not draw, and one that takes longer than half a second to draw stay a code block on the slide. A slow one is drawn again when you change it, and when the note is presented anew (after you open the cave again or restart Granit).

The diagram is an inline `<svg>` in a `<div class="mermaid">`, and its colours are your template's properties, so it follows a new accent and the system's light or dark mode without a rule of its own:

| Part | Colour |
| --- | --- |
| Node, actor and task fills, quadrants (alternating with the cluster fill) | `--surface` |
| Node, actor and task borders | `--accent` |
| Labels | `--slide-fg` |
| Edges and arrows | `--muted` |
| Cluster, note and grid borders, lifelines | `--line` |
| Cluster and note fills | `--slide-fg` mixed 6 % into `--slide-bg` |
| Pie slices, git branches, mindmap and timeline sections, XY chart bars and lines | `--accent` and the five box colours, then the same six mixed with `--slide-fg` |
| User journey sections and tasks | the same six colours mixed 22 % into `--slide-bg` |
| The gantt chart's critical tasks | `--box-caution` |

Some parts keep fixed colours in both modes: the user journey's faces (cream) and the dots of its actors (greens and others), and colours written in the diagram (`style`, `classDef`). Labels use Mermaid's default font, not `--font-body`, since the boxes are sized for it.

A diagram is centred and never drawn larger than Mermaid lays it out. It shrinks to the slide's width and to the height left under the blocks above it, so a slide with a heading and a diagram fits; in the right half of a `split` slide it shrinks to that half, and inside a list item or a box to half the slide's height. Style it with `.slide .mermaid` and `.slide .mermaid > svg`; the parts inside the SVG are Mermaid's own and may change between versions.

# Decks with the agent {#agent}

The [[ai-agent|agent]] can write a deck for you, or turn a note you already have into one. Its system prompt lists the slide syntax of this page, so "make a presentation about X" works as it is. A skill gives it your conventions for a good deck, and a task makes the common request one command; both are texts to copy, and yours to change. [[skills-and-tasks]] explains how skills and tasks work.

Create them in the **Agent files** tab of the sidebar (name the skill `slides` and the task `deck`, put the `description` line's text in the description field and paste only the text after the closing `---`), or as files in `.granit/agent/` with the texts as given.

> [!NOTE]
> A cave created with Granit 0.14 or earlier has an older paragraph about presentations in its [[system-prompt]], which names layouts that no longer exist. Replace that paragraph (it starts with "A note can be presented as slides") with the one in [[#prompt-paragraph|the last section]], or let the skill carry the rules.

## The slides skill

Save it as `.granit/agent/skills/slides/SKILL.md`:

````markdown
---
name: slides
description: How to write a note that is presented as slides. Use before creating or changing a presentation, a deck, slides or a talk, and when asked to turn a note into one.
---

A presentation is an ordinary note. The user shows it with the Present
button; you only write the note. Follow these rules.

## Structure

- Slides are separated by a line with only `---`, with a blank line before
  and after it.
- Every slide starts with a heading. The class in braces after that heading
  picks the slide's layout.
- The deck opens with `# Title {.title}` and one or two short lines under it
  (subtitle, speaker, date).
- Group the deck into chapters of three to six slides. Each chapter starts
  with a divider slide, `# Chapter name {.section}`. Use level-1 headings
  only for the title and the dividers: the latest one is shown at the bottom
  of every slide after it. Content slides use `##`.
- End with one slide that says what you want from the audience, usually
  `{.center}`.

## One slide, one idea

- A slide that does not fit the screen is cut off. Keep to a heading and at
  most five bullets of one line each, or one paragraph, or one code block of
  at most twelve lines, or one table of at most six rows.
- The heading states the point ("Sync is twice as fast"), not the topic
  ("Performance").
- Split a slide rather than shrink its content. Leave out what the speaker
  will say anyway.
- Speaker notes go in an HTML comment, `<!-- ... -->`, which is not shown.
- Wiki-links show as plain text on slides, so write the words, not links.

## Layouts

- `{.title}`: the opening slide.
- `{.section}`: a chapter divider, a heading and at most one line.
- `{.center}`: one sentence, centred. For a question or a conclusion.
- `{.split}`: text on the left; the slide's image, or without one its last
  block (a list, a code block), on the right.
- `{.quote}`: a blockquote with the quote, then a line with who said it.
- `{.image}`: an image fills the slide, a short text sits over its bottom.
  Only use images that exist in the cave; never invent a file name.
- `{.steps}`: the slide's list appears one item per key press. Use it when
  the order matters or the last item is the point, not on every slide.
  Classes combine: `## Plan {.split .steps}`.

## Boxes and code

- A GitHub alert is a coloured box: `> [!NOTE]`, `> [!TIP]`,
  `> [!IMPORTANT]`, `> [!WARNING]`, `> [!CAUTION]`, with its text on the
  following `> ` lines. At most one or two on a slide, for the thing the
  audience must not miss.
- Give every code block its language (` ```rust `), so it is highlighted.

## Templates

- A note needs no template; it then has the built-in look. Set the
  `presentation` argument of create_note or update_note only when the user
  asks for one of the cave's templates, which the system prompt lists.
- You cannot create or change templates; they are CSS files the user edits.

## Turning a note into a deck

- Keep the original note. Write the deck as a new note named after it, for
  example "Quarterly review (slides)", unless the user asks you to change the
  note itself.
- A deck is not the note with separators added: pick the three to five
  things worth saying, and give each its own chapter or slide.
````

## The deck task

`/deck` with a topic writes a new deck; without one it makes a deck from the open note. Save it as `.granit/agent/tasks/deck.md`:

```markdown
---
description: Write a presentation about the given topic, or from the open note.
---

Load the slides skill with use_skill and follow it.

{% if input %}Write a presentation about: {{ input }}

Search my notes for what they say about it first, and build the deck on that.
{% elif active_note %}Turn [[{{ active_note }}]] into a presentation, as a new
note beside it.
{% else %}Ask me what the presentation should be about.
{% endif %}
Aim for ten to fifteen slides unless I say otherwise. When it is written,
tell me the note's name and list the slide headings.
```

## The system prompt's paragraph {#prompt-paragraph}

This is what a new cave's system prompt says about presentations:

```text
Any note can be presented as slides; the user starts it with the Present button above the note. A note needs no template for that, it gets the built-in look; pass the presentation argument of create_note or update_note only to pick one of the cave's own templates{% if presentations %}; the cave's presentation templates are: {{ presentations | join(sep=", ") }}{% endif %}. When writing a presentation note: separate slides with a horizontal rule (---) with a blank line before it; start each slide with a heading, and the deck with `# Title {.title}`; a level-1 heading names the chapter shown at the bottom of the slides after it; keep each slide brief enough to fit one screen (a heading and a few bullets), because content that does not fit is cut off; HTML comments (<!-- ... -->) are not shown and work as speaker notes; wiki-links render as plain text on slides; a class on a slide's first heading picks its layout: `{.title}` (opening slide), `{.section}` (chapter divider), `{.center}`, `{.split}` (text left, the slide's image or its last block right), `{.quote}` (a blockquote, then a line with the author) and `{.image}` (an image fills the slide); `{.steps}` shows the slide's list one item at a time; GitHub alerts (> [!NOTE], [!TIP], [!IMPORTANT], [!WARNING], [!CAUTION]) are coloured boxes; fenced code with a language is highlighted.
```
