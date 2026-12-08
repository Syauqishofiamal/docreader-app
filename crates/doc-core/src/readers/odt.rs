//! OpenDocument text (.odt, from LibreOffice, Google Docs and others):
//! content.xml to blocks, with bold, italic and headings worked out from the
//! paragraph and character styles (content.xml and styles.xml), lists,
//! tables, pictures, comments and tracked changes. Deleted text from tracked
//! changes is listed in "About this file", never shown in the page. Macros,
//! scripts, forms and embedded objects are ignored.

use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};

use zip::ZipArchive;

use crate::budget::Budget;
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{Comment, DocInfo, Document, Run, TrackedChange, TrackedChanges, clip, push_run};
use crate::readers::flow::{Flow, MAX_TABLE_COLS, MAX_TABLE_ROWS, TableBuild, collapse_space, points, trim_runs};
use crate::xml::{Ev, XmlReader, attr};
use crate::zipguard::{map_zip_err, percent_decode, read_entry, resolve_target};

pub struct OdtOut {
    pub document: Document,
    pub info: DocInfo,
}

const SMALL_PART: u64 = 4 * 1024 * 1024;
const MAX_STYLE_CHAIN: usize = 12;
const MAX_SPACES: usize = 200;
/// Elements whose content is not part of the page.
const SKIP: [&str; 14] = [
    "sequence-decls", "variable-decls", "user-field-decls", "dde-connection-decls", "forms", "scripts", "note",
    "font-face-decls", "hidden-paragraph", "hidden-text", "object", "object-ole", "binary-data", "illustration-index-source",
];

#[derive(Debug, Default)]
struct Style {
    parent: Option<String>,
    display: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    outline: Option<u8>,
}

#[derive(Debug, Default)]
struct Styles {
    styles: HashMap<String, Style>,
    /// List style name -> numbered?
    lists: HashMap<String, bool>,
}

fn weight_is_bold(v: &str) -> Option<bool> {
    match v {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        n => n.parse::<u32>().ok().map(|w| w >= 600),
    }
}

/// "Title" -> 1, "Subtitle" -> 2, "Heading 3" or "Heading_20_3" -> 3.
fn heading_name(name: &str) -> Option<u8> {
    let label: String = name.replace("_20_", " ").chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_ascii_lowercase();
    match label.as_str() {
        "title" => Some(1),
        "subtitle" => Some(2),
        l => l.strip_prefix("heading").and_then(|d| d.parse::<u8>().ok()).filter(|d| (1..=6).contains(d)),
    }
}

impl Styles {
    fn chain<'a>(&'a self, name: Option<&'a str>) -> impl Iterator<Item = (&'a str, &'a Style)> + 'a {
        let mut next = name;
        std::iter::from_fn(move || {
            let n = next?;
            let s = self.styles.get(n)?;
            next = s.parent.as_deref();
            Some((n, s))
        })
        .take(MAX_STYLE_CHAIN)
    }

    fn bold(&self, name: Option<&str>) -> Option<bool> {
        self.chain(name).find_map(|(_, s)| s.bold)
    }

    fn italic(&self, name: Option<&str>) -> Option<bool> {
        self.chain(name).find_map(|(_, s)| s.italic)
    }

    /// Heading level of a paragraph style: "Title", "Subtitle", "Heading N", or
    /// a style with an outline level. The name alone counts too, since some
    /// writers use "Title" without defining it.
    fn heading(&self, name: Option<&str>) -> Option<u8> {
        for (n, s) in self.chain(name) {
            if let Some(level) = s.outline.or_else(|| heading_name(s.display.as_deref().unwrap_or(n))) {
                return Some(level);
            }
        }
        name.and_then(heading_name)
    }

    /// Reads the styles of styles.xml, or of content.xml up to its body,
    /// into this set. Later styles of the same name replace earlier ones.
    fn read<R: std::io::BufRead>(&mut self, mut r: XmlReader<'_, R>) -> Result<()> {
        let mut style: Option<String> = None;
        let mut list: Option<String> = None;
        loop {
            match r.next()? {
                Ev::Start { name, .. } if name == "body" => return Ok(()),
                Ev::Start { name, attrs } | Ev::Empty { name, attrs } => match name.as_str() {
                    "style" => {
                        let Some(n) = attr(&attrs, "style:name").or_else(|| attr(&attrs, "name")) else { continue };
                        if self.styles.len() >= limits::MAX_INFO_ITEMS * 20 {
                            continue;
                        }
                        let outline = attr(&attrs, "default-outline-level")
                            .and_then(|v| v.parse::<u8>().ok())
                            .filter(|v| (1..=10).contains(v))
                            .map(|v| v.min(6));
                        self.styles.insert(
                            n.to_owned(),
                            Style {
                                parent: attr(&attrs, "parent-style-name").map(str::to_owned),
                                display: attr(&attrs, "display-name").map(str::to_owned),
                                outline,
                                ..Style::default()
                            },
                        );
                        style = Some(n.to_owned());
                    }
                    "text-properties" => {
                        if let Some(s) = style.as_ref().and_then(|n| self.styles.get_mut(n)) {
                            if let Some(b) = attr(&attrs, "fo:font-weight").or_else(|| attr(&attrs, "font-weight")).and_then(weight_is_bold) {
                                s.bold = Some(b);
                            }
                            if let Some(i) = attr(&attrs, "fo:font-style").or_else(|| attr(&attrs, "font-style")) {
                                s.italic = Some(matches!(i, "italic" | "oblique"));
                            }
                        }
                    }
                    "list-style" => list = attr(&attrs, "style:name").or_else(|| attr(&attrs, "name")).map(str::to_owned),
                    "list-level-style-number" | "list-level-style-bullet" | "list-level-style-image" => {
                        if attr(&attrs, "level") == Some("1")
                            && let Some(l) = list.clone()
                        {
                            self.lists.entry(l).or_insert(name == "list-level-style-number");
                        }
                    }
                    _ => {}
                },
                Ev::End { name } if name == "style" => style = None,
                Ev::End { name } if name == "list-style" => list = None,
                Ev::Eof => return Ok(()),
                _ => {}
            }
        }
    }
}

struct Para {
    runs: Vec<Run>,
    heading: Option<u8>,
    bold: bool,
    italic: bool,
    after_space: bool,
    pictures: Vec<(String, Option<f32>, Option<f32>)>,
}

struct Change {
    kind: &'static str,
    author: String,
    text: String,
}

struct Body<'s> {
    styles: &'s Styles,
    flow: Flow,
    paras: Vec<Para>,
    spans: Vec<(Option<bool>, Option<bool>)>,
    lists: Vec<bool>,
    items: u32,
    tables: Vec<TableBuild>,
    cell_repeat: usize,
    row_repeat: usize,
    frames: Vec<(Option<f32>, Option<f32>, bool)>,
    changes: HashMap<String, Change>,
    change_order: Vec<String>,
    inserting: Vec<String>,
    comments: Vec<Comment>,
}

impl Body<'_> {
    fn style(&self) -> (bool, bool) {
        let para = self.paras.last();
        let bold = self.spans.iter().rev().find_map(|s| s.0).unwrap_or(para.is_some_and(|p| p.bold));
        let italic = self.spans.iter().rev().find_map(|s| s.1).unwrap_or(para.is_some_and(|p| p.italic));
        (bold, italic)
    }

    /// Text of the page. Whitespace collapses as in HTML; text:s, tabs and breaks are kept.
    fn text(&mut self, t: &str, literal: bool) {
        let (bold, italic) = self.style();
        let Some(p) = self.paras.last_mut() else { return };
        let t = if literal { t.to_owned() } else { collapse_space(t, p.after_space) };
        if t.is_empty() || !self.flow.take_text(t.len()) {
            return;
        }
        p.after_space = t.ends_with([' ', '\n', '\t']);
        push_run(&mut p.runs, &t, bold, italic);
        for id in &self.inserting {
            if let Some(c) = self.changes.get_mut(id)
                && c.text.len() < limits::MAX_INFO_CHARS * 4
            {
                c.text.push_str(&t);
            }
        }
    }

    fn start_para(&mut self, style: Option<&str>, heading: Option<u8>) {
        self.paras.push(Para {
            runs: Vec::new(),
            heading: heading.or_else(|| self.styles.heading(style)),
            bold: self.styles.bold(style).unwrap_or(false),
            italic: self.styles.italic(style).unwrap_or(false),
            after_space: true,
            pictures: Vec::new(),
        });
    }

    fn end_para(&mut self) {
        let Some(p) = self.paras.pop() else { return };
        let runs = trim_runs(p.runs);
        if let Some(t) = self.tables.last_mut() {
            t.add_to_cell(runs);
            return;
        }
        if let Some(level) = p.heading {
            self.flow.heading(level, runs);
        } else if self.items > 0 {
            self.flow.list_item(self.lists.last().copied().unwrap_or(false), runs);
        } else {
            self.flow.paragraph(runs);
        }
        for (media, w, h) in p.pictures {
            self.flow.picture(media, None, w, h);
        }
    }

    fn picture(&mut self, href: &str) {
        let Some(frame) = self.frames.last_mut() else { return };
        // A frame may list the same picture twice (an SVG and a PNG fallback): keep the first raster one.
        let lower = href.to_ascii_lowercase();
        if frame.2 || lower.ends_with(".svg") || lower.ends_with(".wmf") || lower.ends_with(".emf") || lower.ends_with(".svm") {
            return;
        }
        let Some(media) = resolve_target("content.xml", &percent_decode(href)) else { return };
        frame.2 = true;
        let (w, h) = (frame.0, frame.1);
        if !self.tables.is_empty() {
            return;
        }
        match self.paras.last_mut() {
            Some(p) => p.pictures.push((media, w, h)),
            None => self.flow.picture(media, None, w, h),
        }
    }

    fn end_table(&mut self) {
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

    /// A repeat count, capped one past `cap` so that going over the cap is noticed.
    fn repeat(attrs: &[(String, String)], name: &str, cap: usize) -> usize {
        attr(attrs, name).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, cap + 1)
    }

    fn start(&mut self, r: &mut XmlReader<'_, impl std::io::BufRead>, name: &str, attrs: &[(String, String)]) -> Result<()> {
        if SKIP.contains(&name) || name.ends_with("-source") {
            return r.skip_element();
        }
        let style = attr(attrs, "style-name");
        match name {
            "h" => {
                let level = attr(attrs, "outline-level").and_then(|v| v.parse::<u8>().ok()).unwrap_or(1).clamp(1, 6);
                self.start_para(style, Some(level));
            }
            "p" => self.start_para(style, None),
            "span" => self.spans.push((self.styles.bold(style), self.styles.italic(style))),
            "list" => {
                let inherited = self.lists.last().copied().unwrap_or(false);
                self.lists.push(style.and_then(|s| self.styles.lists.get(s)).copied().unwrap_or(inherited));
            }
            "list-item" | "list-header" => self.items += 1,
            "table" => self.tables.push(TableBuild::default()),
            "table-row" => self.row_repeat = Self::repeat(attrs, "number-rows-repeated", MAX_TABLE_ROWS),
            "table-cell" => self.cell_repeat = Self::repeat(attrs, "number-columns-repeated", MAX_TABLE_COLS),
            "covered-table-cell" => r.skip_element()?,
            "frame" => self.frames.push((attr(attrs, "width").and_then(points), attr(attrs, "height").and_then(points), false)),
            "image" => {
                if let Some(href) = attr(attrs, "xlink:href").or_else(|| attr(attrs, "href")) {
                    self.picture(href);
                }
                r.skip_element()?;
            }
            "tracked-changes" => self.tracked_changes(r)?,
            "annotation" => self.annotation(r)?,
            _ => {}
        }
        Ok(())
    }

    fn empty(&mut self, name: &str, attrs: &[(String, String)]) {
        match name {
            "s" => {
                let n = attr(attrs, "c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_SPACES);
                self.text(&" ".repeat(n), true);
            }
            "tab" => self.text("\t", true),
            "line-break" => self.text("\n", true),
            "p" | "h" => {}
            "table-cell" => {
                if let Some(t) = self.tables.last_mut() {
                    t.end_cell(Self::repeat(attrs, "number-columns-repeated", MAX_TABLE_COLS));
                }
            }
            "image" => {
                if let Some(href) = attr(attrs, "xlink:href").or_else(|| attr(attrs, "href")) {
                    self.picture(href);
                }
            }
            "change-start" => {
                if let Some(id) = attr(attrs, "change-id")
                    && self.inserting.len() < 64
                {
                    self.inserting.push(id.to_owned());
                }
            }
            "change-end" => {
                if let Some(id) = attr(attrs, "change-id") {
                    self.inserting.retain(|i| i != id);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "p" | "h" => self.end_para(),
            "span" => {
                self.spans.pop();
            }
            "list" => {
                self.lists.pop();
            }
            "list-item" | "list-header" => self.items = self.items.saturating_sub(1),
            "table-cell" => {
                let repeat = std::mem::replace(&mut self.cell_repeat, 1);
                if let Some(t) = self.tables.last_mut() {
                    t.end_cell(repeat);
                }
            }
            "table-row" => {
                let repeat = std::mem::replace(&mut self.row_repeat, 1);
                if let Some(t) = self.tables.last_mut() {
                    t.end_row();
                    // Repeated rows: real ones are copied; repeated empty padding is dropped.
                    if let Some(last) = t.rows.last().cloned()
                        && !last.is_empty()
                    {
                        for _ in 1..repeat {
                            if t.rows.len() >= MAX_TABLE_ROWS {
                                t.truncated = true;
                                break;
                            }
                            t.rows.push(last.clone());
                        }
                    }
                }
            }
            "table" => self.end_table(),
            "frame" => {
                self.frames.pop();
            }
            _ => {}
        }
    }

    /// text:tracked-changes: who changed what. Deleted text is kept for "About this file" only.
    fn tracked_changes(&mut self, r: &mut XmlReader<'_, impl std::io::BufRead>) -> Result<()> {
        let mut depth = 0usize;
        let (mut id, mut kind, mut author, mut text) = (None::<String>, None::<&'static str>, String::new(), String::new());
        let mut in_creator = false;
        let mut in_deleted = false;
        loop {
            match r.next()? {
                Ev::Start { name, attrs } => {
                    depth += 1;
                    match name.as_str() {
                        "changed-region" => {
                            id = attr(&attrs, "text:id").or_else(|| attr(&attrs, "id")).map(str::to_owned);
                            (kind, author, text) = (None, String::new(), String::new());
                        }
                        "insertion" => kind = Some("ins"),
                        "deletion" => kind = Some("del"),
                        "creator" => in_creator = true,
                        "p" | "h" if kind == Some("del") => in_deleted = true,
                        _ => {}
                    }
                }
                Ev::Text(t) => {
                    if in_creator && author.len() < 200 {
                        author.push_str(&t);
                    } else if in_deleted && text.len() < limits::MAX_INFO_CHARS * 4 {
                        text.push_str(&t);
                    }
                }
                Ev::End { name } => {
                    match name.as_str() {
                        "creator" => in_creator = false,
                        "p" | "h" => {
                            if in_deleted && !text.is_empty() {
                                text.push(' ');
                            }
                            in_deleted = false;
                        }
                        "changed-region" => {
                            if let (Some(i), Some(k)) = (id.take(), kind.take())
                                && self.changes.len() < limits::MAX_INFO_ITEMS * 4
                            {
                                let author = if author.trim().is_empty() { "Unknown".to_owned() } else { clip(author.trim(), 200) };
                                self.change_order.push(i.clone());
                                self.changes.insert(i, Change { kind: k, author, text: std::mem::take(&mut text) });
                            }
                        }
                        _ => {}
                    }
                    if depth == 0 {
                        return Ok(());
                    }
                    depth -= 1;
                }
                Ev::Empty { .. } => {}
                Ev::Eof => return Err(DocError::Corrupt("odt tracked changes")),
            }
        }
    }

    /// office:annotation: a comment, shown in "About this file", not in the page.
    fn annotation(&mut self, r: &mut XmlReader<'_, impl std::io::BufRead>) -> Result<()> {
        let mut depth = 0usize;
        let (mut author, mut text) = (String::new(), String::new());
        let (mut in_creator, mut in_date) = (false, false);
        loop {
            match r.next()? {
                Ev::Start { name, .. } => {
                    depth += 1;
                    match name.as_str() {
                        "creator" => in_creator = true,
                        "date" => in_date = true,
                        "p" | "h" if !text.is_empty() => text.push(' '),
                        _ => {}
                    }
                }
                Ev::Text(t) => {
                    if in_creator {
                        if author.len() < 200 {
                            author.push_str(&t);
                        }
                    } else if !in_date && text.len() < limits::MAX_INFO_CHARS * 4 {
                        text.push_str(&t);
                    }
                }
                Ev::End { name } => {
                    match name.as_str() {
                        "creator" => in_creator = false,
                        "date" => in_date = false,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                Ev::Empty { .. } => {}
                Ev::Eof => return Err(DocError::Corrupt("odt comment")),
            }
        }
        if !text.trim().is_empty() && self.comments.len() < limits::MAX_INFO_ITEMS {
            let author = if author.trim().is_empty() { "Unknown".to_owned() } else { clip(author.trim(), 200) };
            self.comments.push(Comment { author, location: None, text: clip(text.trim(), limits::MAX_INFO_CHARS) });
        }
        Ok(())
    }

    fn parse<R: std::io::BufRead>(&mut self, mut r: XmlReader<'_, R>) -> Result<()> {
        let mut in_body = false;
        loop {
            match r.next()? {
                Ev::Start { name, attrs } => {
                    if !in_body {
                        // Only office:body holds the page; styles were read separately.
                        in_body = name == "body";
                        if matches!(name.as_str(), "automatic-styles" | "font-face-decls" | "scripts") {
                            r.skip_element()?;
                        }
                        continue;
                    }
                    self.start(&mut r, &name, &attrs)?;
                }
                Ev::Empty { name, attrs } => {
                    if in_body {
                        self.empty(&name, &attrs);
                    }
                }
                Ev::End { name } => {
                    if name == "body" {
                        in_body = false;
                    } else if in_body {
                        self.end(&name);
                    }
                }
                Ev::Text(t) => {
                    if in_body {
                        self.text(&t, false);
                    }
                }
                Ev::Eof => break,
            }
            if self.flow.truncated && self.tables.is_empty() && self.paras.is_empty() {
                break;
            }
        }
        while !self.paras.is_empty() {
            self.end_para();
        }
        while !self.tables.is_empty() {
            self.end_table();
        }
        Ok(())
    }
}

fn read_meta(xml: &[u8], info: &mut DocInfo, budget: &Budget) -> Result<()> {
    let mut r = XmlReader::new(xml, budget);
    let mut current: Option<String> = None;
    let mut text = String::new();
    loop {
        match r.next()? {
            Ev::Start { name, .. } => {
                current = Some(name);
                text.clear();
            }
            Ev::Text(t) => {
                if current.is_some() && text.len() < limits::MAX_INFO_CHARS * 2 {
                    text.push_str(&t);
                }
            }
            Ev::End { name } => {
                if current.as_deref() == Some(name.as_str()) {
                    let v = Some(clip(text.trim(), limits::MAX_INFO_CHARS)).filter(|v| !v.is_empty());
                    match name.as_str() {
                        "title" => info.title = v,
                        "initial-creator" => info.author = v,
                        "creator" => info.last_modified_by = v,
                        "creation-date" => info.created = v,
                        "date" => info.modified = v,
                        // "LibreOffice/7.6.4.1$Linux_X86_64 LibreOffice_project/..." -> "LibreOffice 7.6.4.1"
                        "generator" => {
                            info.application = v.map(|g| g.split('$').next().unwrap_or_default().replacen('/', " ", 1).trim().to_owned())
                        }
                        _ => {}
                    }
                }
                current = None;
            }
            Ev::Eof => return Ok(()),
            Ev::Empty { .. } => {}
        }
    }
}

pub fn read<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<OdtOut> {
    let mut styles = Styles::default();
    if let Some(x) = read_entry(zip, "styles.xml", limits::MAX_PART_XML_BYTES)? {
        styles.read(XmlReader::new(x.as_slice(), budget))?;
    }
    // content.xml's own (automatic) styles come after, so they win.
    styles.read(XmlReader::new(BufReader::new(zip.by_name("content.xml").map_err(map_zip_err)?), budget))?;

    let mut info = DocInfo::default();
    if let Some(x) = read_entry(zip, "meta.xml", SMALL_PART)? {
        read_meta(&x, &mut info, budget)?;
    }

    let entry = zip.by_name("content.xml").map_err(map_zip_err)?;
    let mut body = Body {
        styles: &styles,
        flow: Flow::new(),
        paras: Vec::new(),
        spans: Vec::new(),
        lists: Vec::new(),
        items: 0,
        tables: Vec::new(),
        cell_repeat: 1,
        row_repeat: 1,
        frames: Vec::new(),
        changes: HashMap::new(),
        change_order: Vec::new(),
        inserting: Vec::new(),
        comments: Vec::new(),
    };
    body.parse(XmlReader::new(BufReader::new(entry), budget))?;

    if !body.changes.is_empty() {
        let mut tc = TrackedChanges::default();
        for id in &body.change_order {
            let Some(c) = body.changes.remove(id) else { continue };
            if c.kind == "ins" {
                tc.insertions += 1;
            } else {
                tc.deletions += 1;
            }
            if !c.text.trim().is_empty() && tc.items.len() < limits::MAX_INFO_ITEMS {
                tc.items.push(TrackedChange { kind: c.kind, author: c.author, text: clip(c.text.trim(), limits::MAX_INFO_CHARS) });
            }
        }
        info.tracked_changes = Some(tc);
    }
    info.comments = body.comments;
    Ok(OdtOut { document: body.flow.into_document(), info })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_chains_give_bold_and_headings() {
        let budget = Budget::new(std::time::Duration::from_secs(5));
        let mut s = Styles::default();
        let xml = br#"<office:styles xmlns:style="s" xmlns:fo="f" xmlns:text="t">
            <style:style style:name="Heading_20_2" style:display-name="Heading 2" style:family="paragraph"/>
            <style:style style:name="Strong" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
            <style:style style:name="T1" style:parent-style-name="Strong" style:family="text"/>
            <text:list-style style:name="L1"><text:list-level-style-number text:level="1"/></text:list-style>
            <text:list-style style:name="L2"><text:list-level-style-bullet text:level="1"/></text:list-style>
        </office:styles>"#;
        s.read(XmlReader::new(&xml[..], &budget)).unwrap_or_else(|_| unreachable!());
        assert_eq!(s.bold(Some("T1")), Some(true));
        assert_eq!(s.heading(Some("Heading_20_2")), Some(2));
        assert_eq!(s.lists.get("L1"), Some(&true));
        assert_eq!(s.lists.get("L2"), Some(&false));
        assert_eq!(s.heading(Some("missing")), None);
    }
}
