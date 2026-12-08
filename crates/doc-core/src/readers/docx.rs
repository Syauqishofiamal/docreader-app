//! Word (.docx): word/document.xml to blocks, plus comments, tracked changes
//! and properties for "About this file". Macros and embedded objects are ignored.

use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};

use zip::ZipArchive;

use crate::budget::Budget;
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{
    Block, CellLayout, Comment, DocInfo, Document, Run, TrackedChange, TrackedChanges, clip, push_run, runs_are_blank,
};
use crate::xml::{Ev, XmlReader, attr, props};
use crate::readers::flow::{MAX_TABLE_COLS, MAX_TABLE_ROWS, typed_marker};
use crate::zipguard::{map_zip_err, percent_decode, read_entry, resolve_target};

const SMALL_PART: u64 = 32 * 1024 * 1024;

pub struct DocxOutput {
    pub document: Document,
    pub info: DocInfo,
}

pub fn read<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<DocxOutput> {
    let numbering = match read_entry(zip, "word/numbering.xml", SMALL_PART)? {
        Some(x) => read_numbering(&x, budget)?,
        None => Numbering::default(),
    };
    let mut info = DocInfo::default();
    if let Some(x) = read_entry(zip, "docProps/core.xml", 1024 * 1024)? {
        props::read_core(&x, &mut info, budget)?;
    }
    if let Some(x) = read_entry(zip, "docProps/app.xml", 1024 * 1024)? {
        props::read_core(&x, &mut info, budget)?;
    }
    if let Some(x) = read_entry(zip, "word/comments.xml", SMALL_PART)? {
        info.comments = read_comments(&x, budget)?;
    }

    let rels = match read_entry(zip, "word/_rels/document.xml.rels", SMALL_PART)? {
        Some(x) => read_rels(&x, budget)?,
        None => HashMap::new(),
    };

    let entry = zip.by_name("word/document.xml").map_err(map_zip_err)?;
    let mut body = Body::new(numbering);
    body.rels = rels;
    body.parse(XmlReader::new(BufReader::new(entry), budget))?;
    if body.changes.insertions + body.changes.deletions > 0 {
        info.tracked_changes = Some(body.changes);
    }
    Ok(DocxOutput { document: Document::Flow { blocks: body.blocks, truncated: body.truncated }, info })
}

/// Picture relationships: id -> zip path (inside the package only; external links are never followed).
fn read_rels(xml: &[u8], budget: &Budget) -> Result<HashMap<String, String>> {
    let mut r = XmlReader::new(xml, budget);
    let mut out = HashMap::new();
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "Relationship" => {
                if attr(&attrs, "TargetMode") == Some("External") || !attr(&attrs, "Type").is_some_and(|t| t.ends_with("/image")) {
                    continue;
                }
                if let (Some(id), Some(target)) = (attr(&attrs, "Id"), attr(&attrs, "Target"))
                    && let Some(path) = resolve_target("word/document.xml", &percent_decode(target))
                    && out.len() < limits::MAX_ZIP_ENTRIES
                {
                    out.insert(id.to_owned(), path);
                }
            }
            Ev::Eof => return Ok(out),
            _ => {}
        }
    }
}

/// A picture in the text: relationship id, width and height in points, description.
type Pic = (String, Option<f32>, Option<f32>, Option<String>);

/// A picture in a drawing (w:drawing) or legacy shape (w:pict).
fn read_drawing(r: &mut XmlReader<'_, impl std::io::BufRead>) -> Result<Option<Pic>> {
    let (mut embed, mut size, mut alt) = (None, None, None);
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
            Ev::Eof => return Err(DocError::Corrupt("docx drawing")),
        };
        if start {
            level += 1;
        }
        match name.as_str() {
            "extent" if size.is_none() => {
                let emu = |n| attr(&attrs, n).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
                size = Some((emu("cx").map(|v| (v / 12_700.0) as f32), emu("cy").map(|v| (v / 12_700.0) as f32)));
            }
            "docPr" if alt.is_none() => {
                alt = attr(&attrs, "descr").or_else(|| attr(&attrs, "title")).map(str::trim).filter(|d| !d.is_empty()).map(|d| clip(d, 300));
            }
            "blip" if embed.is_none() => embed = attr(&attrs, "r:embed").or_else(|| attr(&attrs, "embed")).map(str::to_owned),
            "imagedata" if embed.is_none() => embed = attr(&attrs, "r:id").or_else(|| attr(&attrs, "id")).map(str::to_owned),
            _ => {}
        }
    }
    let (w, h) = size.unwrap_or((None, None));
    Ok(embed.map(|e| (e, w, h, alt)))
}

/// Word list levels (ilvl 0 to 8).
const LEVELS: usize = 9;

/// One level of a Word list: its number format ("decimal", "lowerRoman",
/// "bullet"...), how the number is written ("%1.") and where it starts.
#[derive(Clone, Default)]
struct Level {
    fmt: Option<String>,
    text: String,
    start: Option<u32>,
}

/// word/numbering.xml: the lists (numId), each pointing at a list definition
/// (abstractNumId) and maybe restarting some of its levels.
#[derive(Default)]
struct Numbering {
    abstracts: HashMap<String, Vec<Level>>,
    nums: HashMap<String, (String, HashMap<usize, u32>)>,
}

impl Numbering {
    fn levels(&self, num: &str) -> Option<(&[Level], &HashMap<usize, u32>)> {
        let (abs, overrides) = self.nums.get(num)?;
        Some((self.abstracts.get(abs)?.as_slice(), overrides))
    }

    /// Bullet lists are unordered; everything else is numbered.
    fn ordered(&self, num: &str) -> bool {
        self.levels(num)
            .and_then(|(levels, _)| levels.first())
            .and_then(|l| l.fmt.as_deref())
            .is_some_and(|f| f != "bullet" && f != "none")
    }
}

fn read_numbering(xml: &[u8], budget: &Budget) -> Result<Numbering> {
    let mut r = XmlReader::new(xml, budget);
    let mut out = Numbering::default();
    let mut cur_abstract: Option<String> = None;
    let mut cur_num: Option<String> = None;
    let mut cur_level: Option<usize> = None;
    let mut cur_override: Option<usize> = None;
    let level_of = |attrs: &[(String, String)]| attr(attrs, "ilvl").and_then(|v| v.parse::<usize>().ok()).filter(|l| *l < LEVELS);
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } => match name.as_str() {
                "abstractNum" => {
                    cur_abstract = attr(&attrs, "abstractNumId").map(str::to_owned);
                    if let Some(a) = &cur_abstract {
                        out.abstracts.insert(a.clone(), vec![Level::default(); LEVELS]);
                    }
                }
                // A level inside a list (w:num) restates the definition: its start is enough.
                "lvl" if cur_num.is_none() => cur_level = level_of(&attrs),
                "start" | "numFmt" | "lvlText" => {
                    let level = cur_abstract
                        .as_ref()
                        .zip(cur_level)
                        .and_then(|(a, l)| out.abstracts.get_mut(a).and_then(|levels| levels.get_mut(l)));
                    if let (Some(level), Some(v)) = (level, attr(&attrs, "val")) {
                        match name.as_str() {
                            "start" => level.start = v.parse().ok(),
                            "numFmt" => level.fmt = Some(v.to_owned()),
                            _ => level.text = clip(v, 40),
                        }
                    }
                }
                "num" => cur_num = attr(&attrs, "numId").map(str::to_owned),
                "abstractNumId" => {
                    if let (Some(n), Some(a)) = (&cur_num, attr(&attrs, "val")) {
                        out.nums.entry(n.clone()).or_default().0 = a.to_owned();
                    }
                }
                "lvlOverride" => cur_override = level_of(&attrs),
                "startOverride" => {
                    if let (Some(n), Some(l), Some(v)) = (&cur_num, cur_override, attr(&attrs, "val").and_then(|v| v.parse().ok())) {
                        out.nums.entry(n.clone()).or_default().1.insert(l, v);
                    }
                }
                _ => {}
            },
            Ev::End { name } => match name.as_str() {
                "abstractNum" => cur_abstract = None,
                "num" => cur_num = None,
                "lvl" => cur_level = None,
                "lvlOverride" => cur_override = None,
                _ => {}
            },
            Ev::Eof => break,
            _ => {}
        }
        if out.nums.len() + out.abstracts.len() > 10_000 {
            break;
        }
    }
    Ok(out)
}

/// A list number written the way the level says: 3 as "3", "c", "C", "iii" or "III".
fn format_number(n: u32, fmt: Option<&str>) -> String {
    const ROMAN: [(u32, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    match fmt {
        Some(f @ ("lowerLetter" | "upperLetter")) if (1..=780).contains(&n) => {
            // Word goes A..Z, then AA, BB...
            let letter = char::from(b'A' + ((n - 1) % 26) as u8);
            let s: String = std::iter::repeat_n(letter, ((n - 1) / 26 + 1) as usize).collect();
            if f == "lowerLetter" { s.to_lowercase() } else { s }
        }
        Some(f @ ("lowerRoman" | "upperRoman")) if (1..4000).contains(&n) => {
            let (mut left, mut s) = (n, String::new());
            for (value, digits) in ROMAN {
                while left >= value {
                    s.push_str(digits);
                    left -= value;
                }
            }
            if f == "lowerRoman" { s.to_lowercase() } else { s }
        }
        Some("decimalZero") => format!("{n:02}"),
        _ => n.to_string(),
    }
}

fn read_comments(xml: &[u8], budget: &Budget) -> Result<Vec<Comment>> {
    let mut r = XmlReader::new(xml, budget);
    let mut out = Vec::new();
    let mut current: Option<(String, String)> = None;
    let mut in_t = false;
    loop {
        match r.next()? {
            Ev::Start { name, attrs } if name == "comment" => {
                current = Some((attr(&attrs, "author").unwrap_or("Unknown").to_owned(), String::new()));
            }
            Ev::Start { name, .. } if name == "t" => in_t = true,
            Ev::End { name } if name == "t" => in_t = false,
            Ev::End { name } if name == "p" => {
                if let Some((_, text)) = current.as_mut()
                    && !text.is_empty()
                {
                    text.push(' ');
                }
            }
            Ev::Text(t) if in_t => {
                if let Some((_, text)) = current.as_mut()
                    && text.len() < limits::MAX_INFO_CHARS * 4
                {
                    text.push_str(&t);
                }
            }
            Ev::End { name } if name == "comment" => {
                if let Some((author, text)) = current.take()
                    && out.len() < limits::MAX_INFO_ITEMS
                {
                    out.push(Comment {
                        author: clip(&author, 200),
                        location: None,
                        text: clip(text.trim(), limits::MAX_INFO_CHARS),
                    });
                }
            }
            Ev::Eof => return Ok(out),
            _ => {}
        }
    }
}

#[derive(Default)]
struct TableBuild {
    rows: Vec<Vec<Vec<Run>>>,
    row: Vec<Vec<Run>>,
    cell: Vec<Run>,
    /// Column widths from w:tblGrid, in twips.
    grid: Vec<f32>,
    /// Layout of each kept cell, in the same order as `rows`.
    layout: Vec<Vec<CellLayout>>,
    row_layout: Vec<CellLayout>,
    cell_layout: CellLayout,
    /// The open cell's vertical merge: Some(true) starts one, Some(false) continues it.
    cell_merge: Option<bool>,
    /// Whether the open cell's alignment came from its first paragraph yet.
    cell_aligned: bool,
    /// Grid column where the next cell of the row starts.
    col: u16,
    /// Merges still open, by grid column: where their first cell is (row, cell).
    open: HashMap<u16, (usize, usize)>,
    truncated: bool,
}

impl TableBuild {
    fn start_cell(&mut self) {
        self.cell.clear();
        self.cell_layout = CellLayout::default();
        self.cell_merge = None;
        self.cell_aligned = false;
    }

    fn end_cell(&mut self) {
        let cell = std::mem::take(&mut self.cell);
        let layout = std::mem::take(&mut self.cell_layout);
        let merge = self.cell_merge.take();
        let col = self.col;
        let span = layout.colspan.max(1);
        self.col = self.col.saturating_add(span);
        // A cell continuing a vertical merge adds a row to the cell it continues.
        if merge == Some(false)
            && let Some(&(r, c)) = self.open.get(&col)
            && let Some(first) = self.layout.get_mut(r).and_then(|row| row.get_mut(c))
        {
            first.rowspan = first.rowspan.saturating_add(1);
            if !runs_are_blank(&cell)
                && let Some(text) = self.rows.get_mut(r).and_then(|row| row.get_mut(c))
            {
                push_run(text, "\n", false, false);
                text.extend(cell);
            }
            return;
        }
        if self.row.len() >= MAX_TABLE_COLS {
            self.truncated = true;
            return;
        }
        for c in col..col.saturating_add(span) {
            self.open.remove(&c);
        }
        if merge == Some(true) {
            self.open.insert(col, (self.rows.len(), self.row.len()));
        }
        self.row.push(cell);
        self.row_layout.push(layout);
    }

    fn end_row(&mut self) {
        let row = std::mem::take(&mut self.row);
        let layout = std::mem::take(&mut self.row_layout);
        if self.rows.len() >= MAX_TABLE_ROWS {
            self.truncated = true;
            return;
        }
        self.rows.push(row);
        self.layout.push(layout);
    }

    fn finish(self) -> (Block, bool) {
        let total: f32 = self.grid.iter().sum();
        let widths = if total > 0.0 && self.grid.iter().all(|w| w.is_finite() && *w > 0.0) {
            self.grid.iter().map(|w| w / total).collect()
        } else {
            Vec::new()
        };
        let plain = self.layout.iter().flatten().all(|l| *l == CellLayout::default());
        let cells = if plain { Vec::new() } else { self.layout };
        (Block::Table { rows: self.rows, widths, cells }, self.truncated)
    }
}

struct Body {
    numbering: Numbering,
    /// Where each list (numId) has counted to, by level.
    counters: HashMap<String, [Option<u32>; LEVELS]>,
    blocks: Vec<Block>,
    truncated: bool,
    kept: usize,
    // paragraph state
    runs: Vec<Run>,
    heading: Option<u8>,
    num_id: Option<String>,
    ilvl: usize,
    /// The paragraph's alignment (w:jc): "", "center" or "right".
    p_align: &'static str,
    in_par_props: bool,
    in_cell_props: bool,
    in_run: bool,
    in_run_props: bool,
    bold: bool,
    italic: bool,
    in_text: bool,
    in_del_text: bool,
    // tracked changes
    changes: TrackedChanges,
    change: Option<(&'static str, String, String)>,
    tables: Vec<TableBuild>,
    rels: HashMap<String, String>,
    /// Pictures in the open paragraph, shown after its text.
    pictures: Vec<Pic>,
}

impl Body {
    fn new(numbering: Numbering) -> Self {
        Body {
            numbering,
            counters: HashMap::new(),
            blocks: Vec::new(),
            truncated: false,
            kept: 0,
            runs: Vec::new(),
            heading: None,
            num_id: None,
            ilvl: 0,
            p_align: "",
            in_par_props: false,
            in_cell_props: false,
            in_run: false,
            in_run_props: false,
            bold: false,
            italic: false,
            in_text: false,
            in_del_text: false,
            changes: TrackedChanges::default(),
            change: None,
            tables: Vec::new(),
            rels: HashMap::new(),
            pictures: Vec::new(),
        }
    }

    fn on_off(attrs: &[(String, String)]) -> bool {
        !matches!(attr(attrs, "val"), Some("0" | "false" | "off" | "none"))
    }

    fn text(&mut self, t: &str) {
        if self.kept >= limits::MAX_FLOW_TEXT_BYTES {
            self.truncated = true;
            return;
        }
        self.kept += t.len();
        push_run(&mut self.runs, t, self.bold, self.italic);
        if let Some((_, _, text)) = self.change.as_mut()
            && text.len() < limits::MAX_INFO_CHARS * 4
        {
            text.push_str(t);
        }
    }

    fn end_paragraph(&mut self) {
        let pictures = std::mem::take(&mut self.pictures);
        self.end_paragraph_text();
        // Pictures in table cells are left out: cells hold text only.
        if !self.tables.is_empty() {
            return;
        }
        for (embed, w, h, alt) in pictures {
            let Some(media) = self.rels.get(&embed).cloned() else { continue };
            if self.blocks.len() >= limits::MAX_BLOCKS {
                self.truncated = true;
                return;
            }
            self.blocks.push(Block::Picture { media, alt, width: w, height: h });
        }
    }

    /// Counts a numbered paragraph in its list and returns its number as the
    /// list writes it ("3.", "iii)", "•").
    fn list_number(&mut self, num: &str) -> Option<String> {
        let (levels, overrides) = self.numbering.levels(num)?;
        let start = |l: usize| overrides.get(&l).copied().or_else(|| levels.get(l).and_then(|v| v.start)).unwrap_or(1);
        let level = levels.get(self.ilvl)?;
        let counts = self.counters.entry(num.to_owned()).or_insert([None; LEVELS]);
        for (l, count) in counts.iter_mut().enumerate().skip(self.ilvl) {
            *count = if l == self.ilvl { Some(count.map_or(start(l), |c| c.saturating_add(1))) } else { None };
        }
        match level.fmt.as_deref() {
            Some("bullet") => return Some("•".to_owned()),
            Some("none") => return None,
            _ => {}
        }
        let mut out = String::new();
        let mut chars = level.text.chars().peekable();
        while let Some(c) = chars.next() {
            match (c, chars.peek().and_then(|d| d.to_digit(10))) {
                ('%', Some(d @ 1..=9)) => {
                    chars.next();
                    let l = d as usize - 1;
                    let n = counts.get(l).copied().flatten().unwrap_or_else(|| start(l));
                    out.push_str(&format_number(n, levels.get(l).and_then(|v| v.fmt.as_deref())));
                }
                _ => out.push(c),
            }
        }
        Some(out).filter(|s| !s.trim().is_empty())
    }

    fn end_paragraph_text(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        // Every numbered paragraph counts, so numbers in tables follow on from the text.
        let number = match self.num_id.clone().filter(|id| id != "0") {
            Some(id) => self.list_number(&id),
            None => None,
        };
        if let Some(t) = self.tables.last_mut() {
            // In a table cell the number is written out, as Word shows it.
            let mut runs = runs;
            if let Some(n) = number {
                if runs_are_blank(&runs) {
                    runs.clear();
                }
                // A no-break space keeps the number with the first word.
                let sep = if runs.is_empty() { "" } else { "\u{a0}" };
                runs.insert(0, Run { text: n + sep, bold: false, italic: false });
            }
            if !t.cell_aligned && !runs_are_blank(&runs) {
                t.cell_layout.align = self.p_align;
                t.cell_aligned = true;
            }
            if !t.cell.is_empty() && !runs.is_empty() {
                push_run(&mut t.cell, "\n", false, false);
            }
            t.cell.extend(runs);
            return;
        }
        if runs_are_blank(&runs) {
            return;
        }
        if self.blocks.len() >= limits::MAX_BLOCKS {
            self.truncated = true;
            return;
        }
        if let Some(level) = self.heading {
            self.blocks.push(Block::Heading { level, runs });
            return;
        }
        // A real Word list, or a paragraph that starts with a typed bullet or number and a tab.
        let mut runs = runs;
        let ordered = match self.num_id.as_deref().filter(|id| *id != "0") {
            Some(id) => Some(self.numbering.ordered(id)),
            None => typed_marker(&mut runs),
        };
        if let Some(ordered) = ordered {
            if let Some(Block::List { ordered: o, items }) = self.blocks.last_mut()
                && *o == ordered
            {
                items.push(runs);
                return;
            }
            self.blocks.push(Block::List { ordered, items: vec![runs] });
            return;
        }
        self.blocks.push(Block::Paragraph { runs });
    }

    /// Paragraph and run properties; Word writes these as empty or full elements.
    fn property(&mut self, name: &str, attrs: &[(String, String)]) -> bool {
        match name {
            "pStyle" => self.heading = attr(attrs, "val").and_then(Self::heading_level),
            "numId" => self.num_id = attr(attrs, "val").map(str::to_owned),
            "ilvl" => self.ilvl = attr(attrs, "val").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(LEVELS - 1),
            "jc" if self.in_par_props => {
                self.p_align = match attr(attrs, "val") {
                    Some("center") => "center",
                    Some("right" | "end") => "right",
                    _ => "",
                }
            }
            "gridCol" => {
                if let Some(t) = self.tables.last_mut()
                    && t.grid.len() < MAX_TABLE_COLS
                {
                    t.grid.push(attr(attrs, "w").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0));
                }
            }
            "gridSpan" | "vMerge" | "vAlign" | "shd" if self.in_cell_props => {
                let Some(t) = self.tables.last_mut() else { return true };
                let val = attr(attrs, "val");
                match name {
                    "gridSpan" => {
                        t.cell_layout.colspan = val.and_then(|v| v.parse::<u16>().ok()).unwrap_or(1).clamp(1, MAX_TABLE_COLS as u16);
                    }
                    "vMerge" => t.cell_merge = Some(val == Some("restart")),
                    "vAlign" => {
                        t.cell_layout.valign = match val {
                            Some("center") => "center",
                            Some("bottom") => "bottom",
                            _ => "",
                        }
                    }
                    _ => {
                        t.cell_layout.fill = attr(attrs, "fill")
                            .filter(|f| f.len() == 6 && f.chars().all(|c| c.is_ascii_hexdigit()))
                            .map(|f| format!("#{}", f.to_ascii_lowercase()));
                    }
                }
            }
            "b" if self.in_run_props => self.bold = Self::on_off(attrs),
            "i" if self.in_run_props => self.italic = Self::on_off(attrs),
            _ => return false,
        }
        true
    }

    fn heading_level(style: &str) -> Option<u8> {
        let s: String = style.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
        if s == "title" {
            return Some(1);
        }
        if s == "subtitle" {
            return Some(2);
        }
        let n = s.strip_prefix("heading")?.parse::<u8>().ok()?;
        (1..=6).contains(&n).then_some(n)
    }

    fn parse<R: std::io::BufRead>(&mut self, mut r: XmlReader<'_, R>) -> Result<()> {
        loop {
            match r.next()? {
                Ev::Start { name, attrs } if self.property(&name, &attrs) => {}
                Ev::Start { name, attrs } => match name.as_str() {
                    // Pictures are kept; their text boxes, embedded objects and
                    // alternate-content fallbacks are skipped (they would duplicate or nest text).
                    "drawing" | "pict" => {
                        if let Some(p) = read_drawing(&mut r)?
                            && self.pictures.len() < 64
                        {
                            self.pictures.push(p);
                        }
                    }
                    "object" | "Fallback" | "footnoteReference" | "instrText" => r.skip_element()?,
                    // Earlier versions of a table's layout (kept for tracked changes).
                    "tblGridChange" | "tblPrChange" | "trPrChange" | "tcPrChange" => r.skip_element()?,
                    "p" => {
                        self.runs.clear();
                        self.pictures.clear();
                        self.heading = None;
                        self.num_id = None;
                        self.ilvl = 0;
                        self.p_align = "";
                    }
                    "pPr" => self.in_par_props = true,
                    "tcPr" => self.in_cell_props = true,
                    "r" => {
                        self.in_run = true;
                        self.bold = false;
                        self.italic = false;
                    }
                    "rPr" if self.in_run => self.in_run_props = true,
                    "t" => self.in_text = true,
                    "delText" => self.in_del_text = true,
                    "ins" | "del" => {
                        let kind = if name == "ins" { "ins" } else { "del" };
                        let author = clip(attr(&attrs, "author").unwrap_or("Unknown"), 200);
                        self.change = Some((kind, author, String::new()));
                    }
                    "tbl" => self.tables.push(TableBuild::default()),
                    "tr" => {
                        if let Some(t) = self.tables.last_mut() {
                            t.row.clear();
                            t.row_layout.clear();
                            t.col = 0;
                        }
                    }
                    "tc" => {
                        if let Some(t) = self.tables.last_mut() {
                            t.start_cell();
                        }
                    }
                    _ => {}
                },
                Ev::Empty { name, attrs } if self.property(&name, &attrs) => {}
                Ev::Empty { name, .. } => match name.as_str() {
                    "tab" if self.in_run => self.text("\t"),
                    "br" | "cr" if self.in_run => self.text("\n"),
                    _ => {}
                },
                Ev::Text(t) => {
                    if self.in_text {
                        self.text(&t);
                    } else if self.in_del_text
                        && let Some((_, _, text)) = self.change.as_mut()
                        && text.len() < limits::MAX_INFO_CHARS * 4
                    {
                        // Removed words: shown only in "About this file", not in the page.
                        text.push_str(&t);
                    }
                }
                Ev::End { name } => match name.as_str() {
                    "t" => self.in_text = false,
                    "delText" => self.in_del_text = false,
                    "rPr" => self.in_run_props = false,
                    "pPr" => self.in_par_props = false,
                    "tcPr" => self.in_cell_props = false,
                    "r" => {
                        self.in_run = false;
                        self.bold = false;
                        self.italic = false;
                    }
                    "p" => self.end_paragraph(),
                    "ins" | "del" => {
                        if let Some((kind, author, text)) = self.change.take() {
                            if kind == "ins" {
                                self.changes.insertions += 1;
                            } else {
                                self.changes.deletions += 1;
                            }
                            if !text.trim().is_empty() && self.changes.items.len() < limits::MAX_INFO_ITEMS {
                                self.changes.items.push(TrackedChange {
                                    kind,
                                    author,
                                    text: clip(text.trim(), limits::MAX_INFO_CHARS),
                                });
                            }
                        }
                    }
                    "tc" => {
                        if let Some(t) = self.tables.last_mut() {
                            t.end_cell();
                        }
                    }
                    "tr" => {
                        if let Some(t) = self.tables.last_mut() {
                            t.end_row();
                        }
                    }
                    "tbl" => {
                        if let Some(done) = self.tables.pop() {
                            match self.tables.last_mut() {
                                // A table inside a table cell becomes text in that cell.
                                Some(outer) => {
                                    for row in done.rows {
                                        for cell in row {
                                            push_run(&mut outer.cell, " ", false, false);
                                            outer.cell.extend(cell);
                                        }
                                    }
                                }
                                None => {
                                    if self.blocks.len() < limits::MAX_BLOCKS {
                                        let (table, cut) = done.finish();
                                        self.blocks.push(table);
                                        self.truncated |= cut;
                                    } else {
                                        self.truncated = true;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                },
                Ev::Eof => break,
            }
        }
        if !self.tables.is_empty() {
            return Err(DocError::Corrupt("docx table not closed"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn list_numbers_are_written_like_word() {
        assert_eq!(format_number(3, Some("decimal")), "3");
        assert_eq!(format_number(4, Some("lowerRoman")), "iv");
        assert_eq!(format_number(1999, Some("upperRoman")), "MCMXCIX");
        assert_eq!(format_number(2, Some("lowerLetter")), "b");
        assert_eq!(format_number(28, Some("upperLetter")), "BB");
        assert_eq!(format_number(7, Some("decimalZero")), "07");
        // Numbers a hostile file could ask for stay short.
        assert_eq!(format_number(u32::MAX, Some("upperLetter")), "4294967295");
        assert_eq!(format_number(u32::MAX, Some("lowerRoman")), "4294967295");
        assert_eq!(format_number(0, Some("upperRoman")), "0");
    }
}
