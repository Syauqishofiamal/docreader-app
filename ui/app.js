// DocReader frontend. Plain JS, no framework, no build step.
// Security rule: document content only ever reaches the page through
// createElement + textContent. innerHTML is never used.
"use strict";

(function () {
  const $ = (id) => document.getElementById(id);
  const TAURI = window.__TAURI__;
  const MOCK = !TAURI && window.DocReaderMock;
  const app = $("app"), view = $("view");

  // ---------- DOM helpers ----------
  function el(tag, props, children) {
    const n = document.createElement(tag);
    if (props) for (const [k, v] of Object.entries(props)) {
      if (v == null || v === false) continue;
      if (k === "text") n.textContent = v;
      else if (k === "class") n.className = v;
      else if (k.startsWith("on")) n.addEventListener(k.slice(2), v);
      else n.setAttribute(k, v === true ? "" : v);
    }
    if (children) for (const c of children) if (c != null && c !== false) n.append(typeof c === "string" ? document.createTextNode(c) : c);
    return n;
  }
  function icon(paths) {
    const ns = "http://www.w3.org/2000/svg";
    const s = document.createElementNS(ns, "svg");
    s.setAttribute("viewBox", "0 0 24 24"); s.setAttribute("aria-hidden", "true");
    for (const d of paths) { const p = document.createElementNS(ns, "path"); p.setAttribute("d", d); s.append(p); }
    return s;
  }

  // Format icons, with a dark tile fallback for unknown or damaged files.
  const ICON_ART = {
    pdf: "assets/icon-pdf.jpg",
    docx: "assets/icon-docx.jpg", odt: "assets/icon-odt.jpg", rtf: "assets/icon-rtf.jpg",
    xlsx: "assets/icon-xlsx.jpg", xlsm: "assets/icon-xlsm.jpg", xlsb: "assets/icon-xlsb.jpg", xls: "assets/icon-xls.jpg",
    ods: "assets/icon-ods.jpg", csv: "assets/icon-csv.jpg", tsv: "assets/icon-tsv.jpg", tab: "assets/icon-tsv.jpg",
    pptx: "assets/icon-pptx.jpg",
    epub: "assets/icon-epub.jpg",
    json: "assets/icon-json.jpg", geojson: "assets/icon-json.jpg",
    xml: "assets/icon-xml.jpg", svg: "assets/icon-xml.jpg", plist: "assets/icon-xml.jpg",
    md: "assets/icon-md.jpg", markdown: "assets/icon-md.jpg", mdown: "assets/icon-md.jpg", mkd: "assets/icon-md.jpg",
    txt: "assets/icon-txt.jpg", text: "assets/icon-txt.jpg", log: "assets/icon-txt.jpg",
    jpg: "assets/icon-jpg.jpg", jpeg: "assets/icon-jpg.jpg", jfif: "assets/icon-jpg.jpg",
    png: "assets/icon-png.jpg", webp: "assets/icon-webp.jpg", gif: "assets/icon-gif.jpg",
  };
  const FAMILY = {
    xlsx: "sheet", xlsm: "sheet", xls: "sheet", xlsb: "sheet", ods: "sheet", csv: "sheet", tsv: "sheet", tab: "sheet",
    docx: "word", odt: "word", rtf: "word",
    pptx: "slides", epub: "book", pdf: "pdf",
    json: "code", geojson: "code", xml: "code", svg: "code", plist: "code",
    md: "text", markdown: "text", mdown: "text", mkd: "text", txt: "text", text: "text", log: "text",
    jpg: "image", jpeg: "image", jfif: "image", png: "image", webp: "image", gif: "image",
  };
  const PAGE_ICON = ["M7 3h7l5 5v12a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z", "M14 3v5h5"];
  const SLIDES_ICON = ["M3.5 5h17v11h-17z", "M12 16v3.5M8.5 19.5h7", "M7 9h6M7 12h4"];
  const BOOK_ICON = ["M12 6.5C10 5 7.5 4.5 4.5 4.8v13c3-.3 5.5.2 7.5 1.7 2-1.5 4.5-2 7.5-1.7v-13C16.5 4.5 14 5 12 6.5z", "M12 6.5v13"];
  const PICTURE_ICON = ["M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z", "M4 16l4.5-4.5 4 4 2.5-2.5L20 18", "M15.5 8.5h.01"];
  function fileIcon(format) {
    const f = String(format || "").toLowerCase();
    if (ICON_ART[f]) {
      return el("span", { class: "ficon art", "aria-hidden": "true" }, [el("img", { src: ICON_ART[f], alt: "", width: "40", height: "40" })]);
    }
    const fam = FAMILY[f] || "bad";
    return el("span", { class: "ficon tile f-" + fam, "aria-hidden": "true" }, [
      icon(fam === "image" ? PICTURE_ICON : fam === "slides" ? SLIDES_ICON : fam === "book" ? BOOK_ICON : PAGE_ICON),
      el("span", { class: "flabel", text: FAMILY[f] ? f.toUpperCase() : "?" }),
    ]);
  }
  const extOf = (name) => { const m = /\.([a-z0-9]{1,5})$/i.exec(name || ""); return m ? m[1].toLowerCase() : ""; };

  // ---------- backend: real Rust commands in the app, sample data in the browser ----------
  const backend = {
    // The app: Rust shows the picker, keeps the file, and parses it. The page never sees a path.
    async pick() { return MOCK ? null : TAURI.core.invoke("pick_file"); },
    async openPicked() { return TAURI.core.invoke("open_picked_file"); },
    async openSample(id) { return MOCK.open(id); },
    async pdfData() {
      if (MOCK) return MOCK.pdfData ? MOCK.pdfData() : null;
      return new Uint8Array(await TAURI.core.invoke("pdf_bytes"));
    },
    async pdfPage(i) { return MOCK ? MOCK.pdfPage(i) : null; },
    async imageData() {
      if (MOCK) return MOCK.imageData ? MOCK.imageData(current && current.name) : null;
      return new Uint8Array(await TAURI.core.invoke("image_bytes"));
    },
    // A picture stored inside the open document (slides, Word, e-books), by its name in the file.
    async partPicture(name) {
      if (MOCK) return MOCK.partPicture ? MOCK.partPicture(name) : null;
      return new Uint8Array(await TAURI.core.invoke("part_picture", { name }));
    },
    // Hides the phone's status and navigation bars (pictures and slide shows).
    async setFullscreen(on) { return MOCK ? null : TAURI.core.invoke("set_fullscreen", { on }); },
    // Recent files: Rust keeps where each one is; the page sees ids and names only.
    async recent() { return MOCK ? MOCK.recent() : TAURI.core.invoke("recent_files"); },
    async openRecent(id) { return TAURI.core.invoke("open_recent", { id }); },
    async removeRecent(id) { return MOCK ? MOCK.removeRecent(id) : TAURI.core.invoke("remove_recent", { id }); },
    async clearRecent() { return MOCK ? MOCK.clearRecent() : TAURI.core.invoke("clear_recent"); },
  };

  // ---------- settings ----------
  const store = {
    get(k, d) { try { return localStorage.getItem(k) ?? d; } catch { return d; } },
    set(k, v) { try { localStorage.setItem(k, v); } catch { /* storage unavailable */ } },
  };
  // The page always carries the theme in use; "Auto" follows the phone and updates live.
  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  let themeChoice = "system";
  function applyTheme(t) {
    themeChoice = t;
    const used = t === "system" ? (systemDark.matches ? "dark" : "light") : t;
    document.documentElement.setAttribute("data-theme", used);
    for (const r of document.querySelectorAll('input[name="theme"]')) r.checked = r.value === t;
    store.set("theme", t);
  }
  systemDark.addEventListener("change", () => { if (themeChoice === "system") applyTheme("system"); });
  function applyScale(pct) {
    document.documentElement.style.setProperty("--scale", String(pct / 100));
    $("font-size").value = pct;
    $("font-size-value").textContent = pct + "%";
    store.set("scale", String(pct));
    remeasure();
  }
  // Style: "steel" (the app's own dark-metal look) or "clean" (an office-suite look).
  function applyStyle(s) {
    const style = s === "clean" ? "clean" : "steel";
    document.documentElement.setAttribute("data-style", style);
    for (const r of document.querySelectorAll('input[name="style"]')) r.checked = r.value === style;
    store.set("style", style);
  }
  for (const r of document.querySelectorAll('input[name="style"]')) r.addEventListener("change", () => applyStyle(r.value));
  for (const r of document.querySelectorAll('input[name="theme"]')) r.addEventListener("change", () => applyTheme(r.value));
  $("font-size").addEventListener("input", (e) => applyScale(Number(e.target.value)));

  // Clearing Recent deletes the private copies too, so it asks for a second tap.
  let clearArmed = null;
  $("clear-recent").addEventListener("click", async () => {
    const b = $("clear-recent");
    if (!clearArmed) {
      b.textContent = "Tap again to clear all";
      clearArmed = setTimeout(() => { clearArmed = null; b.textContent = "Clear recent files"; }, 4000);
      return;
    }
    clearTimeout(clearArmed); clearArmed = null;
    b.textContent = "Clear recent files";
    try { await backend.clearRecent(); toast("Recent files cleared"); } catch { toast("Couldn't clear recent files"); }
    if (app.dataset.mode === "home") showHome();
  });

  // ---------- dialogs ----------
  // One sheet at a time. Opening one adds a step to the page history, so the
  // phone's Back gesture closes the sheet (and doesn't leave the app from the
  // start screen); closing it any other way takes that step back out.
  let sheetInHistory = false;
  function openSheet(d) {
    if (!d.open) d.showModal();
    for (const o of document.querySelectorAll("dialog[open]")) if (o !== d) o.close();
    if (!sheetInHistory) { history.pushState({ sheet: true }, ""); sheetInHistory = true; }
  }
  for (const d of document.querySelectorAll("dialog")) {
    d.addEventListener("click", (e) => { if (e.target === d || e.target.closest("[data-close]")) d.close(); });
    d.addEventListener("close", () => {
      if (sheetInHistory && !document.querySelector("dialog[open]")) { sheetInHistory = false; ignorePop = true; history.back(); }
    });
  }
  $("btn-settings").addEventListener("click", () => openSheet($("settings-dialog")));

  // About: the version, and the licences of the open-source parts (ui/licenses.txt,
  // written by scripts/gen_licenses.py).
  (TAURI ? TAURI.app.getVersion() : Promise.resolve("preview"))
    .then((v) => { $("app-version").textContent = v; }).catch(() => {});
  $("open-licenses").addEventListener("click", async () => {
    const pre = $("licenses-text");
    openSheet($("licenses-dialog"));
    if (pre.dataset.loaded) return;
    try {
      const r = await fetch("licenses.txt");
      if (!r.ok) throw new Error(String(r.status));
      pre.textContent = await r.text();
      pre.dataset.loaded = "1";
    } catch { pre.textContent = "Couldn't load the licence list."; }
  });

  // ---------- toast ----------
  let toastTimer;
  function toast(msg) {
    const t = $("toast");
    t.textContent = msg; t.hidden = false;
    t.style.animation = "none"; void t.offsetWidth; t.style.animation = "";
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { t.hidden = true; }, 3500);
  }

  // ---------- formatting ----------
  function fmtSize(b) {
    if (b == null) return "";
    const u = ["B", "KB", "MB", "GB"]; let i = 0, n = b;
    while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
    return (i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)) + " " + u[i];
  }
  function fmtDate(iso) {
    if (!iso) return null;
    const d = new Date(iso);
    return isNaN(d) ? iso : d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  }
  const isNum = (s) => /^[+−-]?[\d.,]+%?$/.test(s) && /\d/.test(s);
  const plural = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;

  // ---------- screen state ----------
  let current = null, viewCtl = null;

  // Each screen sets the accent of its file type (see --acc in app.css).
  const familyOf = (format) => FAMILY[String(format || "").toLowerCase()] || "";
  function setMode(mode, title, meta, format) {
    app.dataset.mode = mode;
    document.body.dataset.kind = mode === "home" ? "" : mode === "error" ? "bad" : familyOf(format);
    const docLike = mode !== "home";
    const h1 = $("doc-title");
    h1.textContent = title; h1.classList.toggle("wordmark", !docLike);
    $("doc-meta").textContent = meta || "";
    $("doc-meta").hidden = !meta;
    $("btn-back").hidden = !docLike;
    $("bar-icon").replaceChildren(...(docLike ? [fileIcon(mode === "error" ? "?" : format)] : []));
    $("bar-icon").hidden = !docLike;
    $("doc-tools").hidden = mode !== "doc";
    $("btn-search").hidden = false; // pictures hide it (nothing to search)
    $("btn-present").hidden = true;
    if (layer) leaveLayer();
    dropParts();
    $("dock").hidden = mode !== "home";
    $("progress").hidden = mode !== "loading";
    $("page-pill").hidden = true;
    $("zoom-bar").hidden = true;
    dropPhoto();
    $("sheet-tabs").hidden = true;
    $("cellbar").hidden = true;
    if (mode !== "doc") closeSearch();
  }

  // ---------- home ----------
  // With recent files: a searchable, filterable Recent list (like office apps).
  // Without: a welcome screen saying what DocReader opens. Open file is always there.
  function showHome() {
    current = null; viewCtl = null;
    setMode("home", "DocReader", "");
    $("notices").replaceChildren();
    const home = el("section", { class: "home" });
    view.replaceChildren(home);
    view.scrollTo(0, 0);
    backend.recent().catch(() => []).then((items) => {
      if (app.dataset.mode !== "home" || !home.isConnected) return;
      const has = items.length > 0;
      home.classList.toggle("has-recent", has);
      home.replaceChildren(has ? recentHome(items) : appHome());
      $("bar-icon").replaceChildren(...(has ? [el("img", { class: "app-logo", src: "assets/logo.jpg", alt: "", width: "36", height: "36" })] : []));
      $("bar-icon").hidden = !has;
    });
  }

  // "Today 10:31", "Yesterday", "Mon", "12 Nov", "12 Nov 2025".
  function when(seconds) {
    const d = new Date(seconds * 1000), now = new Date();
    const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
    const days = Math.round((day(now) - day(d)) / 86400000);
    if (days <= 0) return "Today " + d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    if (days === 1) return "Yesterday";
    if (days < 7) return d.toLocaleDateString(undefined, { weekday: "short" });
    return d.toLocaleDateString(undefined, d.getFullYear() === now.getFullYear() ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" });
  }

  const FILTERS = [["all", "All"], ["pdf", "PDF"], ["word", "Word"], ["sheet", "Excel"], ["slides", "Slides"], ["book", "Books"], ["image", "Photos"], ["text", "Text"]];
  const filterOf = (format) => { const f = familyOf(format); return f === "code" ? "text" : f; };

  function recentHome(items) {
    let filter = "all", query = "";
    const rows = items.map((it) => {
      const li = el("li", { "data-filter": filterOf(it.format), "data-name": it.name.toLowerCase() }, [
        el("button", { class: "file-row", onclick: () => openRecentItem(it) }, [
          fileIcon(it.format),
          el("span", { class: "file-main" }, [
            el("span", { class: "file-name", text: it.name }),
            el("span", { class: "file-desc", text: `${it.source} · ${when(it.opened_at)}` + (it.can_open ? "" : " · too big to keep") }),
          ]),
        ]),
        el("button", { class: "icon-btn row-more", "aria-label": "More options for " + it.name, onclick: () => rowMenu(it) },
          [icon(["M12 5.5v.01M12 12v.01M12 18.5v.01"])]),
      ]);
      return li;
    });
    const noMatch = el("p", { class: "no-match", text: "No recent files match.", hidden: true });
    function apply() {
      let shown = 0;
      for (const li of rows) {
        const ok = (filter === "all" || li.dataset.filter === filter) && (!query || li.dataset.name.includes(query));
        li.hidden = !ok; if (ok) shown++;
      }
      noMatch.hidden = shown > 0;
    }
    const present = new Set(items.map((it) => filterOf(it.format)));
    const chips = FILTERS.filter(([key]) => key === "all" || present.has(key)).map(([key, label]) =>
      el("button", { class: "chip", "aria-pressed": String(key === "all"), onclick: (e) => {
        filter = key;
        for (const c of chips) c.setAttribute("aria-pressed", String(c === e.currentTarget));
        apply();
      } }, [label]));
    const search = el("input", { type: "search", placeholder: "Search recent files", "aria-label": "Search recent files", autocomplete: "off", enterkeyhint: "search" });
    search.addEventListener("input", () => { query = search.value.trim().toLowerCase(); apply(); });
    return el("div", { class: "recent" }, [
      el("label", { class: "home-search" }, [icon(["M10.5 4a6.5 6.5 0 1 0 0 13a6.5 6.5 0 1 0 0-13z", "M15.5 15.5L20 20"]), search]),
      chips.length > 2 ? el("div", { class: "chips", role: "group", "aria-label": "Show" }, chips) : null,
      el("h2", { class: "list-head", text: "Recent" }),
      el("ul", { class: "file-list" }, rows),
      noMatch,
      el("p", { class: "meta offline-line" }, [icon(["M12 3l7 3v5c0 4.5-3 8.5-7 10-4-1.5-7-5.5-7-10V6z", "M9 12l2 2 4-4"]), "Offline · your files never leave your phone"]),
    ]);
  }

  async function openRecentItem(it) {
    if (MOCK) { const s = MOCK.samples.find((x) => x.id === it.id); if (s) openSample(s); return; }
    if (!it.can_open) { toast(`Open “${it.name}” again from ${it.source}. It was too big to keep a copy.`); return; }
    let name = it.name;
    try {
      name = await backend.openRecent(it.id);
      showLoading(name);
      showResult(await backend.openPicked());
    } catch (e) { showError(e, name); }
  }

  // ⋮ on a recent file: open it, or take it off the list.
  let menuItem = null;
  function rowMenu(it) {
    menuItem = it;
    $("row-title").textContent = it.name;
    $("row-meta").textContent = [it.format.toUpperCase(), fmtSize(it.size), it.source, when(it.opened_at)].join(" · ");
    openSheet($("row-dialog"));
  }
  $("row-open").addEventListener("click", () => { $("row-dialog").close(); if (menuItem) openRecentItem(menuItem); });
  $("row-remove").addEventListener("click", async () => {
    $("row-dialog").close();
    if (!menuItem) return;
    try { await backend.removeRecent(menuItem.id); toast(`Removed “${menuItem.name}” from Recent`); } catch { toast("Couldn't remove it"); }
    showHome();
  });

  // The start screen: what DocReader is, what it opens, and the one thing to do (the Open file button below).
  const SHOWCASE = [
    ["pdf", "PDF"], ["docx", "Word"], ["xlsx", "Excel"], ["pptx", "Slides"],
    ["epub", "Books"], ["jpg", "Photos"], ["json", "Code"], ["txt", "Text"],
  ];
  function appHome() {
    return el("div", { class: "hero" }, [
      el("div", { class: "hero-logo" }, [el("img", { src: "assets/logo.jpg", alt: "", width: "120", height: "120" })]),
      el("h2", { class: "hero-title", text: "Open a document" }),
      el("p", { class: "hero-text", text: "PDFs, Word files, spreadsheets, slides, e‑books, photos and text files, read right on your phone." }),
      el("ul", { class: "format-grid", "aria-label": "File types DocReader opens" },
        SHOWCASE.map(([f, name]) => el("li", null, [fileIcon(f), el("span", { text: name })]))),
      el("div", { class: "hero-more" }, [el("span", { text: "Also opens" }),
        el("ul", { class: "ext-chips" }, ["odt", "rtf", "xls", "xlsm", "xlsb", "ods", "csv", "tsv", "png", "webp", "gif", "xml", "md"].map((x) => el("li", { text: x })))]),
      el("p", { class: "offline-badge" }, [icon(["M12 3l7 3v5c0 4.5-3 8.5-7 10-4-1.5-7-5.5-7-10V6z", "M9 12l2 2 4-4"]), el("span", null, [el("b", { text: "Works offline." }), " Your files never leave your phone."])]),
    ]);
  }

  async function onOpenClick() {
    if (MOCK) { toast("In the app, this opens your phone's file picker. Try a sample file."); return; }
    let name;
    try {
      name = await backend.pick();
      if (!name) return; // cancelled
      showLoading(name);
      showResult(await backend.openPicked());
    } catch (e) { showError(e, name); }
  }
  $("btn-open").addEventListener("click", onOpenClick);

  async function openSample(s) {
    showLoading(s.name);
    try { showResult(await backend.openSample(s.id)); } catch (e) { showError(e, s.name); }
  }

  // Android's back gesture walks the page history: opening a file adds one
  // step, so Back returns to the start screen instead of closing the app.
  let docInHistory = false;
  function enterDocHistory() { if (!docInHistory) { history.pushState({ doc: true }, ""); docInHistory = true; } }
  function goHome() { if (docInHistory) history.back(); else showHome(); }
  window.addEventListener("popstate", () => {
    if (ignorePop) { ignorePop = false; return; } // a layer or sheet we closed ourselves
    if (sheetInHistory) { // Back closes the open sheet first
      sheetInHistory = false;
      for (const o of document.querySelectorAll("dialog[open]")) o.close();
      return;
    }
    if (layer) { const close = layer; layer = null; close(); return; } // Back closes full screen first
    docInHistory = false;
    const open = document.querySelector("dialog[open]");
    if (open) { open.close(); if (app.dataset.mode !== "home") enterDocHistory(); return; }
    if (app.dataset.mode !== "home") showHome();
  });

  function showLoading(name) {
    enterDocHistory();
    const format = extOf(name);
    setMode("loading", name, "Opening…", format);
    $("notices").replaceChildren();
    const busy = { role: "progressbar", "aria-label": "Opening the file" };
    view.replaceChildren(familyOf(format) === "sheet"
      ? el("div", { class: "skeleton-grid", ...busy }, Array.from({ length: 60 }, () => el("i")))
      : el("div", { class: "skeleton-desk", ...busy }, [el("div", { class: "skeleton" }, Array.from({ length: 8 }, () => el("i")))]));
  }

  function showError(e, name) {
    setMode("error", name || "DocReader", "Couldn't open");
    $("notices").replaceChildren();
    view.replaceChildren(el("section", { class: "error-page" }, [
      el("div", { class: "error-mark" }, [fileIcon("?")]),
      el("h2", { text: "Can't open this file" }),
      // Only the generic message is shown; details go to the log in the app.
      el("p", { text: (e && e.message) || "It may be damaged, or it isn't a format DocReader can read." }),
      el("div", { class: "error-actions" }, [
        el("button", { class: "primary-btn", onclick: onOpenClick }, [icon(["M4 7.5A1.5 1.5 0 0 1 5.5 6H10l2 2h6.5A1.5 1.5 0 0 1 20 9.5v8a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 17.5z", "M12 11v5M9.5 13.5h5"]), "Open another file"]),
        el("button", { class: "secondary-btn", onclick: goHome, text: "Back to start" }),
      ]),
    ]));
  }

  // ---------- result ----------
  function showResult(res) {
    current = res;
    const doc = res.document, notes = [];
    const count = doc.kind === "sheet" ? plural(doc.sheets.length, "sheet")
      : doc.kind === "pages" && doc.page_count ? plural(doc.page_count, "page")
      : doc.kind === "slides" ? plural(doc.slides.length, "slide")
      : doc.kind === "image" ? `${doc.width.toLocaleString()} × ${doc.height.toLocaleString()}` : null;
    setMode("doc", res.name, [res.format.toUpperCase(), fmtSize(res.size), count].filter(Boolean).join(" · "), res.format);
    if (res.extension_mismatch) {
      const m = res.extension_mismatch;
      const label = m.actual_label || m.actual.toUpperCase(), article = /^[aeiou]/i.test(label) ? "an " : "a ";
      notes.push(el("p", { class: "notice calm" }, ["Named ", el("b", { text: "." + m.claimed }), ", but it's really " + article, el("b", { text: label }), ". Opened it as that."]));
    }
    if (doc.kind === "sheet" && doc.sheets.some((s) => s.truncated)) {
      notes.push(el("p", { class: "notice" }, ["Large file: only the first ", el("b", { text: "200,000 cells" }), " are loaded, so your phone stays fast."]));
    }
    if (doc.kind === "flow" && doc.truncated) {
      notes.push(el("p", { class: "notice" }, ["Very long document: only the first part is shown."]));
    }
    if (doc.kind === "slides" && doc.truncated) {
      notes.push(el("p", { class: "notice" }, ["Very large presentation: some slides or shapes are left out, so your phone stays fast."]));
    }
    if (doc.kind === "slides" && !doc.slides.length) {
      notes.push(el("p", { class: "notice calm" }, ["This presentation has no slides."]));
    }
    if (doc.kind === "text" && doc.truncated) {
      notes.push(el("p", { class: "notice" }, ["Large file: showing the first ", el("b", { text: "5 MB" }), " of text."]));
    }
    $("notices").replaceChildren(...notes);
    view.scrollTo(0, 0);
    if (doc.kind === "sheet") viewCtl = renderSheets(doc);
    else if (doc.kind === "flow") viewCtl = renderFlow(doc);
    else if (doc.kind === "text") viewCtl = renderText(doc);
    else if (doc.kind === "pages") viewCtl = renderPages(doc);
    else if (doc.kind === "slides") viewCtl = renderSlides(doc);
    else if (doc.kind === "image") { viewCtl = renderImage(doc); $("btn-search").hidden = true; }
    else showError(null, res.name);
    view.focus({ preventScroll: true });
  }

  // ---------- sheets (spreadsheet grid) ----------
  const ROW_CHUNK = 500;
  let remeasure = () => {};
  let selectedCell = null;
  function colName(n) {
    let s = "";
    for (n += 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s;
    return s;
  }

  function renderSheets(doc) {
    let sheet, table, tbody, rendered = 0, width = 0, headIdx = -1, gridZoom = 1;
    // Pinch scales the grid, like a spreadsheet app.
    zoomCtl = { get: () => gridZoom, set: (z) => { gridZoom = z; table.style.setProperty("--gz", String(z)); remeasure(); }, min: 0.5, max: 2.5 };
    let matches = [], hitIdx = -1, query = "";
    const tabs = $("sheet-tabs");
    const foot = el("div", { class: "sheet-foot" });

    tabs.replaceChildren(...doc.sheets.map((s, i) => el("button", {
      class: "sheet-tab", role: "tab", "aria-selected": "false", onclick: () => select(i),
    }, [s.name, s.hidden ? el("span", { class: "tag", text: "hidden" }) : null])));
    tabs.setAttribute("role", "tablist");
    tabs.hidden = false;
    $("cellbar").hidden = false;

    function select(i) {
      [...tabs.children].forEach((t, j) => t.setAttribute("aria-selected", String(j === i)));
      sheet = doc.sheets[i];
      build();
      selectCell(null);
      if (query) runSearch(query);
    }

    // The header row: among the first rows, the first one about as wide as the
    // data and made of words, not numbers. Titles above it (one or two cells) are
    // skipped. It stays pinned under the column letters while scrolling.
    const filled = (row) => (row ? row.reduce((n, v) => n + (v !== "" ? 1 : 0), 0) : 0);
    function findHeader(rows) {
      const widest = rows.slice(0, 60).reduce((m, r) => Math.max(m, filled(r)), 0);
      if (widest < 2 || rows.length < 3) return -1;
      for (let i = 0; i < Math.min(12, rows.length - 1); i++) {
        if (filled(rows[i]) < Math.max(2, Math.ceil(widest * 0.6))) continue;
        const words = rows[i].filter((v) => v !== "");
        return words.every((v) => !isNum(v)) && filled(rows[i + 1]) > 0 ? i : -1;
      }
      return -1;
    }

    function build() {
      const rows = sheet.rows;
      width = Math.max(1, rows.reduce((m, r) => Math.max(m, r.length), 0));
      headIdx = findHeader(rows);
      const thead = el("thead", null, [el("tr", { class: "letters" }, [el("th", { class: "rownum", "aria-label": "Row" })].concat(
        Array.from({ length: width }, (_, c) => el("th", { scope: "col", class: c === 0 ? "first-col" : null, text: colName(c) }))))]);
      tbody = el("tbody");
      table = el("table", { class: "grid" + (headIdx >= 0 ? " freeze" : "") }, [thead, tbody]);
      table.style.setProperty("--gz", String(gridZoom));
      view.replaceChildren(table, foot);
      view.scrollTo(0, 0);
      rendered = 0;
      renderMore(Math.min(rows.length, ROW_CHUNK));
    }

    function renderMore(upTo) {
      const rows = sheet.rows, frag = document.createDocumentFragment();
      while (rendered < upTo) {
        const r = rendered, row = rows[r];
        const tr = el("tr", { class: r === headIdx ? "frozen" : null }, [el("th", { class: "rownum", scope: "row", text: String(r + 1) })]);
        const title = r < headIdx; // rows above the header: titles spill into empty cells, as in a spreadsheet app
        for (let c = 0; c < width; c++) {
          const v = row[c] ?? "";
          const td = el("td", { class: [c === 0 ? "first-col" : "", isNum(v) ? "num" : ""].join(" ").trim() || null });
          if (title) {
            td.dataset.c = String(c);
            let span = 1;
            while (v !== "" && !isNum(v) && c + span < width && (row[c + span] ?? "") === "") span++;
            // Title text never widens a column: it spills over empty cells and is cut at the next filled one.
            if (v !== "") { td.colSpan = span; td.classList.add("spill"); td.append(el("span", { class: "spill-text", text: v })); tr.append(td); c += span - 1; continue; }
          }
          td.textContent = v;
          tr.append(td);
        }
        frag.append(tr); rendered++;
      }
      tbody.append(frag);
      remeasure();
      updateFoot();
    }
    remeasure = () => {
      if (!table) return;
      const rn = table.querySelector("thead .rownum");
      if (rn) {
        table.style.setProperty("--rownum-w", rn.getBoundingClientRect().width + "px");
        table.style.setProperty("--letters-h", rn.getBoundingClientRect().height + "px");
      }
      // Pin column A too, but only when the sheet is wider than the screen and A is narrow.
      const a = table.querySelector("thead .first-col");
      const wide = table.scrollWidth > view.clientWidth + 1;
      table.classList.toggle("freeze-col", !!(a && wide && a.getBoundingClientRect().width <= view.clientWidth * 0.34));
    };

    function updateFoot() {
      const total = sheet.rows.length;
      foot.replaceChildren(el("span", { class: "meta", text:
        `${rendered.toLocaleString()} of ${total.toLocaleString()} rows` + (sheet.truncated ? " loaded (file has more)" : "") }));
      if (rendered < total) foot.append(el("button", { class: "secondary-btn", text: `Show ${Math.min(ROW_CHUNK, total - rendered)} more rows`, onclick: () => renderMore(Math.min(total, rendered + ROW_CHUNK)) }));
    }

    view.onclick = (e) => { const td = e.target.closest("td"); if (td && table.contains(td)) selectCell(td); };

    const textHost = (td) => (td.classList.contains("spill") ? td.firstElementChild : td);
    function clearHits() { for (const td of view.querySelectorAll("td.has-hit")) { td.classList.remove("has-hit"); const h = textHost(td); h.textContent = h.textContent; } }
    function markCell(td, now) {
      const host = textHost(td), text = host.textContent, i = text.toLowerCase().indexOf(query.toLowerCase());
      if (i < 0) return;
      td.classList.add("has-hit");
      host.replaceChildren(text.slice(0, i), el("mark", { class: "hit" + (now ? " current" : ""), text: text.slice(i, i + query.length) }), text.slice(i + query.length));
    }
    // Title rows can hold merged cells, so their cells carry their column number.
    const cellAt = (r, c) => {
      const tr = tbody.rows[r];
      if (!tr) return null;
      return r >= headIdx ? tr.cells[c + 1] : [...tr.cells].find((td) => td.dataset.c === String(c)) || null;
    };
    function paint() { clearHits(); matches.forEach((m, i) => { if (m.r < rendered) { const td = cellAt(m.r, m.c); if (td) markCell(td, i === hitIdx); } }); }
    function runSearch(q) {
      query = q; matches = []; hitIdx = -1; clearHits();
      if (!q) return 0;
      const ql = q.toLowerCase();
      sheet.rows.forEach((row, r) => row.forEach((v, c) => { if (v.toLowerCase().includes(ql)) matches.push({ r, c }); }));
      paint();
      return matches.length;
    }

    select(0);
    return {
      search: runSearch,
      goto(i) {
        hitIdx = i; const m = matches[i];
        if (m.r >= rendered) renderMore(Math.min(sheet.rows.length, Math.ceil((m.r + 1) / ROW_CHUNK) * ROW_CHUNK));
        paint();
        const td = cellAt(m.r, m.c);
        if (td) { selectCell(td); td.scrollIntoView({ block: "center", inline: "center", behavior: "smooth" }); }
      },
      clear() { query = ""; matches = []; clearHits(); },
    };
  }

  function selectCell(td) {
    if (selectedCell) selectedCell.classList.remove("sel");
    for (const h of view.querySelectorAll(".grid th.hl")) h.classList.remove("hl");
    selectedCell = td;
    if (!td) { $("cell-ref").textContent = ""; $("cell-value").textContent = ""; return; }
    td.classList.add("sel");
    const col = td.dataset.c != null ? Number(td.dataset.c) : td.cellIndex - 1;
    td.parentElement.cells[0]?.classList.add("hl");
    td.closest("table")?.tHead?.rows[0]?.cells[col + 1]?.classList.add("hl");
    $("cell-ref").textContent = colName(col) + (td.parentElement.sectionRowIndex + 1);
    $("cell-value").textContent = td.textContent;
  }
  $("cell-copy").addEventListener("click", () => {
    if (!selectedCell) { toast("Tap a cell first, then copy it."); return; }
    copy(selectedCell.textContent);
  });

  async function copy(text) {
    try { await navigator.clipboard.writeText(text); toast("Copied “" + (text.length > 40 ? text.slice(0, 40) + "…" : text) + "”"); }
    catch { toast("Couldn't copy this cell"); }
  }

  // ---------- flow (docx, md) ----------
  function runs(parent, rs) {
    for (const r of rs) {
      let n = document.createTextNode(r.text);
      if (r.italic) n = el("em", null, [n]);
      if (r.bold) n = el("strong", null, [n]);
      parent.append(n);
    }
    return parent;
  }
  // Word tables as Word draws them: the file's column widths, merged cells,
  // alignment and shading, thin black lines, and words never split inside a
  // cell. A table that needs more room than the screen scrolls sideways in its
  // own box, like Word's mobile view.
  function wordTable(b) {
    const table = el("table", { class: "word-table" });
    if (b.widths && b.widths.length) {
      table.append(el("colgroup", null, b.widths.map((w) => {
        const col = el("col");
        col.style.width = (w * 100).toFixed(2) + "%";
        return col;
      })));
    }
    table.append(el("tbody", null, b.rows.map((row, r) => el("tr", null, row.map((cell, c) => {
      const td = runs(el("td"), cell);
      const k = b.cells && b.cells[r] && b.cells[r][c];
      if (k) {
        if (k.colspan > 1) td.colSpan = k.colspan;
        if (k.rowspan > 1) td.rowSpan = k.rowspan;
        if (k.align) td.classList.add("al-" + k.align);
        if (k.valign) td.classList.add("va-" + k.valign);
        if (k.fill && /^#[0-9a-f]{6}$/.test(k.fill)) {
          td.style.backgroundColor = k.fill;
          // Word's automatic text colour: white on dark shading.
          const v = parseInt(k.fill.slice(1), 16);
          if (0.299 * (v >> 16) + 0.587 * ((v >> 8) & 255) + 0.114 * (v & 255) < 110) td.classList.add("on-dark");
        }
      }
      return td;
    })))));
    return el("div", { class: "word-table-wrap" }, [table]);
  }
  // Like Word's page, every column of a Word table shows: its text gets smaller
  // (down to 60%) until the table fits the screen. Past that it scrolls
  // sideways. Pinch zoom still makes it bigger. Measured in batches, so a long
  // document with many tables lays out only a few times.
  const TABLE_MIN = 0.6;
  function fitWordTables(page) {
    const items = [...page.querySelectorAll(".word-table-wrap")].map((w) => ({ w, t: w.firstElementChild, f: 1 }));
    for (const it of items) it.t.style.setProperty("--tf", "1");
    for (let pass = 0; pass < 4; pass++) {
      const over = [];
      for (const it of items) {
        const room = it.w.clientWidth, need = it.t.offsetWidth;
        if (room > 0 && need > room + 1 && it.f > TABLE_MIN) over.push([it, room / need]);
      }
      if (!over.length) break;
      for (const [it, ratio] of over) {
        it.f = Math.max(TABLE_MIN, it.f * ratio * 0.99);
        it.t.style.setProperty("--tf", it.f.toFixed(3));
      }
    }
  }
  function renderFlow(doc) {
    view.onclick = null;
    const word = current && current.format === "docx";
    const page = el("article", { class: "page-doc" + (familyOf(current && current.format) === "book" ? " book" : "") });
    for (const b of doc.blocks) {
      if (b.type === "heading") page.append(runs(el("h" + Math.min(6, Math.max(1, b.level))), b.runs));
      else if (b.type === "paragraph") page.append(runs(el("p"), b.runs));
      else if (b.type === "list") page.append(el(b.ordered ? "ol" : "ul", null, b.items.map((it) => runs(el("li"), it))));
      else if (b.type === "table" && word) page.append(wordTable(b));
      else if (b.type === "table") page.append(el("table", null, [el("tbody", null, b.rows.map((row) => el("tr", null, row.map((cell) => runs(el("td"), cell)))))]));
      else if (b.type === "picture") {
        const img = partImage(b.media, b.alt, "doc-pic");
        // Its size in the file (points), scaled with the text; never wider than the page.
        if (b.width) img.style.width = `calc(${(b.width * 4 / 3).toFixed(1)}px * var(--dz))`;
        if (b.width && b.height) img.style.aspectRatio = `${b.width} / ${b.height}`;
        page.append(el("figure", { class: "doc-figure" }, [img]));
      }
    }
    view.replaceChildren(el("div", { class: "page-wrap" }, [page]));
    textZoom(page, 0.7, 2.5); // pinch makes the text bigger and re-wraps it to the screen
    if (word && page.querySelector(".word-table-wrap")) {
      fitWordTables(page);
      // Again when the phone turns or the text size setting changes.
      onViewResize = remeasure = () => fitWordTables(page);
    }
    return domSearch(page);
  }

  // ---------- pictures inside documents (slides, Word, e-books) ----------
  // Rust reads each one on request, checks that it is a real picture within
  // the limits, and sends its bytes. Pictures load as they come near the
  // screen, three at a time, and their object URLs are freed when the
  // document closes. One that can't be shown becomes a labelled box.
  const PART_MIME = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", jfif: "image/jpeg", gif: "image/gif", webp: "image/webp" };
  let partUrls = new Map(), partQueue = [], partBusy = 0, partGen = 0, partObserver = null;
  function dropParts() {
    partGen++;
    for (const p of partUrls.values()) p.then((u) => { if (u) URL.revokeObjectURL(u); });
    partUrls = new Map(); partQueue = [];
    if (partObserver) { partObserver.disconnect(); partObserver = null; }
  }
  function partUrl(name) {
    if (!partUrls.has(name)) {
      const gen = partGen;
      partUrls.set(name, new Promise((resolve) => { partQueue.push({ name, gen, resolve }); pumpParts(); }));
    }
    return partUrls.get(name);
  }
  function pumpParts() {
    while (partBusy < 3 && partQueue.length) {
      const job = partQueue.shift();
      if (job.gen !== partGen) { job.resolve(null); continue; }
      partBusy++;
      backend.partPicture(job.name).then((data) => {
        if (!data || job.gen !== partGen) return null;
        const ext = (job.name.split(".").pop() || "").toLowerCase();
        return URL.createObjectURL(new Blob([data], { type: PART_MIME[ext] || "image/png" }));
      }).catch(() => null).then((url) => {
        partBusy--;
        if (url && job.gen !== partGen) { URL.revokeObjectURL(url); url = null; }
        job.resolve(url);
        pumpParts();
      });
    }
  }
  function showPart(img) {
    partUrl(img.dataset.part).then((url) => {
      if (!img.isConnected) return;
      if (url) img.src = url; else missingPart(img);
    });
  }
  function missingPart(img) {
    if (!img.isConnected) return;
    const label = img.alt ? `Picture: ${img.alt}` : "Picture can't be shown";
    const cropped = img.classList.contains("cropped");
    const box = el("span", { class: "pic-missing " + img.className.replace("cropped", ""), role: "img", "aria-label": label }, [el("span", { text: img.alt || "Picture" })]);
    if (!cropped) box.style.cssText = img.style.cssText; // a cropped picture's size is the crop's, not the shape's
    img.replaceWith(box);
  }
  function partImage(name, alt, cls, eager) {
    const img = el("img", { class: cls, alt: alt || "", draggable: "false", decoding: "async" });
    img.dataset.part = name;
    img.addEventListener("error", () => missingPart(img));
    if (eager) { showPart(img); return img; }
    if (!partObserver) partObserver = new IntersectionObserver((es) => {
      for (const e of es) {
        if (!e.isIntersecting) continue;
        partObserver.unobserve(e.target);
        showPart(e.target);
      }
    }, { root: view, rootMargin: "900px 0px" });
    partObserver.observe(img);
    return img;
  }

  // ---------- slides (pptx) ----------
  // Each slide keeps its own proportions and fills the screen width (up to
  // 1100 px). Shapes are placed by fraction of the slide; text sizes are in
  // points, scaled by --k (screen pixels per point of slide width), so the
  // whole slide scales together. Speaker notes sit under their slide.
  const EMU_PER_PT = 12700;
  const ALIGN = { l: "left", ctr: "center", r: "right", just: "justify" };
  function drawShape(sh, eager) {
    const n = el("div", { class: "shape s-" + sh.type + (sh.geometry && sh.geometry !== "rect" ? " g-" + sh.geometry : "") });
    const st = n.style;
    st.left = sh.x * 100 + "%"; st.top = sh.y * 100 + "%"; st.width = sh.w * 100 + "%"; st.height = sh.h * 100 + "%";
    if (sh.rotation) st.transform = `rotate(${sh.rotation}deg)`;
    if (sh.fill) st.backgroundColor = sh.fill;
    if (sh.line) { n.classList.add("lined"); st.borderColor = sh.line; st.setProperty("--lw", String(sh.line_width || 0.75)); }
    if (sh.type === "text") {
      const box = el("div", { class: "shape-text a-" + (sh.anchor || "t") });
      const counts = []; // numbered bullets count per level; anything else at a level restarts it
      for (const p of sh.paragraphs) {
        let mark = p.level % 2 ? "–" : "•";
        if (p.bullet && p.numbered) { counts.length = p.level + 1; counts[p.level] = (counts[p.level] || 0) + 1; mark = counts[p.level] + "."; }
        else counts.length = Math.min(counts.length, p.level);
        const para = el("p", { class: p.bullet ? (p.numbered ? "bul num" : "bul") : null });
        para.style.textAlign = ALIGN[p.align] || "left";
        para.style.setProperty("--fs", String(p.runs.length ? p.runs[0].size : 18));
        if (p.level) para.style.setProperty("--lvl", String(p.level));
        if (p.bullet) para.append(el("span", { class: "bul-mark", "aria-hidden": p.numbered ? null : "true", text: mark }));
        if (!p.runs.length) para.append(String.fromCharCode(160));
        for (const r of p.runs) {
          const span = el("span", { class: [r.bold ? "b" : "", r.italic ? "i" : ""].join(" ").trim() || null, text: r.text });
          span.style.setProperty("--fs", String(r.size));
          if (r.color) span.style.color = r.color;
          para.append(span);
        }
        box.append(para);
      }
      n.append(box);
    } else if (sh.type === "picture") {
      const img = partImage(sh.media, sh.alt, "shape-pic", eager);
      if (sh.crop) {
        const [l, t, r, b] = sh.crop, w = 1 - l - r, h = 1 - t - b;
        img.classList.add("cropped");
        img.style.width = 100 / w + "%"; img.style.height = 100 / h + "%";
        img.style.left = -l / w * 100 + "%"; img.style.top = -t / h * 100 + "%";
      }
      n.append(img);
    } else if (sh.type === "table") {
      n.append(el("table", null, [el("tbody", null, sh.rows.map((row) => el("tr", null, row.map((c) => el("td", { text: c })))))]));
    } else if (sh.type === "placeholder") {
      n.append(el("span", { class: "ph-label", text: sh.label }));
    }
    return n;
  }
  // An empty slide of the right size and colour; fillSlide adds its shapes.
  function slideBox(doc, s) {
    const slide = el("div", { class: "slide" });
    slide.style.aspectRatio = `${doc.width} / ${doc.height}`;
    slide.style.backgroundColor = s.background;
    slide.style.color = s.text_color;
    return slide;
  }
  function fillSlide(slide, s, eager) {
    if (slide.dataset.filled) return;
    slide.dataset.filled = "1";
    if (s.background_media) slide.append(partImage(s.background_media, "", "slide-bg", eager));
    for (const sh of s.shapes) slide.append(drawShape(sh, eager));
  }
  function drawSlide(doc, s, eager) {
    const slide = slideBox(doc, s);
    fillSlide(slide, s, eager);
    return slide;
  }

  let presentFrom = null;
  function renderSlides(doc) {
    view.onclick = null;
    const count = doc.slides.length, ptWidth = doc.width / EMU_PER_PT;
    const notes = new Map(((current && current.info && current.info.speaker_notes) || []).map((n) => [n.slide, n.text]));
    const deck = el("div", { class: "deck" });
    const cards = doc.slides.map((s, i) => el("section", {
      class: "slide-card" + (s.hidden ? " is-hidden" : ""), "data-slide": String(i),
      "aria-label": `Slide ${s.number} of ${count}` + (s.hidden ? ", hidden in the slide show" : ""),
    }, [
      el("div", { class: "slide-label" }, [el("span", { text: `Slide ${s.number}` }), s.hidden ? el("span", { class: "tag", text: "hidden" }) : null]),
      slideBox(doc, s),
      notes.has(s.number) ? el("div", { class: "slide-notes" }, [el("b", { text: "Speaker notes" }), notes.get(s.number)]) : null,
    ]));
    deck.append(...cards, el("p", { class: "meta deck-end", text: `${plural(count, "slide")} · end of presentation` }));
    view.replaceChildren(deck);
    // Big decks: slides get their shapes as they come near the screen.
    const fill = (i) => fillSlide(cards[i].querySelector(".slide"), doc.slides[i], false);
    const near = new IntersectionObserver((es) => {
      for (const e of es) if (e.isIntersecting) { near.unobserve(e.target); fill(Number(e.target.dataset.slide)); }
    }, { root: view, rootMargin: "1500px 0px" });
    for (const c of cards) near.observe(c);

    // Fit the screen width (minus the notch when sideways); zoom makes slides wider.
    let zoom = 1;
    function layout() {
      const ins = safeInsets();
      const w = Math.max(160, Math.min(1100, view.clientWidth - 20 - ins.l - ins.r)) * zoom;
      deck.style.setProperty("--sw", w + "px");
      deck.style.setProperty("--k", String(w / ptWidth));
      showZoomLevel(zoom <= 1.001 ? "Fit" : Math.round(zoom * 100) + "%", zoom > 1.001, zoom < 2.999);
    }
    zoomCtl = { get: () => zoom, set: (z) => { zoom = z; layout(); }, min: 1, max: 3 };
    zoomButtons = { zoomBy: (f) => zoomAround(f) };
    onViewResize = layout;
    layout();
    showZoomLevel("Fit", false, true);
    $("zoom-bar").hidden = !count;

    // "Slide 3 of 12" for the slide near the top of the screen (a phone shows
    // two or three slides at once); Present starts there.
    let middle = 0;
    const pill = $("page-pill");
    const watch = new IntersectionObserver((es) => {
      for (const e of es) if (e.isIntersecting) { middle = Number(e.target.dataset.slide); pill.textContent = `Slide ${middle + 1} of ${count}`; }
    }, { root: view, rootMargin: "-22% 0px -76% 0px" });
    for (const c of cards) watch.observe(c);
    pill.textContent = `Slide 1 of ${count}`;
    pill.hidden = !count;
    $("btn-present").hidden = !doc.slides.some((s) => !s.hidden);
    presentFrom = () => present(doc, middle);
    const inner = domSearch(deck);
    return {
      search(q) { if (q) doc.slides.forEach((_, i) => fill(i)); return inner.search(q); },
      goto: inner.goto,
      clear: inner.clear,
    };
  }

  // ---------- slide show ----------
  // One slide at a time, as large as the screen allows, on black, with the
  // phone's bars hidden. Tap the right half or swipe left for the next slide;
  // the left half or swipe right goes back. Back, Escape or ✕ ends the show.
  // Hidden slides are skipped, as in a real slide show.
  function present(doc, start) {
    const order = doc.slides.map((_, i) => i).filter((i) => !doc.slides[i].hidden);
    if (!order.length) return;
    let pos = order.findIndex((i) => i >= start);
    if (pos < 0) pos = order.length - 1;
    const ratio = doc.width / doc.height, ptWidth = doc.width / EMU_PER_PT;
    const frame = el("div", { class: "show-frame" });
    const counter = el("p", { class: "show-count", "aria-live": "polite" });
    const prev = el("button", { class: "icon-btn", "aria-label": "Previous slide", onclick: () => go(-1) }, [icon(["M15 5l-7 7 7 7"])]);
    const next = el("button", { class: "icon-btn", "aria-label": "Next slide", onclick: () => go(1) }, [icon(["M9 5l7 7-7 7"])]);
    const close = el("button", { class: "icon-btn show-close", "aria-label": "End slide show", onclick: () => leaveLayer() }, [icon(["M6 6l12 12M18 6L6 18"])]);
    const stage = el("div", { class: "show", role: "dialog", "aria-modal": "true", "aria-label": "Slide show", tabindex: "-1" },
      [frame, el("div", { class: "show-bar" }, [prev, counter, next]), close]);
    function fit() {
      const W = stage.clientWidth || window.innerWidth, H = stage.clientHeight || window.innerHeight;
      const w = Math.min(W, H * ratio);
      frame.style.width = w + "px"; frame.style.height = w / ratio + "px";
      frame.style.setProperty("--k", String(w / ptWidth));
    }
    function draw() {
      frame.replaceChildren(drawSlide(doc, doc.slides[order[pos]], true));
      counter.textContent = `${pos + 1} / ${order.length}`;
      prev.disabled = pos === 0; next.disabled = pos === order.length - 1;
      for (const d of [1, -1]) { const n = doc.slides[order[pos + d]]; if (n) for (const sh of n.shapes) if (sh.media) partUrl(sh.media); }
    }
    function go(d) { const p = Math.min(order.length - 1, Math.max(0, pos + d)); if (p !== pos) { pos = p; draw(); } }
    let down = null;
    stage.addEventListener("pointerdown", (e) => { down = e.target.closest("button") ? null : { x: e.clientX, y: e.clientY }; });
    stage.addEventListener("pointerup", (e) => {
      if (!down) return;
      const dx = e.clientX - down.x, dy = e.clientY - down.y;
      down = null;
      if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy)) go(dx < 0 ? 1 : -1);
      else if (Math.hypot(dx, dy) < 12) go(e.clientX > window.innerWidth / 2 ? 1 : -1);
    });
    const onKey = (e) => {
      if ((e.key === "Enter" || e.key === " ") && e.target.closest("button")) return; // the focused button acts
      if (["ArrowRight", "ArrowDown", "PageDown", " ", "Enter"].includes(e.key)) { e.preventDefault(); go(1); }
      else if (["ArrowLeft", "ArrowUp", "PageUp", "Backspace"].includes(e.key)) { e.preventDefault(); go(-1); }
      else if (e.key === "Home") { pos = 0; draw(); } else if (e.key === "End") { pos = order.length - 1; draw(); }
      else if (e.key === "Escape") leaveLayer();
    };
    const ro = new ResizeObserver(fit);
    document.body.append(stage);
    document.addEventListener("keydown", onKey);
    ro.observe(stage);
    fit(); draw();
    stage.focus({ preventScroll: true });
    backend.setFullscreen(true).catch(() => {});
    enterLayer(() => {
      ro.disconnect();
      document.removeEventListener("keydown", onKey);
      stage.remove();
      backend.setFullscreen(false).catch(() => {});
      $("btn-present").focus({ preventScroll: true });
    });
  }
  $("btn-present").addEventListener("click", () => presentFrom && presentFrom());

  // ---------- full-screen layers (pictures, slide show) ----------
  // Each adds one step to the page history, so the phone's Back gesture
  // closes it instead of leaving the document.
  let layer = null, ignorePop = false;
  function enterLayer(close) {
    if (layer) leaveLayer();
    layer = close;
    history.pushState({ layer: true }, "");
  }
  function leaveLayer() {
    if (!layer) return;
    const close = layer;
    layer = null;
    close();
    ignorePop = true;
    history.back();
  }
  // Safe-area insets (the notch and rounded corners when the phone is sideways).
  const insetProbe = el("div", { class: "inset-probe", "aria-hidden": "true" });
  document.body.append(insetProbe);
  function safeInsets() {
    const cs = getComputedStyle(insetProbe);
    return { l: parseFloat(cs.paddingLeft) || 0, r: parseFloat(cs.paddingRight) || 0 };
  }

  // ---------- text ----------
  function renderText(doc) {
    view.onclick = null;
    const pre = el("pre", { class: "text-doc", text: doc.content });
    view.replaceChildren(pre);
    textZoom(pre, 0.7, 2.5);
    return domSearch(pre);
  }

  // ---------- pages (pdf) ----------
  // Real PDFs are drawn by pdf.js (bundled, offline). Its scripting, forms and
  // links are not used: pages are canvases plus an invisible text layer for search.
  let pdfjsLib = null;
  async function loadPdfJs() {
    if (!pdfjsLib) {
      pdfjsLib = await import("./pdfjs/pdf.min.js");
      pdfjsLib.GlobalWorkerOptions.workerSrc = "./pdfjs/pdf.worker.min.js";
    }
    return pdfjsLib;
  }

  function renderPages(doc) {
    view.onclick = null;
    const box = el("div", { class: "pdf-pages" }, [el("div", { class: "pdf-page loading" })]);
    view.replaceChildren(box);
    let ctl = { search: async () => 0, goto() {}, clear() {} };
    const ready = (async () => {
      const data = await backend.pdfData();
      if (data) ctl = await renderPdfJs(box, data);
      else ctl = renderMockPages(box, doc);
    })().catch((e) => { console.warn("pdf", e && e.name); showError({ message: "This PDF couldn't be displayed. It may be damaged or protected." }, current && current.name); });
    return {
      async search(q) { await ready; return ctl.search(q); },
      goto(i) { ctl.goto(i); },
      clear() { ctl.clear(); },
    };
  }

  async function renderPdfJs(box, data) {
    const lib = await loadPdfJs();
    const pdf = await lib.getDocument({
      data,
      enableXfa: false,
      disableAutoFetch: true,
      standardFontDataUrl: "./pdfjs/standard_fonts/",
    }).promise;
    const count = pdf.numPages;
    if (current) $("doc-meta").textContent = [current.format.toUpperCase(), fmtSize(current.size), plural(count, "page")].join(" · ");
    const first = await pdf.getPage(1);
    const base = first.getViewport({ scale: 1 });
    const ratio = base.height / base.width;

    const pages = [];
    box.replaceChildren();
    for (let i = 0; i < count; i++) {
      const p = el("div", { class: "pdf-page real loading", "data-page": String(i), role: "img", "aria-label": `Page ${i + 1} of ${count}` });
      p.style.aspectRatio = `1 / ${ratio}`;
      pages.push({ el: p, canvas: null, text: null, textReady: null, drawnGen: -1, drawing: null, soft: false });
      box.append(p);
    }
    box.append(el("p", { class: "meta", text: `${count} page${count === 1 ? "" : "s"} · end of document` }));

    // Pages fit the screen width at zoom 1 (wider on tablets, up to 900 px).
    // Zooming (up to 8x, to look closely at pictures) redraws pages sharp at
    // the new size; the old drawing stays, stretched, until the new one is
    // ready, so nothing flashes.
    const MAX_ZOOM = 8;
    let zoom = 1, gen = 0;
    const fitWidth = () => { const ins = safeInsets(); return Math.min(900, view.clientWidth - 20 - ins.l - ins.r); };
    const cssWidth = () => fitWidth() * zoom;
    const sizePages = () => { const w = cssWidth() + "px"; for (const pg of pages) pg.el.style.width = w; };
    sizePages();
    const isNear = (node) => { const r = view.getBoundingClientRect(), b = node.getBoundingClientRect(); return b.bottom > r.top - 800 && b.top < r.bottom + 800; };
    const redrawNear = () => pages.forEach((pg, i) => { if (isNear(pg.el)) draw(i).catch(() => {}); });
    function setZoom(z) {
      z = Math.min(MAX_ZOOM, Math.max(1, z));
      if (Math.abs(z - zoom) < 0.001) return;
      zoom = z; gen++;
      dropDetails();
      for (const pg of pages) { if (pg.text) { pg.text.remove(); pg.text = null; } pg.textReady = null; }
      sizePages();
      showZoomLevel(zoom <= 1.001 ? "Fit" : Math.round(zoom * 100) + "%", zoom > 1.001, zoom < MAX_ZOOM - 0.001);
      redrawNear();
      if (!$("searchbar").hidden) doSearch(); // highlights live in the text layers just rebuilt
    }
    if (box.isConnected) { // still the open document (the user may have gone back while it loaded)
      zoomCtl = { get: () => zoom, set: setZoom, min: 1, max: MAX_ZOOM };
      zoomButtons = { zoomBy: (f) => zoomAround(f) };
      showZoomLevel("Fit", false, true);
      $("zoom-bar").hidden = app.dataset.mode !== "doc";
      onViewResize = () => { sizePages(); gen++; dropDetails(); redrawNear(); };
    }

    async function textLayer(i) {
      const pg = pages[i];
      if (!pg.textReady) pg.textReady = (async () => {
        const page = await pdf.getPage(i + 1);
        const scale = cssWidth() / page.getViewport({ scale: 1 }).width;
        const viewport = page.getViewport({ scale });
        const layer = el("div", { class: "textLayer" });
        pg.el.style.setProperty("--total-scale-factor", String(scale));
        pg.el.append(layer);
        pg.text = layer;
        await new lib.TextLayer({ textContentSource: page.streamTextContent(), container: layer, viewport }).render();
      })();
      return pg.textReady;
    }

    // Sharpness: pages are drawn at the screen's real pixel density (most
    // phones are 3x). A whole page is held to MAX_CANVAS_PIXELS, so a deep zoom
    // can't run the phone out of memory; when that leaves it softer than the
    // screen, the part on screen is drawn again at full sharpness on top (a
    // "detail" drawing, as PDF apps do) once zooming or scrolling stops.
    const MAX_CANVAS_PIXELS = 16e6;
    const DETAIL_PIXELS = 8e6;
    const density = () => Math.min(window.devicePixelRatio || 1, 4);
    async function draw(i) {
      const pg = pages[i];
      if ((pg.canvas && pg.drawnGen === gen) || pg.drawing === gen) return;
      const mine = gen;
      pg.drawing = mine;
      try {
        const page = await pdf.getPage(i + 1);
        if (mine !== gen) return;
        const scale = cssWidth() / page.getViewport({ scale: 1 }).width;
        const want = scale * density();
        const full = page.getViewport({ scale: want });
        const cap = Math.min(1, Math.sqrt(MAX_CANVAS_PIXELS / (full.width * full.height)));
        pg.soft = cap < 0.999;
        const viewport = page.getViewport({ scale: want * cap });
        const canvas = el("canvas", { "aria-hidden": "true" });
        canvas.width = Math.floor(viewport.width);
        canvas.height = Math.floor(viewport.height);
        await page.render({ canvasContext: canvas.getContext("2d"), viewport }).promise;
        if (mine !== gen) { canvas.width = 0; return; }
        if (pg.canvas) { pg.canvas.width = 0; pg.canvas.replaceWith(canvas); } else pg.el.prepend(canvas);
        pg.canvas = canvas; pg.drawnGen = mine;
        pg.el.classList.remove("loading");
        if (pg.soft) scheduleDetails();
        await textLayer(i);
      } finally {
        if (pg.drawing === mine) pg.drawing = null;
        if (mine !== gen && isNear(pg.el)) draw(i).catch(() => {});
      }
    }

    // The detail drawings: at most one per page, for the pages on screen.
    const details = new Map(); // page index -> { canvas, task, gen, x0, y0, x1, y1 } (device pixels)
    let detailTimer = 0;
    function dropDetail(i) {
      const d = details.get(i);
      if (!d) return;
      if (d.task) d.task.cancel();
      if (d.canvas) { d.canvas.width = 0; d.canvas.remove(); }
      details.delete(i);
    }
    function dropDetails() { for (const i of [...details.keys()]) dropDetail(i); }
    function scheduleDetails() { clearTimeout(detailTimer); detailTimer = setTimeout(drawDetails, 150); }
    function drawDetails() {
      if (!box.isConnected) return;
      const dpr = density(), vr = view.getBoundingClientRect();
      pages.forEach((pg, i) => {
        if (!pg.soft || pg.drawnGen !== gen) { dropDetail(i); return; } // the page itself is sharp enough
        const pr = pg.el.getBoundingClientRect();
        const left = Math.max(0, vr.left - pr.left), top = Math.max(0, vr.top - pr.top);
        const right = Math.min(pr.width, vr.right - pr.left), bottom = Math.min(pr.height, vr.bottom - pr.top);
        if (right - left < 1 || bottom - top < 1) { dropDetail(i); return; } // not on screen
        // What's on screen plus a margin, so small moves stay sharp, within DETAIL_PIXELS.
        const w = right - left, h = bottom - top;
        const m = Math.max(0, Math.min(0.5, (Math.sqrt(DETAIL_PIXELS / (w * h * dpr * dpr)) - 1) / 2));
        const x0 = Math.floor(Math.max(0, left - w * m) * dpr), y0 = Math.floor(Math.max(0, top - h * m) * dpr);
        const x1 = Math.ceil(Math.min(pr.width, right + w * m) * dpr), y1 = Math.ceil(Math.min(pr.height, bottom + h * m) * dpr);
        const old = details.get(i);
        if (old && old.gen === gen && old.x0 <= left * dpr && old.y0 <= top * dpr && old.x1 >= right * dpr && old.y1 >= bottom * dpr) return;
        if (old && old.task) old.task.cancel();
        const job = { canvas: old && old.canvas, task: null, gen, x0, y0, x1, y1 };
        details.set(i, job);
        (async () => {
          const page = await pdf.getPage(i + 1);
          if (details.get(i) !== job || job.gen !== gen) return;
          const viewport = page.getViewport({ scale: cssWidth() / page.getViewport({ scale: 1 }).width * dpr });
          const canvas = el("canvas", { class: "pdf-detail", "aria-hidden": "true" });
          canvas.width = x1 - x0; canvas.height = y1 - y0;
          Object.assign(canvas.style, { left: x0 / dpr + "px", top: y0 / dpr + "px", width: (x1 - x0) / dpr + "px", height: (y1 - y0) / dpr + "px" });
          job.task = page.render({ canvasContext: canvas.getContext("2d"), viewport, transform: [1, 0, 0, 1, -x0, -y0] });
          try { await job.task.promise; } catch { canvas.width = 0; return; } // cancelled by a newer one
          if (details.get(i) !== job || job.gen !== gen || !box.isConnected) { canvas.width = 0; return; }
          job.task = null;
          if (job.canvas && job.canvas.isConnected) { job.canvas.width = 0; job.canvas.replaceWith(canvas); }
          else if (pg.canvas) pg.canvas.after(canvas);
          else { canvas.width = 0; return; }
          job.canvas = canvas;
        })().catch(() => {});
      });
    }
    const onScroll = () => {
      if (!box.isConnected) { view.removeEventListener("scroll", onScroll); clearTimeout(detailTimer); return; }
      if (pages.some((pg) => pg.soft)) scheduleDetails();
    };
    view.addEventListener("scroll", onScroll, { passive: true });

    // Draw pages near the screen; free canvases far away so big PDFs fit in memory.
    const near = new IntersectionObserver((es) => {
      for (const e of es) if (e.isIntersecting) draw(Number(e.target.dataset.page)).catch(() => {});
    }, { root: view, rootMargin: "800px 0px" });
    const far = new IntersectionObserver((es) => {
      for (const e of es) {
        if (e.isIntersecting) continue;
        const i = Number(e.target.dataset.page), pg = pages[i];
        dropDetail(i);
        if (pg.canvas) { pg.canvas.width = 0; pg.canvas.remove(); pg.canvas = null; pg.drawnGen = -1; pg.el.classList.add("loading"); }
      }
    }, { root: view, rootMargin: "4000px 0px" });
    for (const pg of pages) { near.observe(pg.el); far.observe(pg.el); }

    // "Page 3 of 6" for the page in the middle of the screen.
    const pill = $("page-pill");
    const middle = new IntersectionObserver((es) => {
      for (const e of es) if (e.isIntersecting) pill.textContent = `Page ${Number(e.target.dataset.page) + 1} of ${count}`;
    }, { root: view, rootMargin: "-45% 0px -45% 0px" });
    for (const pg of pages) middle.observe(pg.el);
    pill.textContent = `Page 1 of ${count}`;
    pill.hidden = app.dataset.mode !== "doc";
    draw(0).catch(() => {}); // first page right away

    const inner = domSearch(box);
    return {
      async search(q) {
        if (q) await Promise.all(pages.map((_, i) => textLayer(i)));
        return inner.search(q);
      },
      goto: inner.goto,
      clear: inner.clear,
    };
  }

  // Prototype-only stand-in pages for samples without a real PDF.
  function renderMockPages(box, doc) {
    const pages = [], loaded = new Map();
    box.replaceChildren();
    for (let i = 0; i < doc.page_count; i++) {
      const p = el("div", { class: "pdf-page loading", "data-page": String(i) });
      pages.push(p); box.append(p);
    }
    box.append(el("p", { class: "meta", text: `${doc.page_count} pages · end of document` }));
    function load(i) {
      if (!loaded.has(i)) loaded.set(i, (async () => {
        const data = await backend.pdfPage(i), p = pages[i];
        p.classList.remove("loading");
        if (!data) return;
        p.replaceChildren(el("h3", { text: data.heading }), ...data.paragraphs.map((t) => el("p", { text: t })), el("span", { class: "page-no", text: `${i + 1} / ${doc.page_count}` }));
      })());
      return loaded.get(i);
    }
    pages.forEach((_, i) => load(i));
    const inner = domSearch(box);
    return {
      async search(q) { await Promise.all(pages.map((_, i) => load(i))); return inner.search(q); },
      goto: inner.goto, clear: inner.clear,
    };
  }

  // ---------- zoom (documents) ----------
  // zoomCtl: the open document's zoom ({ get, set, min, max }), set by its renderer.
  // Two fingers scale a cheap preview (a CSS transform); when they lift, the
  // document is laid out at the new zoom with the point between the fingers
  // kept in place. One finger still scrolls natively.
  let zoomCtl = null, zoomButtons = null;
  function textZoom(node, min, max) {
    let z = 1;
    zoomCtl = { get: () => z, set: (v) => { z = v; node.style.setProperty("--dz", String(v)); }, min, max };
  }
  function zoomAround(factor, mx = view.clientWidth / 2, my = view.clientHeight / 2) {
    if (!zoomCtl) return;
    const z0 = zoomCtl.get(), z1 = Math.min(zoomCtl.max, Math.max(zoomCtl.min, z0 * factor)), ratio = z1 / z0;
    if (Math.abs(ratio - 1) < 0.001) return;
    const px = view.scrollLeft + mx, py = view.scrollTop + my;
    zoomCtl.set(z1);
    view.scrollLeft = px * ratio - mx;
    view.scrollTop = py * ratio - my;
  }
  function showZoomLevel(label, canOut, canIn) {
    $("zoom-level").textContent = label;
    $("zoom-out").disabled = !canOut;
    $("zoom-in").disabled = !canIn;
  }
  let pinch = null;
  const span = (t) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY) || 1;
  view.addEventListener("touchstart", (e) => {
    if (!zoomCtl || e.touches.length !== 2 || !view.firstElementChild) return;
    const r = view.getBoundingClientRect(), t = e.touches;
    const mx = (t[0].clientX + t[1].clientX) / 2 - r.left, my = (t[0].clientY + t[1].clientY) / 2 - r.top;
    const node = view.firstElementChild;
    node.style.transformOrigin = `${view.scrollLeft + mx - node.offsetLeft}px ${view.scrollTop + my - node.offsetTop}px`;
    pinch = { d: span(t), z: zoomCtl.get(), ratio: 1, mx, my, node };
  }, { passive: true });
  view.addEventListener("touchmove", (e) => {
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    const z = Math.min(zoomCtl.max, Math.max(zoomCtl.min, pinch.z * span(e.touches) / pinch.d));
    pinch.ratio = z / pinch.z;
    pinch.node.style.transform = `scale(${pinch.ratio})`;
  }, { passive: false });
  const endPinch = (e) => {
    if (!pinch || e.touches.length >= 2) return;
    const p = pinch;
    pinch = null;
    p.node.style.transform = ""; p.node.style.transformOrigin = "";
    if (zoomCtl && Math.abs(p.ratio - 1) > 0.01) {
      zoomCtl.set(p.z); // back to the start, then zoom around the fingers
      zoomAround(p.ratio, p.mx, p.my);
    }
  };
  view.addEventListener("touchend", endPinch);
  view.addEventListener("touchcancel", endPinch);

  // ---------- pictures ----------
  // Rust checks the file first (type, file size, picture size); the WebView
  // decodes it at full resolution. It opens whole ("Fit"). Pinch or the +/−
  // buttons zoom; one finger moves. A double tap fills the screen (no empty
  // bands, the edges are cut off; drag to see them) and another goes back to
  // the whole picture. A single tap shows the picture full screen on black,
  // with every bar hidden, as photo apps do; another tap or Back brings them back.
  const IMAGE_MIME = { jpg: "image/jpeg", png: "image/png", webp: "image/webp", gif: "image/gif" };
  let photoUrl = null, onViewResize = null;
  function dropPhoto() {
    if (photoUrl) { URL.revokeObjectURL(photoUrl); photoUrl = null; }
    zoomButtons = null; zoomCtl = null; onViewResize = null;
  }
  // The view changes size when the phone turns, in split screen, and when full screen hides the bars.
  // Watching the outer size, so scrollbars coming and going can't loop the layout.
  let viewSize = "";
  new ResizeObserver(() => {
    const size = view.offsetWidth + "x" + view.offsetHeight;
    if (size === viewSize) return;
    viewSize = size;
    if (onViewResize) onViewResize();
  }).observe(view, { box: "border-box" });

  // The phone's bar and notch sizes from Android, for WebViews that don't pass
  // them to the page (there env(safe-area-inset-*) stays 0, and the title
  // would sit under the clock). Asked again whenever the window changes.
  async function readInsets() {
    if (MOCK) return;
    try {
      const i = await TAURI.core.invoke("safe_insets");
      const root = document.documentElement.style;
      for (const side of ["top", "right", "bottom", "left"]) {
        const px = Number(i && i[side]);
        if (Number.isFinite(px) && px >= 0 && px < 400) root.setProperty("--sa-" + side, `max(env(safe-area-inset-${side}, 0px), ${px.toFixed(1)}px)`);
      }
    } catch { /* the WebView's own values stay */ }
  }
  let insetTimer = null;
  window.addEventListener("resize", () => { clearTimeout(insetTimer); insetTimer = setTimeout(readInsets, 120); });

  function renderImage(doc) {
    view.onclick = null;
    const img = el("img", { class: "photo loading", alt: current ? "Picture: " + current.name : "Picture", draggable: "false" });
    const stage = el("div", { class: "photo-stage" }, [img]);
    view.replaceChildren(stage);
    let w = doc.width, h = doc.height, fit = 1, zoom = 1;
    // Zoom (on top of fit) at which the picture covers the whole view.
    const fillZoom = () => Math.max(view.clientWidth / (w * fit), view.clientHeight / (h * fit));
    const maxZoom = () => Math.max(3, 2 / fit, fillZoom()); // about 2 screen pixels per picture pixel, or more to fill

    function layout() {
      const iw = w * fit * zoom, ih = h * fit * zoom;
      img.style.width = iw + "px"; img.style.height = ih + "px";
      stage.style.width = Math.max(iw, view.clientWidth) + "px";
      stage.style.height = Math.max(ih, view.clientHeight) + "px";
      showZoomLevel(zoom <= 1.001 ? "Fit" : Math.round(fit * zoom * 100) + "%", zoom > 1.001, zoom < maxZoom() - 0.001);
    }
    function refit() {
      const filled = zoom > 1.001 && Math.abs(zoom - fillZoom()) < 0.01;
      fit = Math.min(view.clientWidth / w, view.clientHeight / h, 2);
      if (filled) zoom = fillZoom(); // stay filled when the view changes size
      zoom = Math.min(zoom, maxZoom());
      layout();
    }
    // Zoom keeping the picture point under (cx, cy) in place (view coordinates).
    function zoomTo(z, cx = view.clientWidth / 2, cy = view.clientHeight / 2) {
      z = Math.min(maxZoom(), Math.max(1, z));
      const iw = w * fit * zoom, ih = h * fit * zoom;
      const ox = Math.max(0, (view.clientWidth - iw) / 2), oy = Math.max(0, (view.clientHeight - ih) / 2);
      const fx = (view.scrollLeft + cx - ox) / iw, fy = (view.scrollTop + cy - oy) / ih;
      zoom = z; layout();
      const nw = w * fit * zoom, nh = h * fit * zoom;
      view.scrollLeft = fx * nw + Math.max(0, (view.clientWidth - nw) / 2) - cx;
      view.scrollTop = fy * nh + Math.max(0, (view.clientHeight - nh) / 2) - cy;
    }

    // Touch: one finger moves, two fingers pinch, a double tap zooms in or back to fit.
    const pts = new Map();
    let pinch = null, drag = null, lastTap = { t: 0, x: 0, y: 0 }, tapTimer = null;
    const local = (p) => { const r = view.getBoundingClientRect(); return { x: p.x - r.left, y: p.y - r.top }; };
    stage.addEventListener("pointerdown", (e) => {
      stage.setPointerCapture(e.pointerId);
      pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (pts.size === 2) {
        const [a, b] = [...pts.values()];
        pinch = { d: Math.hypot(a.x - b.x, a.y - b.y) || 1, z: zoom }; drag = null;
      } else if (pts.size === 1) drag = { x: e.clientX, y: e.clientY, moved: false };
    });
    stage.addEventListener("pointermove", (e) => {
      const prev = pts.get(e.pointerId);
      if (!prev) return;
      pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (pinch && pts.size === 2) {
        const [a, b] = [...pts.values()], m = local({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
        zoomTo(pinch.z * Math.hypot(a.x - b.x, a.y - b.y) / pinch.d, m.x, m.y);
      } else if (drag) {
        view.scrollLeft -= e.clientX - prev.x; view.scrollTop -= e.clientY - prev.y;
        if (Math.abs(e.clientX - drag.x) + Math.abs(e.clientY - drag.y) > 10) drag.moved = true;
      }
    });
    const lift = (e) => {
      const wasTap = e.type === "pointerup" && drag && !drag.moved && pts.size === 1;
      pts.delete(e.pointerId);
      if (pts.size < 2) pinch = null;
      if (wasTap) {
        const now = performance.now();
        if (now - lastTap.t < 320 && Math.hypot(e.clientX - lastTap.x, e.clientY - lastTap.y) < 30) {
          clearTimeout(tapTimer);
          const m = local({ x: e.clientX, y: e.clientY });
          // Fill the screen; a picture already the screen's shape zooms in instead.
          const fz = fillZoom();
          zoomTo(zoom > 1.001 ? 1 : fz > 1.05 ? fz : 2.5, m.x, m.y); lastTap.t = 0;
        } else {
          lastTap = { t: now, x: e.clientX, y: e.clientY };
          clearTimeout(tapTimer);
          tapTimer = setTimeout(toggleImmersive, 330);
        }
      }
      if (pts.size === 1) { const [p] = pts.values(); drag = { x: p.x, y: p.y, moved: true }; }
      else if (pts.size === 0) drag = null;
    };
    stage.addEventListener("pointerup", lift);
    stage.addEventListener("pointercancel", lift);
    // Mouse and trackpad: Ctrl + wheel zooms.
    stage.addEventListener("wheel", (e) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      const m = local({ x: e.clientX, y: e.clientY });
      zoomTo(zoom * Math.exp(-e.deltaY / 300), m.x, m.y);
    }, { passive: false });

    img.addEventListener("load", () => {
      // The decoder's size already follows the photo's rotation.
      if (img.naturalWidth && img.naturalHeight) { w = img.naturalWidth; h = img.naturalHeight; }
      img.classList.remove("loading");
      refit();
      if (app.dataset.mode === "doc") $("zoom-bar").hidden = false;
    });
    function toggleImmersive() {
      if (!stage.isConnected) return;
      if (app.classList.contains("immersive")) { leaveLayer(); return; }
      app.classList.add("immersive");
      backend.setFullscreen(true).catch(() => {});
      enterLayer(() => {
        app.classList.remove("immersive");
        backend.setFullscreen(false).catch(() => {});
      });
      if (store.get("hint-immersive", "") !== "1") { store.set("hint-immersive", "1"); toast("Tap the picture again to show the controls"); }
    }
    img.addEventListener("error", () => showError({ message: "This picture couldn't be displayed. It may be damaged." }, current && current.name));
    refit();
    backend.imageData().then((data) => {
      if (!data || !img.isConnected) return;
      dropPhoto();
      photoUrl = URL.createObjectURL(new Blob([data], { type: IMAGE_MIME[current && current.format] || "image/jpeg" }));
      zoomButtons = { zoomBy: (f) => zoomTo(zoom * f), fit: () => zoomTo(1), fill: () => zoomTo(fillZoom()), immersive: toggleImmersive };
      onViewResize = refit;
      img.src = photoUrl;
    }).catch((e) => showError(e, current && current.name));
    return { search: async () => 0, goto() {}, clear() {} };
  }
  // Fit: back to the whole page / whole picture / normal size.
  $("btn-fit").addEventListener("click", () => {
    if (zoomButtons && zoomButtons.fit) zoomButtons.fit();
    else if (zoomCtl) zoomAround(1 / zoomCtl.get());
  });
  $("zoom-in").addEventListener("click", () => zoomButtons && zoomButtons.zoomBy(1.5));
  $("zoom-out").addEventListener("click", () => zoomButtons && zoomButtons.zoomBy(1 / 1.5));

  // ---------- text search: splits text nodes, never touches innerHTML ----------
  function domSearch(root) {
    let marks = [];
    function clear() {
      for (const m of marks) { const p = m.parentNode; if (p) { p.replaceChild(document.createTextNode(m.textContent), m); p.normalize(); } }
      marks = [];
    }
    function search(q) {
      clear();
      if (!q) return 0;
      const ql = q.toLowerCase(), w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT), nodes = [];
      while (w.nextNode()) nodes.push(w.currentNode);
      for (let node of nodes) {
        let idx;
        while (node && (idx = node.data.toLowerCase().indexOf(ql)) >= 0) {
          const hit = node.splitText(idx), rest = hit.splitText(q.length), m = el("mark", { class: "hit" });
          hit.parentNode.replaceChild(m, hit); m.append(hit); marks.push(m); node = rest;
        }
      }
      return marks.length;
    }
    function goto(i) {
      marks.forEach((m, j) => m.classList.toggle("current", j === i));
      marks[i]?.scrollIntoView({ block: "center", behavior: "smooth" });
    }
    return { search, goto, clear };
  }

  // ---------- search bar ----------
  let hits = 0, hitPos = -1, seq = 0, timer;
  function openSearch() { $("searchbar").hidden = false; $("btn-search").setAttribute("aria-expanded", "true"); $("search-input").focus(); }
  function closeSearch() {
    $("searchbar").hidden = true; $("btn-search").setAttribute("aria-expanded", "false");
    $("search-input").value = ""; $("search-count").textContent = "";
    viewCtl?.clear(); hits = 0; hitPos = -1;
  }
  async function doSearch() {
    if (!viewCtl) return;
    const my = ++seq, q = $("search-input").value.trim(), n = await viewCtl.search(q);
    if (my !== seq) return;
    hits = n; hitPos = n ? 0 : -1;
    if (n) viewCtl.goto(0);
    count(q);
  }
  function count(q) { $("search-count").textContent = !q ? "" : hits ? `${hitPos + 1} of ${hits}` : "No match"; }
  function step(d) { if (!hits) return; hitPos = (hitPos + d + hits) % hits; viewCtl.goto(hitPos); count($("search-input").value.trim()); }
  $("search-input").addEventListener("input", () => { clearTimeout(timer); timer = setTimeout(doSearch, 180); });
  $("search-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
    if (e.key === "Escape") closeSearch();
  });
  $("search-next").addEventListener("click", () => step(1));
  $("search-prev").addEventListener("click", () => step(-1));
  $("search-close").addEventListener("click", closeSearch);
  $("btn-search").addEventListener("click", () => ($("searchbar").hidden ? openSearch() : closeSearch()));

  // ---------- "About this file": properties + hidden content ----------
  function infoList(pairs) {
    const dl = el("dl", { class: "info-list" });
    for (const [k, v] of pairs) if (v) dl.append(el("dt", { text: k }), el("dd", { text: v }));
    return dl.children.length ? dl : null;
  }
  function showInfo() {
    if (!current) return;
    const r = current, i = r.info || {}, found = [];
    if (i.location) {
      const { latitude: la, longitude: lo } = i.location;
      const where = `${Math.abs(la).toFixed(5)}° ${la < 0 ? "S" : "N"}, ${Math.abs(lo).toFixed(5)}° ${lo < 0 ? "W" : "E"}`;
      found.push(el("div", { class: "found location" }, [
        el("p", { class: "meta", text: "Location where this photo was taken" }), el("strong", { text: where }),
        el("p", { class: "meta warn-note", text: "Anyone you send this photo to can see this location." }),
      ]));
    }
    for (const s of i.hidden_sheets || []) found.push(el("div", { class: "found" }, [el("p", { class: "meta", text: "Hidden sheet" }), s]));
    for (const n of i.hidden_slides || []) found.push(el("div", { class: "found" }, [el("p", { class: "meta", text: "Hidden slide" }), `Slide ${n} is skipped in a slide show`]));
    for (const n of i.speaker_notes || []) found.push(el("div", { class: "found" }, [el("p", { class: "meta", text: `Speaker notes · Slide ${n.slide}` }), n.text]));
    for (const c of i.comments || []) found.push(el("div", { class: "found" }, [el("p", { class: "meta", text: `Comment · ${c.author}${c.where ? " · " + c.where : ""}` }), c.text]));
    for (const t of i.tracked_changes?.items || []) found.push(el("div", { class: "found" }, [
      el("p", { class: "meta", text: `${t.kind === "ins" ? "Added" : "Removed"} by ${t.author} · not accepted yet` }), el("span", { class: t.kind, text: t.text })]));

    $("info-body").replaceChildren(
      el("section", { class: "info-group" }, [el("h3", { text: "File" }), infoList([
        ["Name", r.name],
        ["Type", r.format_label + (r.extension_mismatch ? ` (named .${r.extension_mismatch.claimed})` : "")],
        ["Size", fmtSize(r.size)],
        ["Picture size", r.document.kind === "image" ? `${r.document.width.toLocaleString()} × ${r.document.height.toLocaleString()} pixels (${(r.document.width * r.document.height / 1e6).toFixed(1)} MP)` : null],
      ])]),
      el("section", { class: "info-group" }, [el("h3", { text: "Properties" }), infoList([
        ["Camera", i.camera], ["Taken", fmtDate(i.taken)],
        ["Title", i.title], ["Author", i.author], ["Last edited by", i.last_modified_by],
        ["Created", fmtDate(i.created)], ["Modified", fmtDate(i.modified)], ["Made with", i.application],
      ]) || el("p", { class: "empty-note", text: "This kind of file doesn't store properties." })]),
      el("section", { class: "info-group" }, [
        el("h3", null, ["Hidden content", found.length ? el("span", { class: "count", text: String(found.length) }) : null]),
        ...(found.length ? found : [el("p", { class: "empty-note", text: {
          image: "Nothing hidden: this picture has no saved location.",
          slides: "Nothing hidden: no hidden slides or speaker notes.",
          sheet: "Nothing hidden: no hidden sheets or comments.",
          pages: "Nothing hidden that DocReader can find in this PDF.",
          text: "Plain text has no hidden parts.",
        }[r.document.kind] || "Nothing hidden: no comments or tracked changes." })]),
      ]),
    );
    openSheet($("info-dialog"));
  }
  $("btn-info").addEventListener("click", showInfo);
  $("btn-back").addEventListener("click", goHome);

  // ---------- files from other apps ("Open with", "Share") ----------
  // Rust keeps the file's address; the page only hears that one is waiting,
  // then opens it like a picked file.
  async function openFromOtherApp() {
    if (MOCK) return;
    let name;
    try {
      name = await TAURI.core.invoke("take_opened_file");
      if (!name) return;
      for (const d of document.querySelectorAll("dialog[open]")) d.close();
      showLoading(name);
      showResult(await backend.openPicked());
    } catch (e) { showError(e, name); }
  }

  // ---------- start ----------
  applyStyle(store.get("style", "steel"));
  applyTheme(store.get("theme", "system"));
  applyScale(Number(store.get("scale", "100")));
  readInsets();
  showHome();
  if (TAURI) {
    TAURI.event.listen("file-opened", openFromOtherApp).catch(() => {});
    openFromOtherApp(); // the app may have been started by another app
  }

  // Prototype only: #sample=<id>&q=<text>&info opens a sample directly.
  if (MOCK && location.hash.length > 1) {
    const h = new URLSearchParams(location.hash.slice(1));
    if (h.get("style")) applyStyle(h.get("style"));
    if (h.has("settings")) openSheet($("settings-dialog"));
    if (h.has("licenses")) $("open-licenses").click();
    if (h.get("zoom")) setTimeout(() => zoomButtons && zoomButtons.zoomBy(Number(h.get("zoom"))), 1500);
    if (h.has("fill")) setTimeout(() => zoomButtons && zoomButtons.fill && zoomButtons.fill(), 1200);
    if (h.has("immersive")) setTimeout(() => zoomButtons && zoomButtons.immersive && zoomButtons.immersive(), 1200);
    if (h.has("present")) setTimeout(() => presentFrom && presentFrom(), 1200);
    // #json=samples/real/<file>.json shows real doc-core output (for checking the UI against the engine).
    const json = h.get("json");
    if (json && /^samples\/real\/[\w.-]+\.json$/.test(json)) {
      fetch(json).then((r) => r.json()).then((d) => (d.error ? showError(d.error, json) : showResult(d)))
        .then(() => { if (h.has("info")) showInfo(); });
    }
    const s = MOCK.samples.find((x) => x.id === h.get("sample"));
    if (s) openSample(s).then(() => {
      if (h.get("q")) { openSearch(); $("search-input").value = h.get("q"); doSearch(); }
      if (h.has("info")) showInfo();
    });
  }
})();
