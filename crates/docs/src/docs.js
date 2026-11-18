// Floor docs: search (Ctrl K or /), copy buttons, the phone menu, and "On this page" following
// the reader. Builds every element with textContent: nothing from the index becomes HTML.
(function () {
  "use strict";

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function copy(text, button, label) {
    var done = function () {
      var was = label || button.textContent;
      button.textContent = "Copied";
      setTimeout(function () { button.textContent = was; }, 1500);
    };
    if (navigator.clipboard) navigator.clipboard.writeText(text).then(done, function () {});
  }

  // Copy page as Markdown: the page's own .md.
  document.querySelectorAll(".copy-page").forEach(function (b) {
    b.addEventListener("click", function () {
      fetch(b.getAttribute("data-md")).then(function (r) { return r.text(); }).then(function (t) {
        var span = b.querySelector("span");
        navigator.clipboard.writeText(t).then(function () {
          span.textContent = "Copied";
          setTimeout(function () { span.textContent = "Copy page as Markdown"; }, 1500);
        });
      });
    });
  });
  document.querySelectorAll(".copy-text").forEach(function (b) {
    b.addEventListener("click", function () { copy(b.getAttribute("data-text"), b, "Copy"); });
  });
  // A copy button on each code block.
  document.querySelectorAll(".doc pre").forEach(function (pre) {
    var b = el("button", "copy-code", "Copy");
    b.type = "button";
    b.addEventListener("click", function () { copy(pre.querySelector("code") ? pre.querySelector("code").innerText : pre.innerText, b, "Copy"); });
    pre.appendChild(b);
  });
  // Each cell knows its column's name, for tables stacked on narrow screens.
  document.querySelectorAll(".doc table").forEach(function (t) {
    var names = Array.prototype.map.call(t.querySelectorAll("thead th"), function (th) { return th.textContent.trim(); });
    t.querySelectorAll("tbody tr").forEach(function (tr) {
      Array.prototype.forEach.call(tr.children, function (td, i) {
        if (names[i]) td.setAttribute("data-label", names[i]);
      });
    });
  });
  // Anchors on headings.
  document.querySelectorAll(".doc h2[id], .doc h3[id]").forEach(function (h) {
    var a = el("a", "anchor", "#");
    a.href = "#" + h.id;
    a.setAttribute("aria-label", "Link to this section");
    h.appendChild(a);
  });

  // The phone menu.
  var menu = document.querySelector(".top .menu");
  var sidebar = document.getElementById("sidebar");
  if (menu && sidebar) {
    menu.addEventListener("click", function () {
      var open = sidebar.classList.toggle("open");
      menu.setAttribute("aria-expanded", open ? "true" : "false");
    });
  } else if (menu) {
    menu.style.display = "none";
  }

  // "On this page" follows the section being read.
  var tocLinks = Array.prototype.slice.call(document.querySelectorAll(".toc a[href^='#']"));
  if (tocLinks.length && "IntersectionObserver" in window) {
    var byId = {};
    tocLinks.forEach(function (a) { byId[a.getAttribute("href").slice(1)] = a; });
    var obs = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting && byId[e.target.id]) {
          tocLinks.forEach(function (a) { a.classList.remove("here"); });
          byId[e.target.id].classList.add("here");
        }
      });
    }, { rootMargin: "-80px 0px -70% 0px" });
    document.querySelectorAll(".doc h2[id]").forEach(function (h) { obs.observe(h); });
  }

  // Search.
  var overlay = document.querySelector(".search");
  if (!overlay) return;
  var input = overlay.querySelector("input");
  var results = overlay.querySelector(".search-results");
  var index = null;
  var items = [];
  var active = 0;
  var opener = null;

  function load() {
    if (index) return Promise.resolve(index);
    return fetch("/docs/search.json").then(function (r) { return r.json(); }).then(function (d) {
      index = d;
      return d;
    });
  }

  function open() {
    opener = document.activeElement;
    overlay.hidden = false;
    input.value = "";
    lastQuery = "";
    render([]);
    input.focus();
    load();
  }
  function close() {
    overlay.hidden = true;
    if (opener && opener.focus) opener.focus();
  }

  function marked(text, words) {
    // A span with each matched word in a <mark>, built as text nodes.
    var span = el("span");
    var lower = text.toLowerCase();
    var i = 0;
    while (i < text.length) {
      var best = -1, len = 0;
      words.forEach(function (w) {
        var at = lower.indexOf(w, i);
        if (at !== -1 && (best === -1 || at < best)) { best = at; len = w.length; }
      });
      if (best === -1) { span.appendChild(document.createTextNode(text.slice(i))); break; }
      if (best > i) span.appendChild(document.createTextNode(text.slice(i, best)));
      span.appendChild(el("mark", "", text.slice(best, best + len)));
      i = best + len;
    }
    return span;
  }

  function snippet(text, word) {
    var lower = text.toLowerCase();
    var at = lower.indexOf(word);
    if (at === -1) return "";
    var start = Math.max(0, at - 60);
    var end = Math.min(text.length, at + 100);
    return (start > 0 ? "…" : "") + text.slice(start, end) + (end < text.length ? "…" : "");
  }

  function find(q) {
    var words = q.toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length || !index) return [];
    var out = [];
    index.forEach(function (p) {
      var title = p.title.toLowerCase(), text = p.text.toLowerCase(), desc = (p.description || "").toLowerCase();
      if (!words.every(function (w) { return title.indexOf(w) !== -1 || text.indexOf(w) !== -1 || desc.indexOf(w) !== -1; })) return;
      var score = 0, heading = null, best = 0;
      words.forEach(function (w) {
        if (title.indexOf(w) !== -1) score += 10;
        if (desc.indexOf(w) !== -1) score += 3;
        score += Math.min(10, text.split(w).length - 1);
      });
      p.headings.forEach(function (h) {
        var t = h.text.toLowerCase();
        var n = words.filter(function (w) { return t.indexOf(w) !== -1; }).length;
        if (n > best) { best = n; heading = h; }
      });
      score += best * 5;
      out.push({ p: p, score: score, heading: heading, words: words });
    });
    out.sort(function (a, b) { return b.score - a.score; });
    return out.slice(0, 12);
  }

  function render(found) {
    results.textContent = "";
    items = [];
    active = 0;
    if (!input.value.trim()) {
      results.appendChild(el("div", "empty", "Search guides and reference: try “cron”, “upload”, “Cx”."));
      return;
    }
    if (!found.length) {
      results.appendChild(el("div", "empty", "Nothing matches. Try fewer words."));
      return;
    }
    var section = null;
    found.forEach(function (f) {
      if (f.p.section !== section) {
        section = f.p.section;
        results.appendChild(el("div", "sec", section || "Docs"));
      }
      var a = el("a");
      a.href = "/docs/" + f.p.path + (f.heading ? "#" + f.heading.id : "");
      a.setAttribute("role", "option");
      var strong = el("strong");
      strong.appendChild(marked(f.p.title + (f.heading ? " › " + f.heading.text : ""), f.words));
      a.appendChild(strong);
      a.appendChild(marked(snippet(f.p.text, f.words[0]) || f.p.description || "", f.words));
      results.appendChild(a);
      items.push(a);
    });
    select(0);
  }

  function select(i) {
    if (!items.length) return;
    active = (i + items.length) % items.length;
    items.forEach(function (a, j) { a.setAttribute("aria-selected", j === active ? "true" : "false"); });
    items[active].scrollIntoView({ block: "nearest" });
  }

  var lastQuery = null;
  function update() {
    if (input.value === lastQuery) return;
    lastQuery = input.value;
    load().then(function () { render(find(input.value)); });
  }
  input.addEventListener("input", update);
  // Some input methods (and IMEs) don't send input events reliably: keyup catches the rest.
  input.addEventListener("keyup", update);
  input.addEventListener("keydown", function (e) {
    if (e.key === "ArrowDown") { e.preventDefault(); select(active + 1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); select(active - 1); }
    else if (e.key === "Enter" && items[active]) { e.preventDefault(); window.location.href = items[active].href; }
  });
  overlay.addEventListener("keydown", function (e) { if (e.key === "Escape") close(); });
  overlay.addEventListener("click", function (e) { if (e.target === overlay) close(); });
  document.querySelectorAll(".search-open").forEach(function (b) { b.addEventListener("click", open); });
  document.addEventListener("keydown", function (e) {
    var typing = /^(INPUT|TEXTAREA|SELECT)$/.test((e.target && e.target.tagName) || "");
    if ((e.key === "k" || e.key === "K") && (e.ctrlKey || e.metaKey)) { e.preventDefault(); open(); }
    else if (e.key === "/" && !typing && overlay.hidden) { e.preventDefault(); open(); }
  });

  // Fetch a docs page when the pointer rests on its link (or a finger touches it), so the click
  // shows it from the browser's cache at once (pages may be cached for five minutes). Chromium
  // also prerenders from the page's speculation rules; this covers every browser.
  {
    var fetched = {};
    var timer = null;
    var prefetch = function (a) {
      if (!a || a.origin !== location.origin || a.pathname === location.pathname) return;
      if (!/^\/docs(\/|$)/.test(a.pathname) || /\.(md|txt|json)$|^\/docs\/assets\//.test(a.pathname)) return;
      if (fetched[a.pathname]) return;
      fetched[a.pathname] = true;
      var l = document.createElement("link");
      l.rel = "prefetch";
      l.href = a.pathname;
      document.head.appendChild(l);
    };
    document.addEventListener("mouseover", function (e) {
      var a = e.target.closest && e.target.closest("a[href]");
      clearTimeout(timer);
      if (a) timer = setTimeout(function () { prefetch(a); }, 65);
    });
    document.addEventListener("touchstart", function (e) {
      prefetch(e.target.closest && e.target.closest("a[href]"));
    }, { passive: true });
  }
})();
