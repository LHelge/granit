---
title: Presentations
category: Notes & Writing
tags: [presentations, slides, notes]
---

Any note can be shown as a slide deck in your web browser. The slides follow the editor as you type, so you can fix a typo during a talk without leaving the slide you are on.

# Presenting a note

Open the note and click **Present** in the bar above it, or press `Cmd/Ctrl+Shift+P`. Granit opens the note's slides in your default browser. The button is shown for notes only, not for templates or the agent's skills and tasks, and it is disabled while the agent's changes to the note wait for review.

The slides are served by Granit itself, on your own computer only: the address is a `127.0.0.1` address with a random part that no other program or web page can guess. Presenting the same note again opens the same deck. The deck lives as long as Granit runs; it ends (the page says so) when you open another cave, restore the cave from a backup, or rename or delete the note.

While the note is presented, every change you make in the editor reaches the slides a moment after you stop typing, including changes not saved yet. The browser stays on the slide you were showing. If you switch to another note, the deck keeps its last text and follows again once you edit the note again.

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

On slides, wiki-links show as their text, task checkboxes are shown but cannot be clicked, and local images load from the cave as in the editor (see [[notes-and-markdown#local-images]]). A fenced `mermaid` block is shown as code. Raw HTML is shown as text, except HTML comments, which are left out: use them for speaker notes that only you see in the note.

# In the browser

| Key | Action |
| --- | --- |
| `→`, `↓`, `Page Down`, `Space` | Next slide |
| `←`, `↑`, `Page Up` | Previous slide |
| `Home` / `End` | First / last slide |
| `F` or `F11` | Full screen on and off |

A click on the right half of a slide goes forward, on the left half back; a link on a slide opens in a new tab. The slide number is part of the address (`#3`), so a reload stays on the same slide. Slides are laid out on a 1280 × 720 canvas that is scaled to fit the window; what does not fit a slide is cut off.

# Templates {#templates}

The look of a deck is a CSS file in the cave's `.granit/presentations/` folder. A note picks one with the `presentation` field of its frontmatter, the file name without `.css`:

```markdown
---
presentation: talk
---
```

uses `.granit/presentations/talk.css`. Other files in the folder, such as fonts or a logo, can be referenced from the CSS by their relative path. A note without the field, or naming a template that does not exist, gets a built-in dark look for now; a later version replaces it with a designed default. An edited template shows when you reload the page.

You can also pick the template in the app: the small arrow beside the **Present** button lists **Default** and the templates in `.granit/presentations/`, with a check on the one the note uses. Picking one writes the `presentation` field and changes nothing else in the note (it first saves what you typed); **Default** removes the field. A template the note names but the folder does not have is listed as well, marked "not found". A deck that is being presented switches to the new look at once, without a reload.

## Writing a template

The page is a plain HTML document. A built-in stylesheet that only handles the mechanics (which slide shows, scaling, clipping) comes first, then your template, so any rule of yours wins.

- Each slide is a `<section class="slide">` in `<body>`; the one shown also has the class `active`. Its content is the slide's Markdown rendered as HTML: `h1`–`h6`, `p`, `ul`, `ol`, `blockquote`, `pre > code`, `table`, `img` and so on.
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

The built-in rules sit in a CSS cascade layer, so any rule in your template wins over them whatever its specificity. The class names `slide` and `active` are reserved and dropped from a heading's `{.…}`; `steps` works as described here, and any other name is yours to style.
