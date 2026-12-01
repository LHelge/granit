// Granit presentation page script: canvas scaling, cursor hiding,
// navigation, steps, transitions, fullscreen and live updates. Runs in the
// browser on the page the presentation server serves, with no other script
// around it.
//
// Keys: arrows, space, PageUp/PageDown, Home/End move between slides;
// F or F11 toggles fullscreen (the browser's own; Escape leaves it); L
// follows the editor's caret again (see below). A click
// or tap on the right half moves forward, on the left half back; a click on
// a link opens it in a new tab. The current slide index lives in the URL
// hash so a reload keeps its slide (its steps start over).
//
// Position: the deck's position is a slide index and, on a `steps` slide,
// how many of its steps are revealed. Forward (→, ↓, Page Down, Space, a
// click on the right half) reveals the next step of the current slide and
// only then goes to the next slide, which starts with no step revealed;
// back (←, ↑, Page Up, a click on the left half) hides the last revealed
// step and only then goes to the previous slide, which is entered complete.
// Home goes to the first slide with no step revealed, End to the last one
// complete. The state is changed at once and drawn by `render`, so key
// presses during a running transition are never lost.
//
// Steps: the top-level list items (`li` not inside another `li`) of a
// section with the class `steps` get the class `step`; the revealed ones
// also `step-shown`, and the most recently revealed one alone `step-current`.
// Nested lists go with their item. A `steps` slide without a list has no
// steps.
//
// Transitions: when the index changes by navigation, the incoming slide's
// computed `--transition` (`none`, the default, `fade`, `slide` or `zoom`;
// anything else is `none`) decides. For any but `none`, where the browser
// has `document.startViewTransition` and the reader does not prefer reduced
// motion, the change runs inside a view transition with `<html>` carrying
// `data-transition="<name>"`, `data-direction="forward|back"` and the
// incoming slide's `--transition-duration` as `--granit-transition-duration`
// in its style until the transition finished; the base stylesheet animates
// `::view-transition-old/new(root)` by those. A transition still running
// when the next one starts is skipped (`skipTransition`). Elsewhere the
// slide switches at once. A template's own `view-transition-name`s are left
// alone, so they morph between slides.
//
// Arrival: the slide entered by a change of slide (and the first one shown
// on load) gets the class `entered` until another slide is entered, so a
// template can animate its content in with CSS; a live update never sets
// it, and a kept section keeps it without replaying (an animation restarts
// only when its slide is shown again).
//
// Live updates: the page listens to `<page>/events` (server-sent events). A
// `change` event fetches `<page>/slides`, the deck as a fragment, and
// applies it: sections whose `data-hash` is unchanged are kept (with their
// classes, so their steps), others replaced, added or removed, the body's
// custom properties updated and the current slide kept (clamped when slides
// were removed), drawn without a transition. When the current slide's
// element was replaced, its revealed steps are kept, at most as many as it
// now has.
//
// Following the editor: a `follow` event (data: a slide index) names the
// slide the editor's caret is in; a tab that follows goes there with all
// its steps shown, after a live update being fetched, and again after every
// live update (so a step typed on it shows). A tab stops following
// once the presenter navigates in it by key or click and follows again on
// `l`, which goes to the slide last named; the choice is kept per tab in
// `sessionStorage`.
(function () {
  "use strict";

  // ── Position (pure) ─────────────────────────────────────────────
  // `counts[i]` is the number of steps of slide i (0 for a plain slide); a
  // position is `{ index, step }`.

  function clamp(value, low, high) {
    return Math.max(low, Math.min(high, value));
  }

  function forward(position, counts) {
    if (!counts.length) return position;
    if (position.step < counts[position.index]) {
      return { index: position.index, step: position.step + 1 };
    }
    if (position.index + 1 < counts.length) {
      return { index: position.index + 1, step: 0 };
    }
    return position;
  }

  function backward(position, counts) {
    if (!counts.length) return position;
    if (position.step > 0) {
      return { index: position.index, step: position.step - 1 };
    }
    if (position.index > 0) {
      return { index: position.index - 1, step: counts[position.index - 1] };
    }
    return position;
  }

  // Going to `index` by the URL hash: entered from the start when moving
  // forward or staying, complete when moving back.
  function jump(position, counts, index) {
    if (!counts.length) return { index: 0, step: 0 };
    index = clamp(index, 0, counts.length - 1);
    return { index: index, step: index < position.index ? counts[index] : 0 };
  }

  // The step classes of item `i` with `revealed` items shown.
  function stepState(i, revealed) {
    return { shown: i < revealed, current: i === revealed - 1 };
  }

  var TRANSITIONS = ["fade", "slide", "zoom"];

  function transitionName(value) {
    var name = String(value || "").trim().toLowerCase();
    return TRANSITIONS.indexOf(name) >= 0 ? name : "none";
  }

  // ── Page ────────────────────────────────────────────────────────

  var root = document.documentElement;
  var position = { index: 0, step: 0 };
  // The section entered last, which carries `entered`.
  var arrived = null;

  function sectionsOf(parent) {
    return Array.prototype.slice.call(parent.querySelectorAll("section.slide"));
  }

  // The step items of a section: its top-level list items when it is a
  // `steps` slide, marked with the `step` class.
  function stepItems(slide) {
    if (!slide.classList.contains("steps")) return [];
    return Array.prototype.slice.call(slide.querySelectorAll("li")).filter(function (item) {
      var outer = item.parentElement && item.parentElement.closest("li");
      return !outer || !slide.contains(outer);
    });
  }

  function prepare(slide) {
    stepItems(slide).forEach(function (item) {
      item.classList.add("step");
    });
  }

  var slides = sectionsOf(document.body);
  slides.forEach(prepare);

  function stepCounts() {
    return slides.map(function (slide) {
      return stepItems(slide).length;
    });
  }

  // ── Canvas scaling ──────────────────────────────────────────────
  // The canvas size is read from the base stylesheet's custom properties
  // so it is defined in exactly one place.

  function canvasSize(name, fallback) {
    var value = parseFloat(getComputedStyle(root).getPropertyValue(name));
    return isNaN(value) ? fallback : value;
  }

  function fitCanvas() {
    var width = canvasSize("--slide-width", 1280);
    var height = canvasSize("--slide-height", 720);
    var scale = Math.min(window.innerWidth / width, window.innerHeight / height);
    root.style.setProperty("--slide-scale", String(scale));
  }

  window.addEventListener("resize", fitCanvas);
  fitCanvas();

  // ── Cursor hiding ───────────────────────────────────────────────

  var cursorTimer = null;
  function showCursor() {
    document.body.classList.remove("cursor-hidden");
    if (cursorTimer !== null) clearTimeout(cursorTimer);
    cursorTimer = setTimeout(function () {
      document.body.classList.add("cursor-hidden");
    }, 3000);
  }
  window.addEventListener("mousemove", showCursor);
  showCursor();

  // ── Drawing ─────────────────────────────────────────────────────

  // Draw the current position: the active slide and its steps.
  function render() {
    slides.forEach(function (slide, i) {
      slide.classList.toggle("active", i === position.index);
      slide.classList.toggle("entered", slide === arrived);
    });
    var slide = slides[position.index];
    if (slide) {
      stepItems(slide).forEach(function (item, i) {
        var state = stepState(i, position.step);
        item.classList.toggle("step-shown", state.shown);
        item.classList.toggle("step-current", state.current);
      });
    }
    history.replaceState(null, "", "#" + position.index);
  }

  var reducedMotion = window.matchMedia
    ? window.matchMedia("(prefers-reduced-motion: reduce)")
    : null;
  var running = null;

  // Move to `next`, animating a change of slide as its template asks.
  function go(next) {
    var from = position.index;
    position = next;
    // A transition still running ends at once, drawing its slide; this
    // change then draws the newest position.
    stopTransition();
    var slide = slides[position.index];
    var name = "none";
    var duration = "";
    if (slide && position.index !== from) {
      arrived = slide;
      var style = getComputedStyle(slide);
      name = transitionName(style.getPropertyValue("--transition"));
      duration = style.getPropertyValue("--transition-duration").trim();
    }
    if (
      name === "none" ||
      !document.startViewTransition ||
      (reducedMotion && reducedMotion.matches)
    ) {
      render();
      return;
    }
    root.setAttribute("data-transition", name);
    root.setAttribute("data-direction", position.index > from ? "forward" : "back");
    if (duration) root.style.setProperty("--granit-transition-duration", duration);
    else root.style.removeProperty("--granit-transition-duration");
    var transition = document.startViewTransition(render);
    running = transition;
    transition.finished.then(
      function () {
        finish(transition);
      },
      function () {
        finish(transition);
      }
    );
  }

  function finish(transition) {
    if (running === transition) clearTransition();
  }

  function stopTransition() {
    if (!running) return;
    running.skipTransition();
    clearTransition();
  }

  function clearTransition() {
    running = null;
    root.removeAttribute("data-transition");
    root.removeAttribute("data-direction");
    root.style.removeProperty("--granit-transition-duration");
  }

  function indexFromHash() {
    var parsed = parseInt(location.hash.slice(1), 10);
    return isNaN(parsed) ? 0 : parsed;
  }

  position = jump(position, stepCounts(), indexFromHash());
  arrived = slides[position.index] || null;
  render();
  window.addEventListener("hashchange", function () {
    if (indexFromHash() !== position.index) go(jump(position, stepCounts(), indexFromHash()));
  });

  // ── Fullscreen ──────────────────────────────────────────────────

  function toggleFullscreen() {
    if (document.fullscreenElement) {
      document.exitFullscreen();
    } else if (root.requestFullscreen) {
      root.requestFullscreen();
    }
  }

  // ── Following the editor ────────────────────────────────────────

  var FOLLOW_KEY = "granit-follow:" + location.pathname;

  function readFollowing() {
    try {
      return window.sessionStorage.getItem(FOLLOW_KEY) !== "off";
    } catch (error) {
      return true;
    }
  }

  function setFollowing(on) {
    following = on;
    try {
      if (on) window.sessionStorage.removeItem(FOLLOW_KEY);
      else window.sessionStorage.setItem(FOLLOW_KEY, "off");
    } catch (error) {
      // Without storage the choice lasts until a reload.
    }
  }

  var following = readFollowing();
  // The slide the editor's caret was last in, `null` before the first
  // `follow` event.
  var followed = null;
  // A `follow` arrived while a live update was fetched.

  // Go to the followed slide, all its steps shown.
  function showFollowed() {
    if (followed === null || !following) return;
    var counts = stepCounts();
    if (!counts.length) return;
    var index = clamp(followed, 0, counts.length - 1);
    if (index !== position.index || counts[index] !== position.step) {
      go({ index: index, step: counts[index] });
    }
  }

  // Navigation by the presenter: this tab stops following.
  function navigate(next) {
    setFollowing(false);
    go(next);
  }

  // ── Input ───────────────────────────────────────────────────────

  window.addEventListener("keydown", function (event) {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowDown":
      case "PageDown":
      case " ":
        navigate(forward(position, stepCounts()));
        break;
      case "ArrowLeft":
      case "ArrowUp":
      case "PageUp":
        navigate(backward(position, stepCounts()));
        break;
      case "Home":
        navigate({ index: 0, step: 0 });
        break;
      case "End": {
        var counts = stepCounts();
        navigate({ index: Math.max(0, counts.length - 1), step: counts[counts.length - 1] || 0 });
        break;
      }
      case "f":
      case "F":
      case "F11":
        toggleFullscreen();
        break;
      case "l":
      case "L":
        setFollowing(true);
        if (!fetching) showFollowed();
        break;
      default:
        return;
    }
    // Space and the page keys would otherwise scroll the page.
    event.preventDefault();
  });

  // Clicks navigate. A link opens in a new tab, so the deck never
  // navigates away from itself.
  window.addEventListener("click", function (event) {
    event.preventDefault();
    var link = event.target.closest ? event.target.closest("a[href]") : null;
    if (link) {
      // Only web and mail links open: a `javascript:` link from a note
      // would run in this page's origin, which serves the cave's files.
      if (/^(https?|mailto):$/.test(link.protocol)) {
        window.open(link.href, "_blank", "noopener");
      }
    } else if (event.clientX >= window.innerWidth / 2) {
      navigate(forward(position, stepCounts()));
    } else {
      navigate(backward(position, stepCounts()));
    }
  });

  // ── Live updates ────────────────────────────────────────────────

  var base = location.pathname.replace(/\/+$/, "");
  var fetching = false;
  var again = false;
  var ended = false;

  // Copied from a fresh section onto a kept one, whose content and classes
  // are the same (its hash says so) but whose place in the deck may not be.
  var MOVING_ATTRIBUTES = ["data-index", "data-number", "style"];

  function apply(html) {
    var deck = new DOMParser().parseFromString(html, "text/html").getElementById("granit-deck");
    if (!deck) return;
    document.body.setAttribute("style", deck.getAttribute("style") || "");
    var template = deck.getAttribute("data-template");
    var link = document.querySelector('head link[rel="stylesheet"]');
    if (template && link && link.getAttribute("href") !== template) {
      link.setAttribute("href", template);
    }

    var kept = {};
    slides.forEach(function (slide) {
      var hash = slide.getAttribute("data-hash");
      (kept[hash] = kept[hash] || []).push(slide);
    });
    var next = sectionsOf(deck).map(function (fresh) {
      var same = kept[fresh.getAttribute("data-hash")];
      if (same && same.length) {
        var slide = same.shift();
        MOVING_ATTRIBUTES.forEach(function (name) {
          var value = fresh.getAttribute(name);
          if (value === null) slide.removeAttribute(name);
          else slide.setAttribute(name, value);
        });
        return slide;
      }
      var imported = document.importNode(fresh, true);
      prepare(imported);
      return imported;
    });
    Object.keys(kept).forEach(function (hash) {
      kept[hash].forEach(function (slide) {
        slide.parentNode.removeChild(slide);
      });
    });
    // Sections go before the page script, in the new order (moving a kept
    // one keeps its element, so its images are not loaded again).
    var anchor = document.querySelector("body > script");
    next.forEach(function (slide) {
      document.body.insertBefore(slide, anchor);
    });
    slides = next;

    // The current slide stays, drawn without a transition (one running is
    // finished at once), with as many steps revealed as before, where it
    // still has that many: a kept element is drawn as it was, a replaced
    // one gets the position the old one had.
    stopTransition();
    var index = clamp(position.index, 0, Math.max(0, slides.length - 1));
    var counts = stepCounts();
    position = { index: index, step: clamp(position.step, 0, counts[index] || 0) };
    render();
  }

  function refresh() {
    if (fetching) {
      again = true;
      return;
    }
    fetching = true;
    fetch(base + "/slides", { cache: "no-store" })
      .then(function (response) {
        if (!response.ok) throw new Error("HTTP " + response.status);
        return response.text();
      })
      .then(apply)
      .catch(function () {})
      .then(function () {
        fetching = false;
        if (again && !ended) {
          again = false;
          refresh();
        } else {
          // The followed slide is one of the slides just applied; and a
          // step just typed on it is shown (its element was replaced
          // with the old count of steps revealed).
          showFollowed();
        }
      });
  }

  function onFollow(event) {
    var index = parseInt(event.data, 10);
    if (isNaN(index)) return;
    followed = index;
    if (!fetching) showFollowed();
  }

  function end(reason) {
    if (ended) return;
    ended = true;
    if (window.console) console.warn("Granit: presentation ended: " + reason);
    if (source) source.close();
    var notice = document.createElement("div");
    notice.className = "granit-notice";
    notice.textContent = "Presentation ended";
    document.body.appendChild(notice);
  }

  // The browser reconnects a dropped stream by itself. One it gave up on
  // (Firefox does when the load is stopped, as Escape does) is opened again
  // here, unless the deck is gone: only the server's `closed`, a deck it no
  // longer has, or a server that stays unreachable ends the presentation.
  var MAX_FAILURES = 3;
  var RETRY_MS = 1000;
  var failures = 0;
  var source = null;
  var retrying = false;

  function retry() {
    if (ended || retrying) return;
    retrying = true;
    setTimeout(function () {
      fetch(base + "/slides", { cache: "no-store" }).then(
        function (response) {
          retrying = false;
          if (response.ok) connect();
          else end("the deck is gone (HTTP " + response.status + ")");
        },
        function () {
          retrying = false;
          failures += 1;
          if (failures >= MAX_FAILURES) end("Granit does not answer");
          else retry();
        }
      );
    }, RETRY_MS);
  }

  function connect() {
    if (ended || !window.EventSource) return;
    if (source) source.close();
    source = new EventSource(base + "/events");
    source.addEventListener("open", function () {
      failures = 0;
    });
    source.addEventListener("change", refresh);
    source.addEventListener("follow", onFollow);
    source.addEventListener("closed", function () {
      end("Granit closed the deck");
    });
    source.addEventListener("error", function (event) {
      if (event.target !== source) return;
      if (source.readyState === EventSource.CLOSED) {
        retry();
        return;
      }
      failures += 1;
      if (failures >= MAX_FAILURES) end("the event stream keeps failing");
    });
  }

  connect();
})();
