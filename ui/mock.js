// Prototype-only backend. When the app runs inside Tauri, app.js uses the real
// Rust commands instead and this file is not used. The data below follows the
// shape doc-core will return (see the plan): an OpenResult with a Document.
"use strict";

(function () {
  const delay = (ms) => new Promise((r) => setTimeout(r, ms));

  function salesRows() {
    const regions = ["North", "South", "East", "West", "Central"];
    const products = ["Notebook A5", "Gel pen (12)", "Desk lamp", "Stapler", "Paper ream", "Sticky notes", "Backpack", "Calculator"];
    const rows = [["Order", "Date", "Region", "Product", "Qty", "Unit price", "Total"]];
    let seed = 7;
    const rnd = (n) => { seed = (seed * 9301 + 49297) % 233280; return Math.floor((seed / 233280) * n); };
    for (let i = 1; i <= 120; i++) {
      const qty = 1 + rnd(40);
      const price = [4.5, 9.9, 24, 7.25, 5.6, 2.4, 39, 18.5][rnd(8)];
      const month = 1 + rnd(9), day = 1 + rnd(28);
      rows.push([
        "SO-" + String(10400 + i), `2026-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`,
        regions[rnd(5)], products[rnd(8)], String(qty), price.toFixed(2), (qty * price).toFixed(2),
      ]);
    }
    return rows;
  }

  function summaryRows() {
    return [
      ["Region", "Orders", "Revenue", "Avg order", "Target", "vs target"],
      ["North", "26", "8,412.30", "323.55", "8,000", "+5.2%"],
      ["South", "21", "6,905.10", "328.81", "7,500", "−7.9%"],
      ["East", "27", "9,118.75", "337.73", "8,500", "+7.3%"],
      ["West", "24", "7,640.00", "318.33", "7,500", "+1.9%"],
      ["Central", "22", "6,233.45", "283.34", "6,500", "−4.1%"],
      ["Total", "120", "38,309.60", "319.25", "38,000", "+0.8%"],
    ];
  }

  function bigCsv() {
    const rows = [["timestamp", "device", "temp_c", "humidity", "status"]];
    for (let i = 0; i < 400; i++) {
      const t = new Date(Date.UTC(2026, 10, 1, 0, i));
      rows.push([t.toISOString().replace(".000", ""), "sensor-" + (1 + (i % 6)), (18 + ((i * 37) % 90) / 10).toFixed(1), String(40 + ((i * 13) % 35)), i % 47 === 0 ? "warn" : "ok"]);
    }
    return rows;
  }

  const R = (text, o = {}) => ({ text, bold: !!o.b, italic: !!o.i });

  const reportBlocks = [
    { type: "heading", level: 1, runs: [R("Quarterly Operations Review")] },
    { type: "paragraph", runs: [R("Prepared for the operations team · "), R("Q3 2026", { i: true })] },
    { type: "heading", level: 2, runs: [R("Summary")] },
    { type: "paragraph", runs: [R("Revenue finished "), R("0.8% above target", { b: true }), R(", driven mostly by the East region. Delivery times improved for the second quarter in a row, while returns stayed flat.")] },
    { type: "list", ordered: false, items: [
      [R("Average delivery time fell from 3.4 to "), R("2.9 days", { b: true })],
      [R("Return rate held at 2.1%")],
      [R("Two warehouses moved to the new scanning workflow")],
    ] },
    { type: "heading", level: 2, runs: [R("Results by region")] },
    { type: "table", rows: [
      [[R("Region")], [R("Revenue")], [R("vs target")]],
      [[R("North")], [R("8,412")], [R("+5.2%")]],
      [[R("South")], [R("6,905")], [R("−7.9%")]],
      [[R("East")], [R("9,119")], [R("+7.3%")]],
      [[R("West")], [R("7,640")], [R("+1.9%")]],
    ] },
    { type: "heading", level: 2, runs: [R("Next steps")] },
    { type: "list", ordered: true, items: [
      [R("Review the South region pricing before November.")],
      [R("Roll the scanning workflow out to the remaining sites.")],
      [R("Report back in the "), R("Q4 review", { i: true }), R(".")],
    ] },
    { type: "paragraph", runs: [R("Questions about this report can go to the operations channel.", { i: true })] },
  ];

  const mdBlocks = [
    { type: "heading", level: 1, runs: [R("Trip packing list")] },
    { type: "paragraph", runs: [R("Short weekend away. Pack "), R("light", { b: true }), R(" — one bag only.")] },
    { type: "heading", level: 2, runs: [R("Clothes")] },
    { type: "list", ordered: false, items: [[R("2 shirts")], [R("1 jacket (it may rain)")], [R("Walking shoes")]] },
    { type: "heading", level: 2, runs: [R("Don't forget")] },
    { type: "list", ordered: true, items: [[R("Phone charger")], [R("Passport / ID")], [R("Water bottle")]] },
    { type: "paragraph", runs: [R("Leave by "), R("08:30", { b: true }), R(" on Saturday.", { i: true })] },
  ];

  const json = {
    app: "DocReader", version: "0.1.0", offline: true,
    limits: { streamed_file_mb: 1024, file_mb: 100, pdf_mb: 200, zip_uncompressed_mb: 300, cells_per_sheet: 200000, timeout_s: 20 },
    formats: ["xlsx", "xlsm", "xls", "xlsb", "ods", "csv", "tsv", "docx", "pdf", "txt", "md", "json", "xml"],
  };

  const pdfPages = [
    ["User guide", "Thank you for choosing this desk lamp. Please read this guide before first use and keep it for later.", "The lamp has three brightness levels and two colour temperatures. Touch the top of the base once to switch on, and touch and hold to change brightness."],
    ["Safety", "Use only the supplied adapter. Do not cover the lamp head while it is switched on.", "Keep the lamp away from water. Unplug it before cleaning, and clean it with a dry cloth only."],
    ["Care and warranty", "The LED module is not replaceable. If the lamp stops working, contact the place you bought it from.", "The warranty covers manufacturing faults for 24 months from the date of purchase."],
  ];

  const samples = [
    { id: "sales", name: "sales_2026.xlsx", type: "sheet", label: "XLSX", desc: "Workbook · 3 sheets, one hidden" },
    { id: "report", name: "ops_review_q3.docx", type: "word", label: "DOCX", desc: "Headings, lists, table, comments" },
    { id: "manual", name: "lamp_manual.pdf", type: "pdf", label: "PDF", desc: "3 pages, searchable" },
    { id: "budget", name: "budget.pdf", type: "pdf", label: "PDF", desc: "Named .pdf, but really a spreadsheet" },
    { id: "log", name: "sensor_log.csv", type: "sheet", label: "CSV", desc: "Large file, shown truncated" },
    { id: "packing", name: "packing.md", type: "text", label: "MD", desc: "Markdown, rendered" },
    { id: "config", name: "config.json", type: "text", label: "JSON", desc: "Pretty-printed" },
    { id: "photo", name: "holiday_photo.jpg", type: "image", label: "JPG", desc: "Photo with camera details and a saved location" },
    // These four show real doc-core output, made with: cargo run -p doc-core --example dump -- <file> > ui/samples/real/<file>.json
    { id: "deck", name: "deck.pptx", type: "slides", label: "PPTX", desc: "Slides with a theme, pictures, notes", real: "deck.pptx.json" },
    { id: "book", name: "book.epub", type: "book", label: "EPUB", desc: "E-book with a cover and chapters", real: "book.epub.json" },
    { id: "story", name: "story.odt", type: "word", label: "ODT", desc: "OpenDocument text", real: "story.odt.json" },
    { id: "letter", name: "letter.rtf", type: "word", label: "RTF", desc: "Rich Text letter", real: "letter.rtf.json" },
    { id: "broken", name: "damaged_file.docx", type: "bad", label: "?", desc: "Test: a broken file, shows the error screen" },
  ];

  const real = (file) => () => fetch("samples/real/" + file).then((r) => r.json()).then((d) => {
    if (d.error) { const e = new Error(d.error.message); e.code = d.error.code; throw e; }
    return d;
  });
  const results = {
    deck: real("deck.pptx.json"), book: real("book.epub.json"), story: real("story.odt.json"), letter: real("letter.rtf.json"),
    sales: () => ({
      name: "sales_2026.xlsx", size: 48213, format: "xlsx", format_label: "Excel workbook", extension_mismatch: null,
      document: { kind: "sheet", sheets: [
        { name: "Orders", rows: salesRows(), truncated: false, hidden: false },
        { name: "Summary", rows: summaryRows(), truncated: false, hidden: false },
        { name: "Old prices", rows: [["Product", "2025 price"], ["Notebook A5", "4.20"], ["Desk lamp", "21.00"]], truncated: false, hidden: true },
      ] },
      info: { title: "Sales 2026", author: "A. Rahman", last_modified_by: "Finance shared drive", created: "2026-01-04T09:12:00Z", modified: "2026-10-30T16:45:00Z", application: "Microsoft Excel", hidden_sheets: ["Old prices"], comments: [{ author: "J. Lim", where: "Summary!F3", text: "South is behind. Check the pricing change from July." }], tracked_changes: null },
    }),
    report: () => ({
      name: "ops_review_q3.docx", size: 23940, format: "docx", format_label: "Word document", extension_mismatch: null,
      document: { kind: "flow", blocks: reportBlocks },
      info: { title: "Quarterly Operations Review", author: "N. Aziz", last_modified_by: "S. Tan", created: "2026-09-28T08:00:00Z", modified: "2026-10-03T11:20:00Z", application: "Microsoft Word", hidden_sheets: [],
        comments: [
          { author: "S. Tan", where: "Summary", text: "Can we add last year's numbers for comparison?" },
          { author: "N. Aziz", where: "Next steps", text: "Pricing review date still to be confirmed." },
        ],
        tracked_changes: { insertions: 3, deletions: 1, items: [
          { kind: "ins", author: "S. Tan", text: "for the second quarter in a row" },
          { kind: "del", author: "S. Tan", text: "slightly" },
          { kind: "ins", author: "N. Aziz", text: "Report back in the Q4 review." },
        ] } },
    }),
    manual: () => ({
      name: "lamp_manual.pdf", size: 812004, format: "pdf", format_label: "PDF document", extension_mismatch: null,
      document: { kind: "pages", page_count: pdfPages.length },
      info: { title: "Desk lamp user guide", author: null, created: "2025-12-01T00:00:00Z", modified: "2025-12-01T00:00:00Z", application: "PDF producer", hidden_sheets: [], comments: [], tracked_changes: null },
    }),
    budget: () => ({
      name: "budget.pdf", size: 15520, format: "xlsx", format_label: "Excel workbook", extension_mismatch: { claimed: "pdf", actual: "xlsx", actual_label: "Excel workbook" },
      document: { kind: "sheet", sheets: [{ name: "Budget", hidden: false, truncated: false, rows: [
        ["Category", "Planned", "Spent", "Left"], ["Rent", "1,200", "1,200", "0"], ["Groceries", "450", "388", "62"], ["Transport", "160", "142", "18"], ["Utilities", "180", "201", "−21"], ["Savings", "400", "400", "0"], ["Total", "2,390", "2,331", "59"],
      ] }] },
      info: { title: null, author: null, created: "2026-11-01T10:00:00Z", modified: "2026-11-20T21:05:00Z", application: "LibreOffice", hidden_sheets: [], comments: [], tracked_changes: null },
    }),
    log: () => ({
      name: "sensor_log.csv", size: 912_400_000, format: "csv", format_label: "CSV table", extension_mismatch: null,
      document: { kind: "sheet", sheets: [{ name: "sensor_log", rows: bigCsv(), truncated: true, hidden: false, total_rows_hint: "about 18 million" }] },
      info: null,
    }),
    photo: () => ({
      name: "holiday_photo.jpg", size: 57559, format: "jpg", format_label: "JPEG picture", extension_mismatch: null,
      document: { kind: "image", width: 1200, height: 800 },
      info: { title: null, author: null, last_modified_by: null, created: null, modified: "2026-11-13T15:02:11", application: "Pixelcam Camera 4.2",
        hidden_sheets: [], comments: [], tracked_changes: null, camera: "Pixelcam P7", taken: "2026-11-13T15:02:11", location: { latitude: 3.2379, longitude: 101.684 } },
    }),
    packing: () => ({ name: "packing.md", size: 312, format: "md", format_label: "Markdown", extension_mismatch: null, document: { kind: "flow", blocks: mdBlocks }, info: null }),
    config: () => ({ name: "config.json", size: 402, format: "json", format_label: "JSON", extension_mismatch: null, document: { kind: "text", kind_of_text: "json", content: JSON.stringify(json, null, 2), truncated: false }, info: null }),
  };

  // The samples, as if opened over the last days (the preview's Recent list).
  const RECENT = [
    ["sales", "xlsx", "WhatsApp", 0.3], ["deck", "pptx", "Gmail", 1], ["photo", "jpg", "Camera", 2], ["report", "docx", "Downloads", 5],
    ["book", "epub", "Downloads", 9], ["story", "odt", "Google Drive", 20], ["letter", "rtf", "Gmail", 22],
    ["manual", "pdf", "WhatsApp", 27], ["budget", "xlsx", "Gmail", 30], ["big", "pdf", "WhatsApp", 52],
    ["log", "csv", "Phone storage", 76], ["packing", "md", "Google Drive", 120], ["config", "json", "Downloads", 200],
    ["broken", "docx", "WhatsApp", 400],
  ];
  const removed = new Set();
  let lastId = null;
  window.DocReaderMock = {
    samples,
    recent() {
      if (location.hash.startsWith("#apphome")) return [];
      const now = Date.now() / 1000;
      return RECENT.filter(([id]) => !removed.has(id)).map(([id, format, source, hours]) => {
        const s = samples.find((x) => x.id === id);
        return { id, name: s ? s.name : "lecture_recording_notes.pdf", format, source, opened_at: now - hours * 3600,
          size: id === "big" ? 61_200_000 : 48_000 + hours * 1000, can_open: id !== "big" };
      });
    },
    removeRecent(id) { removed.add(id); },
    clearRecent() { for (const [id] of RECENT) removed.add(id); },
    // The lamp manual sample is a real PDF, so pdf.js can be tried in the browser.
    async pdfData() {
      if (lastId !== "manual") return null;
      // #sample=manual&pdf=samples/real/<file>.pdf tries another local PDF in its place.
      const alt = new URLSearchParams(location.hash.slice(1)).get("pdf");
      const r = await fetch(alt && /^samples\/real\/[\w.-]+\.pdf$/.test(alt) ? alt : "samples/lamp_manual.pdf");
      return new Uint8Array(await r.arrayBuffer());
    },
    // Pictures inside the real samples, saved as samples/real/media/<name with / as __>.
    async partPicture(name) {
      const r = await fetch("samples/real/media/" + encodeURIComponent(String(name).split("/").join("__")));
      return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
    },
    // Sample pictures live in samples/; only plain names are accepted.
    async imageData(name) {
      if (!/^[\w-]+\.(jpg|png|webp|gif)$/.test(name || "")) return null;
      const r = await fetch("samples/" + name);
      return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
    },
    async open(id) {
      lastId = id;
      await delay(id === "log" ? 650 : 280);
      if (!results[id]) {
        const err = new Error("It may be damaged, or it isn't a format DocReader can read. Nothing in it was run.");
        err.code = "unsupported_or_corrupt";
        throw err;
      }
      return results[id]();
    },
    async pdfPage(index) {
      await delay(120);
      const p = pdfPages[index];
      return { heading: p[0], paragraphs: p.slice(1) };
    },
  };
})();
