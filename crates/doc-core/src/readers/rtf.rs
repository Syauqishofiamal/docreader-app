//! Rich Text (.rtf, from WordPad, Word and others) to blocks: paragraphs,
//! headings (by outline level or by "heading N" style), bold and italic,
//! lists, tables, the title and author, comments and tracked changes.
//!
//! RTF is a stream of groups `{...}`, control words `\b` and text. Parts that
//! are not the page are skipped whole: fonts, colours, styles (read only for
//! their names), pictures, embedded objects, headers, footers, footnotes,
//! field instructions and hidden text. Deleted revisions are listed in "About
//! this file", never shown. Nesting is capped and `\bin` data is bounds-checked.

use std::io::Read;

use crate::budget::{Budget, Ticker};
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{Comment, DocInfo, Document, TrackedChange, TrackedChanges, clip, push_run};
use crate::readers::flow::{Flow, TableBuild, trim_runs};

pub struct RtfOut {
    pub document: Document,
    pub info: DocInfo,
}

const MAX_WORD: usize = 32;
const MAX_PARAM_DIGITS: usize = 10;

/// Destinations whose content is never shown.
const SKIPPED: [&str; 59] = [
    "fonttbl", "colortbl", "pict", "object", "header", "headerl", "headerr", "headerf", "footer", "footerl", "footerr",
    "footerf", "footnote", "fldinst", "xe", "tc", "tcn", "bkmkstart", "bkmkend", "themedata", "colorschememapping",
    "latentstyles", "datastore", "xmlnstbl", "listtable", "listoverridetable", "rsidtbl", "generator", "pgdsctbl",
    "filetbl", "revtbl", "mmathPr", "nonshppict", "shppict", "shp", "shpinst", "shptxt", "sp", "sn", "sv", "atnid",
    "atrfstart", "atrfend", "atndate", "atnref", "docvar", "userprops", "wgrffmtfilter", "fchars", "lchars", "ftnsep",
    "ftnsepc", "ftncn", "aftnsep", "aftnsepc", "aftncn", "template", "listpicture", "info",
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum InfoField {
    Title,
    Author,
    Operator,
    Created,
    Revised,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Dest {
    Body,
    Skip,
    Info(InfoField),
    /// Text Word writes before a list item ("1.", "•"): read only to tell numbered from bulleted.
    ListText,
    StyleSheet,
    Annotation,
    AnnotationAuthor,
}

#[derive(Debug, Clone, Copy)]
struct Group {
    dest: Dest,
    bold: bool,
    italic: bool,
    hidden: bool,
    deleted: bool,
    inserted: bool,
    /// Characters to skip after a \u (its plain-text stand-in).
    uc: usize,
}

const DOCUMENT: Group = Group { dest: Dest::Body, bold: false, italic: false, hidden: false, deleted: false, inserted: false, uc: 1 };

/// Paragraph properties last until \pard.
#[derive(Default)]
struct Paragraph {
    runs: Vec<crate::model::Run>,
    in_table: bool,
    style: Option<i32>,
    outline: Option<u8>,
    list: bool,
    /// From the list text: numbered (true) or bulleted (false).
    numbered: Option<bool>,
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
    stack: Vec<Group>,
    group_start: bool,
    /// The next control word names a destination (it followed \*).
    star: bool,
    flow: Flow,
    para: Paragraph,
    table: Option<TableBuild>,
    skip_chars: usize,
    high_surrogate: Option<u32>,
    styles: Vec<(i32, String)>,
    style_id: Option<i32>,
    style_name: String,
    list_text: String,
    info: DocInfo,
    info_text: String,
    date: [i32; 5],
    comment: String,
    comment_author: String,
    author_text: String,
    comments: Vec<Comment>,
    changes: TrackedChanges,
    deleted_text: String,
}

/// Windows-1252, the default RTF code page, for bytes 0x80 to 0x9F.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD,
    0x017D, 0xFFFD, 0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
    0x0153, 0xFFFD, 0x017E, 0x0178,
];

fn cp1252(b: u8) -> char {
    match b {
        0x80..=0x9F => CP1252_HIGH.get(usize::from(b - 0x80)).and_then(|&c| char::from_u32(u32::from(c))).unwrap_or('\u{FFFD}'),
        _ => char::from(b),
    }
}

fn heading_from_style(name: &str) -> Option<u8> {
    let s: String = name.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match s.as_str() {
        "title" => Some(1),
        "subtitle" => Some(2),
        _ => s.strip_prefix("heading").and_then(|d| d.parse::<u8>().ok()).filter(|d| (1..=6).contains(d)),
    }
}

impl Parser<'_> {
    fn group(&self) -> Group {
        self.stack.last().copied().unwrap_or(DOCUMENT)
    }

    fn set(&mut self, f: impl FnOnce(&mut Group)) {
        if let Some(g) = self.stack.last_mut() {
            f(g);
        }
    }

    fn in_body(&self) -> bool {
        self.group().dest == Dest::Body
    }

    /// One character of text, unless it is the stand-in for a \u character.
    fn put(&mut self, c: char) {
        if self.skip_chars > 0 {
            self.skip_chars -= 1;
            return;
        }
        let mut buf = [0u8; 4];
        self.put_str(c.encode_utf8(&mut buf));
    }

    /// Text, sent where the current destination says.
    fn put_str(&mut self, s: &str) {
        let g = self.group();
        match g.dest {
            Dest::Body => {
                if g.hidden {
                    return;
                }
                if g.deleted {
                    if self.deleted_text.len() < limits::MAX_INFO_CHARS * 4 {
                        self.deleted_text.push_str(s);
                    }
                } else if self.flow.take_text(s.len()) {
                    push_run(&mut self.para.runs, s, g.bold, g.italic);
                }
            }
            Dest::Info(_) => {
                if self.info_text.len() < limits::MAX_INFO_CHARS * 2 {
                    self.info_text.push_str(s);
                }
            }
            Dest::ListText => {
                if self.list_text.len() < 64 {
                    self.list_text.push_str(s);
                }
            }
            Dest::StyleSheet => {
                for c in s.chars() {
                    if c == ';' {
                        if let Some(id) = self.style_id.take()
                            && self.styles.len() < 4096
                        {
                            self.styles.push((id, self.style_name.trim().to_owned()));
                        }
                        self.style_name.clear();
                    } else if self.style_name.len() < 128 {
                        self.style_name.push(c);
                    }
                }
            }
            Dest::Annotation => {
                if self.comment.len() < limits::MAX_INFO_CHARS * 4 {
                    self.comment.push_str(s);
                }
            }
            Dest::AnnotationAuthor => {
                if self.author_text.len() < 200 {
                    self.author_text.push_str(s);
                }
            }
            Dest::Skip => {}
        }
    }

    /// Plain text bytes (in the document's code page).
    fn plain(&mut self, bytes: &[u8]) {
        if self.group().dest == Dest::Skip {
            return;
        }
        let skip = self.skip_chars.min(bytes.len());
        self.skip_chars -= skip;
        let text: String = bytes.iter().skip(skip).map(|&b| cp1252(b)).collect();
        if !text.is_empty() {
            self.put_str(&text);
        }
    }

    fn end_paragraph(&mut self) {
        match self.group().dest {
            Dest::Annotation => {
                self.comment.push(' ');
                return;
            }
            Dest::Body => {}
            _ => return,
        }
        let para = std::mem::take(&mut self.para);
        self.para = Paragraph { in_table: para.in_table, style: para.style, outline: para.outline, list: para.list, ..Paragraph::default() };
        let runs = trim_runs(para.runs);
        if para.in_table {
            self.table.get_or_insert_with(TableBuild::default).add_to_cell(runs);
            return;
        }
        self.close_table();
        let heading = para.outline.or_else(|| {
            let id = para.style?;
            self.styles.iter().find(|(i, _)| *i == id).and_then(|(_, n)| heading_from_style(n))
        });
        if let Some(level) = heading {
            self.flow.heading(level, runs);
        } else if para.list {
            self.flow.list_item(para.numbered.unwrap_or(false), runs);
        } else {
            self.flow.paragraph(runs);
        }
    }

    fn end_cell(&mut self) {
        let runs = trim_runs(std::mem::take(&mut self.para.runs));
        let t = self.table.get_or_insert_with(TableBuild::default);
        t.add_to_cell(runs);
        t.end_cell(1);
    }

    fn end_row(&mut self) {
        if let Some(t) = self.table.as_mut() {
            if !t.cell.is_empty() {
                t.end_cell(1);
            }
            t.end_row();
        }
    }

    fn close_table(&mut self) {
        if let Some(mut t) = self.table.take() {
            if !t.cell.is_empty() || !t.row.is_empty() {
                if !t.cell.is_empty() {
                    t.end_cell(1);
                }
                t.end_row();
            }
            if t.truncated {
                self.flow.truncated = true;
            }
            self.flow.table(t.rows);
        }
    }

    fn end_deleted(&mut self) {
        let text = std::mem::take(&mut self.deleted_text);
        if !text.trim().is_empty() && self.changes.items.len() < limits::MAX_INFO_ITEMS {
            self.changes.items.push(TrackedChange { kind: "del", author: "Unknown".into(), text: clip(text.trim(), limits::MAX_INFO_CHARS) });
        }
    }

    /// Called when a group closes: finishes the destination it was.
    fn finish_group(&mut self, ended: Group) {
        let parent = self.group();
        if ended.deleted && !parent.deleted {
            self.end_deleted();
        }
        if ended.dest == parent.dest {
            return;
        }
        match ended.dest {
            Dest::Info(field) => {
                let text = clip(self.info_text.trim(), limits::MAX_INFO_CHARS);
                self.info_text.clear();
                let value = match field {
                    InfoField::Created | InfoField::Revised => {
                        let [y, mo, d, h, mi] = std::mem::take(&mut self.date);
                        ((1000..=9999).contains(&y) && (1..=12).contains(&mo) && (1..=31).contains(&d))
                            .then(|| format!("{y:04}-{mo:02}-{d:02}T{:02}:{:02}:00", h.clamp(0, 23), mi.clamp(0, 59)))
                    }
                    _ => Some(text).filter(|t| !t.is_empty()),
                };
                let slot = match field {
                    InfoField::Title => &mut self.info.title,
                    InfoField::Author => &mut self.info.author,
                    InfoField::Operator => &mut self.info.last_modified_by,
                    InfoField::Created => &mut self.info.created,
                    InfoField::Revised => &mut self.info.modified,
                };
                *slot = value;
            }
            Dest::ListText => {
                let t = std::mem::take(&mut self.list_text);
                let t = t.trim();
                // "1.", "1", "a)", "iv." are numbered; "•", "-", "o" are bullets.
                let marker = t.trim_end_matches(['.', ')']);
                let digits = !marker.is_empty() && marker.chars().all(|c| c.is_ascii_digit());
                let lettered = t.len() > marker.len() && !marker.is_empty() && marker.chars().all(|c| c.is_ascii_alphanumeric());
                let numbered = digits || lettered;
                self.para.list = true;
                self.para.numbered = Some(numbered);
            }
            Dest::AnnotationAuthor => {
                self.comment_author = clip(self.author_text.trim(), 200);
                self.author_text.clear();
            }
            Dest::Annotation => {
                let text = clip(self.comment.trim(), limits::MAX_INFO_CHARS);
                self.comment.clear();
                if !text.is_empty() && self.comments.len() < limits::MAX_INFO_ITEMS {
                    let author = if self.comment_author.is_empty() { "Unknown".to_owned() } else { self.comment_author.clone() };
                    self.comments.push(Comment { author, location: None, text });
                }
            }
            Dest::StyleSheet | Dest::Body | Dest::Skip => {}
        }
    }

    /// A control word at the start of a group may name a destination.
    fn destination(&mut self, word: &str) -> bool {
        let dest = match word {
            w if SKIPPED.contains(&w) => Dest::Skip,
            "stylesheet" => Dest::StyleSheet,
            "title" => Dest::Info(InfoField::Title),
            "author" => Dest::Info(InfoField::Author),
            "operator" => Dest::Info(InfoField::Operator),
            "creatim" => Dest::Info(InfoField::Created),
            "revtim" => Dest::Info(InfoField::Revised),
            "pntext" | "listtext" => Dest::ListText,
            "annotation" => Dest::Annotation,
            "atnauthor" => Dest::AnnotationAuthor,
            // Fields show their result; the instruction is skipped above.
            "field" | "fldrslt" => return true,
            _ => return false,
        };
        // Inside skipped content everything stays skipped, except the fields of \info.
        let parent = self.stack.iter().rev().nth(1).map_or(Dest::Body, |g| g.dest);
        let dest = if parent == Dest::Skip && !matches!(dest, Dest::Info(_)) { Dest::Skip } else { dest };
        self.set(|g| g.dest = dest);
        true
    }

    fn word(&mut self, word: &str, param: Option<i32>) {
        let first = std::mem::take(&mut self.group_start);
        let star = std::mem::take(&mut self.star);
        if first && self.destination(word) {
            return;
        }
        if star {
            // An optional destination this reader doesn't know: skip it, as RTF readers must.
            self.set(|g| g.dest = Dest::Skip);
            return;
        }
        let on = param != Some(0);
        let body = self.in_body();
        match word {
            "par" | "sect" => self.end_paragraph(),
            "pard" if body => {
                self.para.in_table = false;
                self.para.style = None;
                self.para.outline = None;
                self.para.list = false;
            }
            "plain" => self.set(|g| {
                g.bold = false;
                g.italic = false;
                g.hidden = false;
            }),
            "b" => self.set(|g| g.bold = on),
            "i" => self.set(|g| g.italic = on),
            "v" => self.set(|g| g.hidden = on),
            "deleted" => {
                let was = self.group().deleted;
                if on && !was {
                    self.changes.deletions += 1;
                }
                if !on && was {
                    self.end_deleted();
                }
                self.set(|g| g.deleted = on);
            }
            "revised" => {
                if on && !self.group().inserted {
                    self.changes.insertions += 1;
                }
                self.set(|g| g.inserted = on);
            }
            "uc" => {
                let n = usize::try_from(param.unwrap_or(1).clamp(0, 10)).unwrap_or(1);
                self.set(|g| g.uc = n);
            }
            "u" => self.unicode(param.unwrap_or(0)),
            "line" | "lbr" => self.put('\n'),
            "tab" => self.put('\t'),
            "emdash" => self.put('—'),
            "endash" => self.put('–'),
            "bullet" => self.put('•'),
            "lquote" => self.put('‘'),
            "rquote" => self.put('’'),
            "ldblquote" => self.put('“'),
            "rdblquote" => self.put('”'),
            "emspace" | "enspace" | "qmspace" => self.put(' '),
            "intbl" if body => self.para.in_table = true,
            "trowd" if body => {
                self.table.get_or_insert_with(TableBuild::default);
            }
            "cell" if body => self.end_cell(),
            "row" if body => self.end_row(),
            "nestcell" => self.put(' '),
            "nestrow" => self.put('\n'),
            "s" => {
                if self.group().dest == Dest::StyleSheet {
                    self.style_id = param;
                } else if body {
                    self.para.style = param;
                }
            }
            "cs" | "ds" | "ts" if self.group().dest == Dest::StyleSheet => self.style_id = None,
            "outlinelevel" if body => {
                self.para.outline = param.filter(|l| (0..=5).contains(l)).and_then(|l| u8::try_from(l + 1).ok());
            }
            "ls" | "pnlvlblt" | "pnlvlbody" if body => self.para.list = true,
            "yr" | "mo" | "dy" | "hr" | "min" => {
                if matches!(self.group().dest, Dest::Info(InfoField::Created | InfoField::Revised)) {
                    let i = ["yr", "mo", "dy", "hr", "min"].iter().position(|w| *w == word).unwrap_or(0);
                    if let Some(slot) = self.date.get_mut(i) {
                        *slot = param.unwrap_or(0);
                    }
                }
            }
            _ => {}
        }
    }

    fn unicode(&mut self, n: i32) {
        let n = u32::try_from(if n < 0 { n + 65_536 } else { n }).unwrap_or(0xFFFD);
        let c = match n {
            0xD800..=0xDBFF => {
                self.high_surrogate = Some(n);
                None
            }
            0xDC00..=0xDFFF => self.high_surrogate.take().and_then(|h| char::from_u32(0x10000 + ((h - 0xD800) << 10) + (n - 0xDC00))),
            _ => char::from_u32(n),
        };
        self.skip_chars = 0;
        if let Some(c) = c {
            self.put(c);
        }
        self.skip_chars = self.group().uc;
    }

    fn control(&mut self) {
        let data = self.data;
        let next = data.get(self.pos + 1).copied();
        match next {
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.pos + 1;
                let mut end = start;
                while data.get(end).is_some_and(u8::is_ascii_alphabetic) {
                    end += 1;
                }
                let word = data.get(start..end.min(start + MAX_WORD)).and_then(|w| std::str::from_utf8(w).ok()).unwrap_or("");
                let mut p = end;
                let negative = data.get(p) == Some(&b'-');
                let digits_at = if negative { p + 1 } else { p };
                let mut q = digits_at;
                while q - digits_at < MAX_PARAM_DIGITS && data.get(q).is_some_and(u8::is_ascii_digit) {
                    q += 1;
                }
                let param = if q > digits_at {
                    p = q;
                    let v = data.get(digits_at..q).and_then(|d| std::str::from_utf8(d).ok()).and_then(|d| d.parse::<i64>().ok()).unwrap_or(0);
                    let v = if negative { -v } else { v };
                    Some(i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0))
                } else {
                    None
                };
                if data.get(p) == Some(&b' ') {
                    p += 1;
                }
                self.pos = p;
                if word == "bin" {
                    // Raw bytes follow; never read as RTF. A length past the end stops the file there.
                    let n = usize::try_from(param.unwrap_or(0).max(0)).unwrap_or(0);
                    self.pos = self.pos.saturating_add(n).min(data.len());
                    self.group_start = false;
                    return;
                }
                self.word(word, param);
            }
            Some(b'\'') => {
                let hex = data.get(self.pos + 2..self.pos + 4).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                self.pos = (self.pos + 4).min(data.len());
                self.group_start = false;
                if let Some(b) = hex
                    && self.group().dest != Dest::Skip
                {
                    self.put(cp1252(b));
                }
            }
            Some(b'*') => {
                self.star = true;
                self.pos += 2;
            }
            Some(c @ (b'{' | b'}' | b'\\')) => {
                self.pos += 2;
                self.group_start = false;
                self.put(char::from(c));
            }
            Some(b'~') => {
                self.pos += 2;
                self.put('\u{a0}');
            }
            Some(b'_') => {
                self.pos += 2;
                self.put('\u{2011}');
            }
            Some(b'\n' | b'\r') => {
                self.pos += 2;
                self.end_paragraph();
            }
            Some(_) => {
                // \- (optional hyphen), \| and the like show nothing.
                self.pos += 2;
                self.skip_chars = self.skip_chars.saturating_sub(1);
            }
            None => self.pos += 1,
        }
    }

    fn run(&mut self, budget: &Budget) -> Result<()> {
        let mut ticker = Ticker::new(budget, 8192);
        let data = self.data;
        while let Some(&b) = data.get(self.pos) {
            ticker.tick()?;
            match b {
                b'{' => {
                    if self.stack.len() >= limits::MAX_RTF_DEPTH {
                        return Err(DocError::Corrupt("rtf nested too deeply"));
                    }
                    self.stack.push(self.group());
                    self.group_start = true;
                    self.skip_chars = 0;
                    self.pos += 1;
                }
                b'}' => {
                    self.pos += 1;
                    self.skip_chars = 0;
                    self.star = false;
                    self.group_start = false;
                    let Some(ended) = self.stack.pop() else { break };
                    self.finish_group(ended);
                    if self.stack.is_empty() {
                        break;
                    }
                }
                b'\\' => self.control(),
                b'\r' | b'\n' => self.pos += 1,
                _ => {
                    let start = self.pos;
                    while data.get(self.pos).is_some_and(|c| !matches!(c, b'{' | b'}' | b'\\' | b'\r' | b'\n')) {
                        self.pos += 1;
                    }
                    self.group_start = false;
                    self.star = false;
                    self.plain(data.get(start..self.pos).unwrap_or_default());
                }
            }
            if self.flow.truncated {
                break;
            }
        }
        if !self.para.runs.is_empty() {
            self.stack.truncate(1);
            if self.stack.is_empty() {
                self.stack.push(DOCUMENT);
            }
            self.set(|g| g.dest = Dest::Body);
            self.end_paragraph();
        }
        self.close_table();
        Ok(())
    }
}

pub fn read<R: Read>(input: R, budget: &Budget) -> Result<RtfOut> {
    let mut data = Vec::new();
    input.take(limits::MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limits::MAX_FILE_BYTES {
        return Err(DocError::TooLarge("rtf"));
    }
    if !data.starts_with(b"{\\rtf") {
        return Err(DocError::Corrupt("rtf header"));
    }
    let mut p = Parser {
        data: &data,
        pos: 0,
        stack: Vec::new(),
        group_start: false,
        star: false,
        flow: Flow::new(),
        para: Paragraph::default(),
        table: None,
        skip_chars: 0,
        high_surrogate: None,
        styles: Vec::new(),
        style_id: None,
        style_name: String::new(),
        list_text: String::new(),
        info: DocInfo::default(),
        info_text: String::new(),
        date: [0; 5],
        comment: String::new(),
        comment_author: String::new(),
        author_text: String::new(),
        comments: Vec::new(),
        changes: TrackedChanges::default(),
        deleted_text: String::new(),
    };
    p.run(budget)?;
    let mut info = p.info;
    info.comments = p.comments;
    if p.changes.insertions + p.changes.deletions > 0 {
        info.tracked_changes = Some(p.changes);
    }
    Ok(RtfOut { document: p.flow.into_document(), info })
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::model::{Block, Run};

    fn open(rtf: &str) -> RtfOut {
        let budget = Budget::new(std::time::Duration::from_secs(5));
        read(rtf.as_bytes(), &budget).unwrap_or_else(|e| unreachable!("{e}"))
    }

    fn blocks(out: &RtfOut) -> &Vec<Block> {
        match &out.document {
            Document::Flow { blocks, .. } => blocks,
            _ => unreachable!(),
        }
    }

    fn text(runs: &[Run]) -> String {
        runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn paragraphs_styles_unicode_and_skipped_parts() {
        let out = open(concat!(
            r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Calibri;}}{\colortbl;\red0\green0\blue0;}",
            r"{\stylesheet{\s0 Normal;}{\s1 heading 1;}}",
            r"{\info{\title Quarterly}{\author A. Rahman}{\creatim\yr2026\mo1\dy4\hr9\min12}}",
            r"{\header \pard Header text\par}",
            r"\pard\s1 Results\par",
            r"\pard Plain \b bold\b0  and {\i italic} caf\'e9 \u8212\'97 done.{\v hidden}\par",
            r"{\*\unknowndest secret}{\pict\pngblip 89504e47}",
            r"\pard\outlinelevel1 Next steps\par",
            r"}"
        ));
        let b = blocks(&out);
        assert!(matches!(&b[0], Block::Heading { level: 1, runs } if text(runs) == "Results"));
        let Block::Paragraph { runs } = &b[1] else { unreachable!("{:?}", b[1]) };
        assert_eq!(text(runs), "Plain bold and italic café — done.");
        assert!(runs.iter().any(|r| r.bold && r.text == "bold"));
        assert!(runs.iter().any(|r| r.italic && r.text == "italic"));
        assert!(matches!(&b[2], Block::Heading { level: 2, runs } if text(runs) == "Next steps"));
        assert_eq!(b.len(), 3, "{b:?}");
        assert_eq!(out.info.title.as_deref(), Some("Quarterly"));
        assert_eq!(out.info.author.as_deref(), Some("A. Rahman"));
        assert_eq!(out.info.created.as_deref(), Some("2026-01-04T09:12:00"));
    }

    #[test]
    fn lists_tables_comments_and_deletions() {
        let out = open(concat!(
            r"{\rtf1\ansi",
            r"{\listtext\pard\plain \'b7\tab}\pard\ls1 One\par",
            r"{\listtext\pard\plain \'b7\tab}\pard\ls1 Two\par",
            r"{\listtext\pard\plain 1.\tab}\pard\ls2 First\par",
            r"\pard\trowd\cellx1000\cellx2000\pard\intbl A\cell B\cell\row",
            r"\pard\intbl 1\cell 2\cell\row",
            r"\pard After{\deleted gone} the table{\*\atnauthor S. Tan}{\*\annotation Check this}\par}"
        ));
        let b = blocks(&out);
        assert!(matches!(&b[0], Block::List { ordered: false, items } if items.len() == 2));
        assert!(matches!(&b[1], Block::List { ordered: true, items } if items.len() == 1));
        let Block::Table { rows, .. } = &b[2] else { unreachable!("{:?}", b[2]) };
        assert_eq!(rows.len(), 2);
        assert_eq!(text(&rows[1][1]), "2");
        assert!(matches!(&b[3], Block::Paragraph { runs } if text(runs) == "After the table"));
        assert_eq!(out.info.comments.len(), 1);
        assert_eq!(out.info.comments[0].author, "S. Tan");
        let tc = out.info.tracked_changes.as_ref().unwrap_or_else(|| unreachable!());
        assert_eq!(tc.deletions, 1);
        assert_eq!(tc.items[0].text, "gone");
    }

    #[test]
    fn hostile_rtf() {
        let budget = Budget::new(std::time::Duration::from_secs(5));
        let deep = format!("{{\\rtf1 {}x{}}}", "{".repeat(100_000), "}".repeat(100_000));
        assert!(matches!(read(deep.as_bytes(), &budget), Err(DocError::Corrupt(_))));
        // \bin claiming more bytes than the file has.
        assert!(read(&b"{\\rtf1 a\\bin999999999 b}"[..], &budget).is_ok());
        // Unclosed groups and a cut-off escape still give what was read.
        let out = read(&b"{\\rtf1 {\\b kept\\'9"[..], &budget).unwrap_or_else(|_| unreachable!());
        assert!(matches!(&blocks(&out)[0], Block::Paragraph { runs } if text(runs) == "kept"));
    }
}
