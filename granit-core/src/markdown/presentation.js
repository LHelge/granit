// Granit presentation page script: canvas scaling, cursor hiding,
// navigation, fullscreen and live updates. Runs in the browser on the page
// the presentation server serves, with no other script around it.
//
// Keys: arrows, space, PageUp/PageDown, Home/End move between slides;
// F or F11 toggles fullscreen (the browser's own; Escape leaves it). A click
// or tap on the right half advances, on the left half goes back; a click on
// a link opens it in a new tab. The current slide index lives in the URL
// hash so a reload keeps its position.
//
// Live updates: the page listens to `<page>/events` (server-sent events). A
// `change` event fetches `<page>/slides`, the deck as a fragment, and
// applies it: sections whose `data-hash` is unchanged are kept, others
// replaced, added or removed, the body's custom properties updated and the
// current slide kept (clamped when slides were removed). A `closed` event,
// or a connection lost for good, shows a "Presentation ended" notice.
(function () {
  "use strict";

  var root = document.documentElement;
  var current = 0;

  function sectionsOf(parent) {
    return Array.prototype.slice.call(parent.querySelectorAll("section.slide"));
  }
  var slides = sectionsOf(document.body);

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

  // ── Slides ──────────────────────────────────────────────────────

  function show(index) {
    current = Math.max(0, Math.min(slides.length - 1, index));
    slides.forEach(function (slide, i) {
      slide.classList.toggle("active", i === current);
    });
    history.replaceState(null, "", "#" + current);
  }

  function indexFromHash() {
    var parsed = parseInt(location.hash.slice(1), 10);
    return isNaN(parsed) ? 0 : parsed;
  }

  show(indexFromHash());
  window.addEventListener("hashchange", function () {
    if (indexFromHash() !== current) show(indexFromHash());
  });

  // ── Fullscreen ──────────────────────────────────────────────────

  function toggleFullscreen() {
    if (document.fullscreenElement) {
      document.exitFullscreen();
    } else if (root.requestFullscreen) {
      root.requestFullscreen();
    }
  }

  // ── Input ───────────────────────────────────────────────────────

  window.addEventListener("keydown", function (event) {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowDown":
      case "PageDown":
      case " ":
        show(current + 1);
        break;
      case "ArrowLeft":
      case "ArrowUp":
      case "PageUp":
        show(current - 1);
        break;
      case "Home":
        show(0);
        break;
      case "End":
        show(slides.length - 1);
        break;
      case "f":
      case "F":
      case "F11":
        toggleFullscreen();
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
      window.open(link.href, "_blank", "noopener");
    } else if (event.clientX >= window.innerWidth / 2) {
      show(current + 1);
    } else {
      show(current - 1);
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
      return document.importNode(fresh, true);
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
    show(current);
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
        }
      });
  }

  function end() {
    if (ended) return;
    ended = true;
    if (source) source.close();
    var notice = document.createElement("div");
    notice.className = "granit-notice";
    notice.textContent = "Presentation ended";
    document.body.appendChild(notice);
  }

  // The browser reconnects a dropped stream by itself; a few failures in a
  // row without a connection in between mean the server is gone.
  var MAX_FAILURES = 3;
  var failures = 0;
  var source = window.EventSource ? new EventSource(base + "/events") : null;
  if (source) {
    source.addEventListener("open", function () {
      failures = 0;
    });
    source.addEventListener("change", refresh);
    source.addEventListener("closed", end);
    source.addEventListener("error", function () {
      failures += 1;
      if (source.readyState === EventSource.CLOSED || failures >= MAX_FAILURES) end();
    });
  }
})();
