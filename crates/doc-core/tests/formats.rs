//! One fixture per format, checked for real content.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::fs::File;
use std::path::PathBuf;

use doc_core::{Block, Document, OpenResult, Run, ShapeContent, Slide, open_path, read_part_picture, read_pdf};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn open(name: &str) -> OpenResult {
    open_path(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn sheets(r: &OpenResult) -> &Vec<doc_core::Sheet> {
    match &r.document {
        Document::Sheet { sheets } => sheets,
        other => panic!("expected sheets, got {other:?}"),
    }
}

fn blocks(r: &OpenResult) -> &Vec<Block> {
    match &r.document {
        Document::Flow { blocks, .. } => blocks,
        other => panic!("expected flow, got {other:?}"),
    }
}

fn text_of(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn xlsx_sheets_values_dates_hidden_and_properties() {
    let r = open("sales.xlsx");
    assert_eq!(r.format, "xlsx");
    let s = sheets(&r);
    assert_eq!(s.len(), 3);
    assert_eq!(s[0].name, "Orders");
    assert_eq!(s[0].rows[0], row(&["Order", "Date", "Region", "Total"]));
    assert_eq!(s[0].rows[1], row(&["SO-10401", "2026-01-08", "East", "112.5"]));
    assert_eq!(s[0].rows[2], row(&["SO-10402", "2026-06-12", "South & <Co>", "0.3"]));
    assert!(s[2].hidden && !s[0].hidden);
    let info = r.info.as_ref().unwrap();
    assert_eq!(info.hidden_sheets, vec!["Old prices".to_owned()]);
    assert_eq!(info.title.as_deref(), Some("Sales 2026"));
    assert_eq!(info.author.as_deref(), Some("A. Rahman"));
    assert_eq!(info.application.as_deref(), Some("Microsoft Excel"));
    assert!(r.extension_mismatch.is_none());
}

#[test]
fn xlsm_opens_and_macros_are_ignored() {
    let r = open("macro.xlsm");
    assert_eq!(r.format, "xlsm");
    assert_eq!(sheets(&r)[0].rows[0][0], "Order");
}

#[test]
fn xlsb_streams_cells() {
    let r = open("binary.xlsb");
    assert_eq!(r.format, "xlsb");
    assert_eq!(sheets(&r)[0].rows, vec![row(&["Item", "Price"]), row(&["Stapler", "7.25"])]);
}

#[test]
fn xls_legacy_workbook() {
    let r = open("legacy.xls");
    assert_eq!(r.format, "xls");
    let s = sheets(&r);
    assert_eq!(s[0].rows, vec![row(&["Item", "Qty", "Price"]), row(&["Stapler", "12", "7.25"])]);
    assert_eq!(s[1].name, "Hidden notes");
}

#[test]
fn ods_ignores_trailing_repeated_empty_cells() {
    let r = open("budget.ods");
    assert_eq!(r.format, "ods");
    assert_eq!(sheets(&r)[0].rows, vec![row(&["Category", "Planned"]), row(&["Rent", "1200"])]);
}

#[test]
fn csv_quotes_bom_and_tsv() {
    let r = open("data.csv");
    let s = &sheets(&r)[0];
    assert_eq!(s.rows[0], row(&["Name", "City", "Note"]));
    assert_eq!(s.rows[1], row(&["Ana", "Kuala Lumpur", "says \"hi\", twice"]));
    assert!(!s.truncated);
    let t = open("data.tsv");
    assert_eq!(sheets(&t)[0].rows[1], row(&["Ana", "91"]));
}

#[test]
fn docx_headings_runs_lists_tables_and_hidden_content() {
    let r = open("report.docx");
    assert_eq!(r.format, "docx");
    let b = blocks(&r);
    assert!(matches!(&b[0], Block::Heading { level: 1, runs } if text_of(runs) == "Quarterly Operations Review"));
    let Block::Paragraph { runs } = &b[1] else { panic!("{:?}", b[1]) };
    assert!(runs.iter().any(|r| r.bold && r.text == "0.8% above target"));
    assert!(runs.iter().any(|r| r.italic && r.text == "East"));
    assert!(matches!(&b[2], Block::Heading { level: 1, .. }));
    assert!(matches!(&b[3], Block::List { ordered: false, items } if items.len() == 2));
    assert!(matches!(&b[4], Block::List { ordered: true, items } if items.len() == 2));
    let Block::Table { rows, .. } = &b[5] else { panic!("{:?}", b[5]) };
    assert_eq!(text_of(&rows[1][0]), "North");
    let Block::Paragraph { runs } = &b[6] else { panic!() };
    assert_eq!(text_of(runs), "Delivery improved for the second quarter.", "deleted text must not show");
    let Block::Paragraph { runs } = &b[7] else { panic!() };
    assert_eq!(text_of(runs), "Tom & Jerry <script>alert(1)</script> ©", "markup stays plain text");

    let info = r.info.as_ref().unwrap();
    assert_eq!(info.comments.len(), 1);
    assert_eq!(info.comments[0].author, "S. Tan");
    let tc = info.tracked_changes.as_ref().unwrap();
    assert_eq!((tc.insertions, tc.deletions), (1, 1));
    assert!(tc.items.iter().any(|c| c.kind == "del" && c.text == "slightly"));
    assert!(tc.items.iter().any(|c| c.kind == "ins" && c.text == "for the second quarter"));
}

#[test]
fn docx_tables_keep_words_layout() {
    let r = open("table.docx");
    let b = blocks(&r);
    assert!(matches!(&b[0], Block::List { ordered: true, items } if items.len() == 1), "the paragraph before stays a list");
    let Block::Table { rows, widths, cells } = &b[1] else { panic!("{:?}", b[1]) };
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    assert!(widths.len() == 3 && near(widths[0], 0.1) && near(widths[1], 0.3) && near(widths[2], 0.6), "{widths:?}");
    let texts: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|c| text_of(c)).collect()).collect();
    assert_eq!(texts[0], ["WEEK", "NOTES"]);
    // The cell merged into WEEK is gone; the list number is written out.
    assert_eq!(texts[1], ["i.\u{a0}Holidays", "Other"]);
    // Week numbers follow on from the numbered paragraph before the table; a restarted list starts at 7.
    assert_eq!(texts[2], ["2.", "Topic 1", ""]);
    assert_eq!(texts[3], ["3.", "Topic 2", "Test (20%)"]);
    assert_eq!(texts[4], ["7.", "Revision", ""]);
    let head = &cells[0][0];
    assert_eq!((head.rowspan, head.colspan, head.align, head.valign), (2, 1, "center", "center"));
    assert_eq!(head.fill.as_deref(), Some("#1f3864"));
    assert_eq!((cells[0][1].colspan, cells[0][1].rowspan), (2, 1));
    assert_eq!(cells[2][0].align, "center");
    assert_eq!(cells.iter().map(Vec::len).collect::<Vec<_>>(), rows.iter().map(Vec::len).collect::<Vec<_>>());
}

#[test]
fn pdf_is_detected_and_served() {
    let r = open("manual.pdf");
    assert_eq!(r.format, "pdf");
    assert!(matches!(r.document, Document::Pages { .. }));
    let bytes = read_pdf(File::open(fixture("manual.pdf")).unwrap()).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(read_pdf(File::open(fixture("sales.xlsx")).unwrap()).is_err());
}

#[test]
fn markdown_renders_without_raw_html() {
    let r = open("notes.md");
    let b = blocks(&r);
    assert!(matches!(&b[0], Block::Heading { level: 1, .. }));
    assert!(!format!("{b:?}").contains("script"));
}

#[test]
fn json_xml_and_text() {
    let j = open("config.json");
    let Document::Text { content, kind_of_text, .. } = &j.document else { panic!() };
    assert_eq!(*kind_of_text, "json");
    assert!(content.contains("\n  \"app\": \"DocReader\""), "pretty-printed");
    let x = open("feed.xml");
    assert!(matches!(x.document, Document::Text { kind_of_text: "xml", .. }));
    let t = open("readme.txt");
    let Document::Text { content, .. } = &t.document else { panic!() };
    assert!(content.contains("café"));
}

#[test]
fn json_is_valid_output() {
    let r = open("report.docx");
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains("\"kind\":\"flow\""));
    assert!(json.contains("\"type\":\"heading\""));
}

fn text_blocks(b: &[Block]) -> Vec<String> {
    b.iter()
        .map(|b| match b {
            Block::Heading { level, runs } => format!("H{level} {}", text_of(runs)),
            Block::Paragraph { runs } => format!("P {}", text_of(runs)),
            Block::List { ordered, items } => {
                format!("{} {}", if *ordered { "OL" } else { "UL" }, items.iter().map(|i| text_of(i)).collect::<Vec<_>>().join(" | "))
            }
            Block::Table { rows, .. } => format!(
                "T {}",
                rows.iter().map(|r| r.iter().map(|c| text_of(c)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")
            ),
            Block::Picture { media, .. } => format!("IMG {media}"),
        })
        .collect()
}

fn picture(file: &str, name: &str) -> Result<Vec<u8>, doc_core::DocError> {
    read_part_picture(File::open(fixture(file)).unwrap(), name)
}

#[test]
fn docx_pictures_inside_the_document_only() {
    let r = open("pictures.docx");
    let b = blocks(&r);
    assert_eq!(text_blocks(b), vec!["P Before the picture.", "IMG word/media/image1.png", "T Cell", "P After."]);
    assert!(matches!(&b[1], Block::Picture { alt: Some(a), width: Some(w), height: Some(h), .. }
        if a == "Sales by region" && (*w - 200.0).abs() < 0.01 && (*h - 150.0).abs() < 0.01));
    assert!(picture("pictures.docx", "word/media/image1.png").unwrap().starts_with(b"\x89PNG"));
    assert_eq!(picture("pictures.docx", "word/media/notes.txt").unwrap_err().code(), "unsupported", "only pictures come out");
    assert_eq!(picture("pictures.docx", "word/document.xml").unwrap_err().code(), "unsupported");
    assert_eq!(picture("pictures.docx", "word/../../etc/passwd").unwrap_err().code(), "unsupported");
    assert_eq!(picture("pictures.docx", "word/media/missing.png").unwrap_err().code(), "corrupt");
    assert_eq!(picture("report.docx", "word/document.xml").unwrap_err().code(), "unsupported");
    assert_eq!(picture("sales.xlsx", "xl/workbook.xml").unwrap_err().code(), "unsupported", "spreadsheets have no pictures to show");
    assert_eq!(picture("manual.pdf", "x.png").unwrap_err().code(), "unsupported");
}

fn slides(r: &OpenResult) -> (&Vec<Slide>, u32, u32) {
    match &r.document {
        Document::Slides { slides, width, height, .. } => (slides, *width, *height),
        other => panic!("expected slides, got {other:?}"),
    }
}

fn slide_texts(s: &Slide) -> Vec<String> {
    s.shapes
        .iter()
        .filter_map(|sh| match &sh.content {
            ShapeContent::Text { paragraphs, .. } => {
                Some(paragraphs.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("/"))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn pptx_layout_theme_pictures_tables_notes_and_hidden_slides() {
    let r = open("deck.pptx");
    assert_eq!((r.format, r.format_label), ("pptx", "PowerPoint presentation"));
    let (s, w, h) = slides(&r);
    assert_eq!((w, h), (12_192_000, 6_858_000));
    assert_eq!(s.len(), 4);

    // Slide 1: title and subtitle take their place, size and alignment from the layout.
    assert_eq!(slide_texts(&s[0]), vec!["Quarterly Review", "Operations & logistics · Q3 2026"]);
    let ShapeContent::Text { paragraphs, title, anchor } = &s[0].shapes[1].content else { panic!() };
    assert!(*title && *anchor == "b");
    assert_eq!((paragraphs[0].align, paragraphs[0].runs[0].size), ("ctr", 60.0));
    assert!((s[0].shapes[1].x - 0.125).abs() < 0.01, "x from the layout");
    let ShapeContent::Text { paragraphs, .. } = &s[0].shapes[2].content else { panic!() };
    assert!(!paragraphs[0].bullet, "the layout turns bullets off for the subtitle");
    // The master's logo sits behind every slide that shows master shapes.
    assert!(matches!(&s[0].shapes[0].content, ShapeContent::Picture { media, .. } if media == "ppt/media/logo.png"));

    // Slide 2: body text from the master's text styles; pictures, crop, table, chart.
    let body = s[1].shapes.iter().find_map(|sh| match &sh.content {
        ShapeContent::Text { paragraphs, title: false, .. } => Some(paragraphs),
        _ => None,
    });
    let body = body.unwrap();
    assert!(body[0].bullet && body[0].runs[0].bold && body[0].runs[0].size == 28.0);
    assert_eq!((body[1].level, body[1].runs[0].size), (1, 24.0));
    assert_eq!(body[2].runs[0].color.as_deref(), Some("#c00000"));
    assert!(!body[2].bullet);
    assert!(body[3].bullet && body[3].numbered, "buAutoNum is a numbered bullet");
    assert!(!body[0].numbered);
    let pictures: Vec<_> = s[1].shapes.iter().filter_map(|sh| match &sh.content {
        ShapeContent::Picture { media, crop, .. } => Some((media.as_str(), *crop)),
        _ => None,
    }).collect();
    assert_eq!(pictures, vec![("ppt/media/logo.png", None), ("ppt/media/chart.png", Some([0.1, 0.0, 0.1, 0.0]))]);
    let placeholders = s[1].shapes.iter().filter(|sh| matches!(sh.content, ShapeContent::Placeholder { label: "Picture" })).count();
    assert_eq!(placeholders, 2, "external and escaping picture links are never followed");
    assert!(s[1].shapes.iter().any(|sh| matches!(&sh.content, ShapeContent::Table { rows } if rows[1] == vec!["East", "9,119"])));
    assert!(s[1].shapes.iter().any(|sh| matches!(sh.content, ShapeContent::Placeholder { label: "Chart" })));

    // Slide 3: hidden, dark background through the colour mapping, a filled ellipse, a group.
    assert!(s[2].hidden);
    assert_eq!((s[2].background.as_str(), s[2].text_color.as_str()), ("#1f2a44", "#ffffff"));
    let badge = s[2].shapes.iter().find(|sh| sh.geometry == "ellipse").unwrap();
    assert_eq!(badge.fill.as_deref(), Some("#c0504d"));
    let ShapeContent::Text { paragraphs, .. } = &badge.content else { panic!() };
    assert_eq!(paragraphs[0].runs[0].color.as_deref(), Some("#ffffff"));
    let grouped = s[2].shapes.iter().find(|sh| slide_texts_one(sh) == "In a group").unwrap();
    assert!((grouped.x - 0.5).abs() < 0.001 && (grouped.w - 0.5).abs() < 0.001);

    // Slide 4: no master shapes, auto-fit halves the text, markup stays text, the fallback is read.
    assert!(!s[3].shapes.iter().any(|sh| matches!(sh.content, ShapeContent::Picture { .. })));
    assert_eq!(slide_texts(&s[3]), vec!["Tom & Jerry <script>alert(1)</script>", "Fallback text"]);
    let ShapeContent::Text { paragraphs, .. } = &s[3].shapes[0].content else { panic!() };
    assert_eq!(paragraphs[0].runs[0].size, 20.0);

    let info = r.info.as_ref().unwrap();
    assert_eq!(info.hidden_slides, vec![3]);
    assert_eq!(info.speaker_notes.len(), 1);
    assert_eq!(info.speaker_notes[0].slide, 1);
    assert_eq!(info.speaker_notes[0].text, "Welcome everyone, thank the team.");
    assert_eq!(info.title.as_deref(), Some("Quarterly Review"));

    assert!(picture("deck.pptx", "ppt/media/chart.png").unwrap().starts_with(b"\x89PNG"));
    assert_eq!(picture("deck.pptx", "ppt/media/huge.png").unwrap_err().code(), "too_large", "picture size is checked");
    assert_eq!(picture("deck.pptx", "ppt/slides/slide1.xml").unwrap_err().code(), "unsupported");
}

fn slide_texts_one(sh: &doc_core::Shape) -> String {
    match &sh.content {
        ShapeContent::Text { paragraphs, .. } => paragraphs.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect(),
        _ => String::new(),
    }
}

#[test]
fn odt_styles_lists_tables_pictures_comments_and_changes() {
    let r = open("story.odt");
    assert_eq!((r.format, r.format_label), ("odt", "OpenDocument text"));
    let b = blocks(&r);
    assert_eq!(
        text_blocks(b),
        vec![
            "H1 Trip report",
            "H2 Where we went",
            "P We visited Penang and Ipoh.  Two\ttabbed\nnew line added later",
            "OL Book hotel | Pack | Charger",
            "UL Bullet one",
            "T Item,Cost;Hotel,300",
            "P Caption & <b>not bold</b>",
            "IMG Pictures/photo.png",
        ]
    );
    let Block::Paragraph { runs } = &b[2] else { panic!() };
    assert!(runs.iter().any(|r| r.bold && r.text == "Penang"), "bold from a named style");
    assert!(runs.iter().any(|r| r.italic && r.text == "Ipoh"), "italic from an automatic style");
    assert!(!format!("{b:?}").contains("Footnote") && !format!("{b:?}").contains("removed words") && !format!("{b:?}").contains("Check dates"));
    let info = r.info.as_ref().unwrap();
    assert_eq!(info.title.as_deref(), Some("Trip report"));
    assert_eq!(info.author.as_deref(), Some("A. Rahman"));
    assert_eq!(info.application.as_deref(), Some("LibreOffice 24.8.2.1"));
    assert_eq!(info.comments[0].text, "Check dates");
    let tc = info.tracked_changes.as_ref().unwrap();
    assert_eq!((tc.insertions, tc.deletions), (1, 1));
    assert!(tc.items.iter().any(|c| c.kind == "del" && c.text == "removed words"));
    assert!(picture("story.odt", "Pictures/photo.png").unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn epub_chapters_in_reading_order_with_cover_and_pictures() {
    let r = open("book.epub");
    assert_eq!((r.format, r.format_label), ("epub", "EPUB e-book"));
    let b = blocks(&r);
    let t = text_blocks(b);
    assert_eq!(t[0], "IMG OEBPS/Images/cover.png");
    assert_eq!(t[1], "H1 Chapter\u{a0}One");
    assert_eq!(t[2], "P It was a dark and stormy night—the lamp [] flickered.", "the DOCTYPE's entity is never expanded");
    assert_eq!(t[3], "IMG OEBPS/Images/pic 1.png");
    assert_eq!(t[4], "UL Oil | Wick");
    assert_eq!(t[6], "H2 Chapter Two");
    assert!(t.contains(&"T Day,Miles;1,12".to_owned()));
    assert!(t.contains(&"P Broken markup".to_owned()), "a broken chapter keeps what was read");
    assert!(!format!("{b:?}").contains("alert"), "scripts are dropped");
    let info = r.info.as_ref().unwrap();
    assert_eq!((info.title.as_deref(), info.author.as_deref()), (Some("The Lamp"), Some("A. Writer")));
    assert!(picture("book.epub", "OEBPS/Images/pic 1.png").unwrap().starts_with(b"\x89PNG"));
    assert_eq!(picture("book.epub", "OEBPS/Styles/style.css").unwrap_err().code(), "unsupported");
}

#[test]
fn rtf_text_styles_lists_tables_and_hidden_parts() {
    let r = open("letter.rtf");
    assert_eq!((r.format, r.format_label), ("rtf", "Rich Text document"));
    let b = blocks(&r);
    assert_eq!(
        text_blocks(b),
        vec![
            "H1 Letter to the team",
            "P Dear team, we finished 0.8% above target in Q3. Café talk — on Friday.",
            "H2 Next steps",
            "UL Review pricing | Roll out scanning",
            "T Region,Revenue;East,9,119",
            "P Thanks!",
            "P Tom & Jerry <script>alert(1)</script> {braces}",
        ]
    );
    let all = format!("{b:?}");
    for hidden in ["header", "footer", "hidden note", "Check the number", "everyone", "Calibri", "8950"] {
        assert!(!all.contains(hidden), "{hidden} must not show in the page");
    }
    let info = r.info.as_ref().unwrap();
    assert_eq!(info.title.as_deref(), Some("Letter to the team"));
    assert_eq!(info.created.as_deref(), Some("2026-10-30T16:45:00"));
    assert_eq!(info.comments[0].text, "Check the number");
    assert_eq!(info.tracked_changes.as_ref().unwrap().items[0].text, ", everyone");
}

