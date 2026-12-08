//! XHTML (e-book chapters) to blocks. Lenient, because real e-books are
//! often not quite valid: a chapter that stops parsing keeps what was read
//! before the problem. Scripts, styles, forms and media players are dropped,
//! links are plain text, and pictures are only ever read from inside the book.

use crate::budget::Budget;
use crate::error::{DocError, Result};
use crate::model::{Run, push_run};
use crate::readers::flow::{Flow, TableBuild, collapse_space, points, trim_runs};
use crate::xml::{Ev, XmlReader, attr};
use crate::zipguard::{percent_decode, resolve_target};

/// Elements whose content is never shown.
const SKIP: [&str; 17] = [
    "head", "script", "style", "title", "noscript", "template", "object", "embed", "iframe", "audio", "video", "math",
    "select", "button", "textarea", "canvas", "map",
];

/// Elements that start and end a paragraph.
const BLOCKS: [&str; 24] = [
    "html", "body", "p", "div", "section", "article", "header", "footer", "blockquote", "figure", "figcaption", "aside",
    "nav", "main", "address", "center", "dd", "dt", "dl", "hr", "caption", "tbody", "thead", "tfoot",
];

const MAX_TABLE_NESTING: usize = 16;

struct Chapter<'f, 'p> {
    flow: &'f mut Flow,
    path: &'p str,
    runs: Vec<Run>,
    after_space: bool,
    bold: u32,
    italic: u32,
    pre: u32,
    heading: Option<u8>,
    lists: Vec<bool>,
    items: u32,
    tables: Vec<TableBuild>,
}

fn heading_level(name: &str) -> Option<u8> {
    let n = name.strip_prefix('h')?.parse::<u8>().ok()?;
    (1..=6).contains(&n).then_some(n)
}

impl Chapter<'_, '_> {
    fn flush(&mut self) {
        let runs = trim_runs(std::mem::take(&mut self.runs));
        self.after_space = true;
        if runs.is_empty() {
            return;
        }
        if let Some(t) = self.tables.last_mut() {
            t.add_to_cell(runs);
        } else if let Some(level) = self.heading {
            self.flow.heading(level, runs);
        } else if self.items > 0 {
            let ordered = self.lists.last().copied().unwrap_or(false);
            self.flow.list_item(ordered, runs);
        } else {
            self.flow.paragraph(runs);
        }
    }

    fn text(&mut self, t: &str) {
        let t = if self.pre > 0 { t.to_owned() } else { collapse_space(t, self.after_space) };
        if t.is_empty() || !self.flow.take_text(t.len()) {
            return;
        }
        self.after_space = t.ends_with([' ', '\n']);
        push_run(&mut self.runs, &t, self.bold > 0, self.italic > 0);
    }

    fn line_break(&mut self) {
        if self.flow.take_text(1) {
            push_run(&mut self.runs, "\n", self.bold > 0, self.italic > 0);
            self.after_space = true;
        }
    }

    /// A picture from the book itself. Pictures in tables are left out (cells hold text only).
    fn picture(&mut self, src: &str, alt: Option<&str>, width: Option<&str>, height: Option<&str>) {
        let Some(media) = resolve_target(self.path, &percent_decode(src)) else { return };
        if !self.tables.is_empty() {
            return;
        }
        self.flush();
        let alt = alt.map(str::trim).filter(|a| !a.is_empty()).map(|a| crate::model::clip(a, 300));
        self.flow.picture(media, alt, width.and_then(points), height.and_then(points));
    }

    fn start(&mut self, r: &mut XmlReader<'_, &[u8]>, name: &str, attrs: &[(String, String)]) -> Result<()> {
        if SKIP.contains(&name) {
            return r.skip_element();
        }
        if let Some(level) = heading_level(name) {
            self.flush();
            self.heading = Some(level);
            return Ok(());
        }
        match name {
            "svg" => self.svg(r)?,
            "img" | "image" => self.image(attrs),
            "br" => self.line_break(),
            "b" | "strong" => self.bold += 1,
            "i" | "em" | "cite" | "dfn" | "var" => self.italic += 1,
            "pre" => {
                self.flush();
                self.pre += 1;
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.push(name == "ol");
            }
            "li" => {
                self.flush();
                self.items += 1;
            }
            "table" => {
                self.flush();
                if self.tables.len() >= MAX_TABLE_NESTING {
                    return r.skip_element();
                }
                self.tables.push(TableBuild::default());
            }
            "td" | "th" => self.flush(),
            n if BLOCKS.contains(&n) => self.flush(),
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, name: &str) {
        if heading_level(name).is_some() {
            self.flush();
            self.heading = None;
            return;
        }
        match name {
            "b" | "strong" => self.bold = self.bold.saturating_sub(1),
            "i" | "em" | "cite" | "dfn" | "var" => self.italic = self.italic.saturating_sub(1),
            "pre" => {
                self.flush();
                self.pre = self.pre.saturating_sub(1);
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
            }
            "li" => {
                self.flush();
                self.items = self.items.saturating_sub(1);
            }
            "td" | "th" => {
                self.flush();
                if let Some(t) = self.tables.last_mut() {
                    t.end_cell(1);
                }
            }
            "tr" => {
                self.flush();
                if let Some(t) = self.tables.last_mut() {
                    if !t.cell.is_empty() {
                        t.end_cell(1);
                    }
                    t.end_row();
                }
            }
            "table" => {
                self.flush();
                self.close_table();
            }
            n if BLOCKS.contains(&n) => self.flush(),
            _ => {}
        }
    }

    fn close_table(&mut self) {
        let Some(mut done) = self.tables.pop() else { return };
        if !done.row.is_empty() {
            done.end_row();
        }
        match self.tables.last_mut() {
            Some(outer) => done.flatten_into(outer),
            None => {
                if done.truncated {
                    self.flow.truncated = true;
                }
                self.flow.table(done.rows);
            }
        }
    }

    fn image(&mut self, attrs: &[(String, String)]) {
        let src = attr(attrs, "src").or_else(|| attr(attrs, "xlink:href")).or_else(|| attr(attrs, "href"));
        if let Some(src) = src {
            self.picture(src, attr(attrs, "alt"), attr(attrs, "width"), attr(attrs, "height"));
        }
    }

    /// An SVG page (common for covers): its first embedded picture; drawings are not shown.
    fn svg(&mut self, r: &mut XmlReader<'_, &[u8]>) -> Result<()> {
        let mut found: Option<String> = None;
        let mut level = 1usize;
        while level > 0 {
            let (name, attrs, start) = match r.next()? {
                Ev::Start { name, attrs } => (name, attrs, true),
                Ev::Empty { name, attrs } => (name, attrs, false),
                Ev::End { .. } => {
                    level -= 1;
                    continue;
                }
                Ev::Text(_) => continue,
                Ev::Eof => break,
            };
            if start {
                level += 1;
            }
            if found.is_none() && name.eq_ignore_ascii_case("image") {
                found = attr(&attrs, "xlink:href").or_else(|| attr(&attrs, "href")).map(str::to_owned);
            }
        }
        if let Some(src) = found {
            self.picture(&src, None, None, None);
        }
        Ok(())
    }
}

/// Adds one chapter's blocks to `flow`. `path` is the chapter's name inside
/// the book, for finding its pictures. Only running out of time is an error:
/// a broken chapter keeps what was read.
pub fn read_chapter(xml: &[u8], path: &str, budget: &Budget, flow: &mut Flow) -> Result<()> {
    let mut r = XmlReader::xhtml(xml, budget);
    let mut ch = Chapter {
        flow,
        path,
        runs: Vec::new(),
        after_space: true,
        bold: 0,
        italic: 0,
        pre: 0,
        heading: None,
        lists: Vec::new(),
        items: 0,
        tables: Vec::new(),
    };
    loop {
        let ev = match r.next() {
            Ok(ev) => ev,
            Err(DocError::Timeout) => return Err(DocError::Timeout),
            Err(e) => {
                log::info!("e-book chapter ended early: {e}");
                break;
            }
        };
        match ev {
            Ev::Start { name, attrs } => {
                let name = name.to_ascii_lowercase();
                match ch.start(&mut r, &name, &attrs) {
                    Ok(()) => {}
                    Err(DocError::Timeout) => return Err(DocError::Timeout),
                    Err(_) => break,
                }
            }
            Ev::Empty { name, attrs } => {
                let name = name.to_ascii_lowercase();
                match name.as_str() {
                    "br" => ch.line_break(),
                    "img" | "image" => ch.image(&attrs),
                    "td" | "th" => {
                        ch.flush();
                        if let Some(t) = ch.tables.last_mut() {
                            t.end_cell(1);
                        }
                    }
                    n if BLOCKS.contains(&n) || heading_level(n).is_some() => ch.flush(),
                    _ => {}
                }
            }
            Ev::End { name } => ch.end(&name.to_ascii_lowercase()),
            Ev::Text(t) => ch.text(&t),
            Ev::Eof => break,
        }
        if ch.flow.truncated && ch.tables.is_empty() {
            break;
        }
    }
    ch.flush();
    while !ch.tables.is_empty() {
        ch.close_table();
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::model::Block;

    fn blocks(html: &str) -> Vec<Block> {
        let budget = Budget::new(std::time::Duration::from_secs(5));
        let mut flow = Flow::new();
        read_chapter(html.as_bytes(), "OEBPS/Text/c1.xhtml", &budget, &mut flow).unwrap_or_else(|_| unreachable!());
        flow.blocks
    }

    fn text(runs: &[Run]) -> String {
        runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn headings_paragraphs_lists_tables_and_pictures() {
        let b = blocks(concat!(
            "<?xml version='1.0'?><!DOCTYPE html><html xmlns='http://www.w3.org/1999/xhtml'><head><title>T</title>",
            "<style>p{}</style></head><body><h1>Chapter&nbsp;1</h1>",
            "<p>  Some   <b>bold</b> and\n<i>italic</i>  text.<br/>Next line</p>",
            "<ul><li>one</li><li>two</li></ul><ol><li>first</li></ol>",
            "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td><p>2</p><p>3</p></td></tr></table>",
            "<p><img src='../Images/pic%201.jpg' alt='A map' width='300'/></p>",
            "<script>alert(1)</script><p><a href='http://example.invalid'>link</a></p></body></html>",
        ));
        assert!(matches!(&b[0], Block::Heading { level: 1, runs } if text(runs) == "Chapter\u{a0}1"));
        let Block::Paragraph { runs } = &b[1] else { unreachable!() };
        assert_eq!(text(runs), "Some bold and italic text.\nNext line");
        assert!(runs.iter().any(|r| r.bold && r.text == "bold"));
        assert!(matches!(&b[2], Block::List { ordered: false, items } if items.len() == 2));
        assert!(matches!(&b[3], Block::List { ordered: true, .. }));
        let Block::Table { rows, .. } = &b[4] else { unreachable!() };
        assert_eq!(text(&rows[1][1]), "2\n3");
        assert!(matches!(&b[5], Block::Picture { media, alt: Some(a), width: Some(w), .. }
            if media == "OEBPS/Images/pic 1.jpg" && a == "A map" && (*w - 225.0).abs() < 0.01));
        assert!(matches!(&b[6], Block::Paragraph { runs } if text(runs) == "link"));
        assert_eq!(b.len(), 7, "{b:?}");
    }

    #[test]
    fn broken_chapters_keep_what_was_read() {
        let b = blocks("<html><body><p>kept</p><p>a & b</p></body></html>");
        assert!(matches!(&b[0], Block::Paragraph { runs } if text(runs) == "kept"));
        let b = blocks("<html><body><svg><image xlink:href='../Images/cover.jpg'/></svg></body></html>");
        assert!(matches!(&b[0], Block::Picture { media, .. } if media == "OEBPS/Images/cover.jpg"));
    }
}
