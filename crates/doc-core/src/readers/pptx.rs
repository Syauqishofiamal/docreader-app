//! PowerPoint (.pptx): each slide's text, pictures, tables and shapes, placed
//! where they sit on the slide, with the theme's colours, plus speaker notes
//! and hidden slides.
//!
//! What is reproduced: positions and sizes (placeholders without their own
//! take them from the slide's layout, then its master, as PowerPoint does),
//! theme colours, backgrounds, shape fills and outlines, text size, colour,
//! bold, italic, alignment and bullets (from the run, its paragraph, the
//! shape's list style, the layout's and master's placeholders and the
//! master's text styles, in that order), auto-fit text scaling, picture
//! cropping, and the master's and layout's own shapes such as logos.
//! Not reproduced: gradients (their first colour is used), effects,
//! animations, charts and diagrams (shown as a labelled box) and exact fonts.
//!
//! External links (TargetMode="External") are never followed. All XML goes
//! through the safe reader (no DTDs, capped depth) and every part through the
//! zip limits.

use std::collections::HashMap;
use std::io::{Read, Seek};

use zip::ZipArchive;

use crate::budget::Budget;
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{DocInfo, Document, Shape, ShapeContent, Slide, SlidePara, SlideRun, SpeakerNote, clip};
use crate::xml::{Ev, XmlReader, attr};
use crate::zipguard::{percent_decode, read_entry, resolve_target};

pub struct PptxOut {
    pub document: Document,
    pub info: DocInfo,
}

/// Slide size when the file doesn't say (4:3, in EMU).
const DEFAULT_SIZE: (u32, u32) = (9_144_000, 6_858_000);
const EMU_PER_POINT: f64 = 12_700.0;
const MAX_TABLE_ROWS: usize = 200;
const MAX_TABLE_COLS: usize = 50;
const MAX_COLOR_MODS: usize = 16;
const LEVELS: usize = 9;

const COLOR_ELEMS: [&str; 5] = ["srgbClr", "schemeClr", "sysClr", "prstClr", "scrgbClr"];
const FILL_ELEMS: [&str; 6] = ["noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill"];

/// Office's default theme, for files without one.
const DEFAULT_THEME: [(&str, [u8; 3]); 12] = [
    ("dk1", [0x00, 0x00, 0x00]),
    ("lt1", [0xff, 0xff, 0xff]),
    ("dk2", [0x44, 0x54, 0x6a]),
    ("lt2", [0xe7, 0xe6, 0xe6]),
    ("accent1", [0x44, 0x72, 0xc4]),
    ("accent2", [0xed, 0x7d, 0x31]),
    ("accent3", [0xa5, 0xa5, 0xa5]),
    ("accent4", [0xff, 0xc0, 0x00]),
    ("accent5", [0x5b, 0x9b, 0xd5]),
    ("accent6", [0x70, 0xad, 0x47]),
    ("hlink", [0x05, 0x63, 0xc1]),
    ("folHlink", [0x95, 0x4f, 0x72]),
];

type Attrs = [(String, String)];
type Xml<'a, 'b> = XmlReader<'b, &'a [u8]>;

fn num(attrs: &Attrs, name: &str) -> Option<f64> {
    attr(attrs, name).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite())
}

fn flag(attrs: &Attrs, name: &str) -> Option<bool> {
    match attr(attrs, name) {
        Some("1" | "true" | "on") => Some(true),
        Some("0" | "false" | "off") => Some(false),
        _ => None,
    }
}

// ---------------------------------------------------------------- colours

#[derive(Debug, Clone, PartialEq)]
enum Base {
    Rgb([u8; 3]),
    /// A theme slot (accent1) or a role mapped onto one (tx1, bg1).
    Scheme(String),
}

#[derive(Debug, Clone, PartialEq)]
struct RawColor {
    base: Base,
    /// lumMod, lumOff, tint, shade as fractions (75000 -> 0.75).
    mods: Vec<(String, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
enum Fill {
    None,
    Color(RawColor),
    Picture(String),
}

fn hex3(v: &str) -> Option<[u8; 3]> {
    if v.len() != 6 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(v, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn hex(c: [u8; 3]) -> String {
    let [r, g, b] = c;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn preset(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "orange" => [255, 165, 0],
        "gray" | "grey" => [128, 128, 128],
        "silver" => [192, 192, 192],
        "navy" => [0, 0, 128],
        "purple" => [128, 0, 128],
        _ => return None,
    })
}

fn linear_to_srgb(l: f64) -> u8 {
    let s = if l <= 0.003_130_8 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn color_base(name: &str, attrs: &Attrs) -> Option<Base> {
    match name {
        "srgbClr" => attr(attrs, "val").and_then(hex3).map(Base::Rgb),
        "schemeClr" => attr(attrs, "val").filter(|v| *v != "phClr").map(|v| Base::Scheme(v.to_owned())),
        "sysClr" => attr(attrs, "lastClr")
            .and_then(hex3)
            .or_else(|| match attr(attrs, "val")? {
                "window" | "highlightText" => Some([255, 255, 255]),
                _ => Some([0, 0, 0]),
            })
            .map(Base::Rgb),
        "prstClr" => attr(attrs, "val").and_then(preset).map(Base::Rgb),
        "scrgbClr" => {
            let part = |n| num(attrs, n).map(|v| linear_to_srgb((v / 100_000.0).clamp(0.0, 1.0)));
            Some(Base::Rgb([part("r")?, part("g")?, part("b")?]))
        }
        _ => None,
    }
}

/// A colour element (`<a:srgbClr val="1F4E79"><a:lumMod val="75000"/></a:srgbClr>`), read to its end.
fn read_color(r: &mut Xml, name: &str, attrs: &Attrs, empty: bool) -> Result<Option<RawColor>> {
    let base = color_base(name, attrs);
    let mut mods = Vec::new();
    if !empty {
        loop {
            let (name, attrs, empty) = match r.next()? {
                Ev::Start { name, attrs } => (name, attrs, false),
                Ev::Empty { name, attrs } => (name, attrs, true),
                Ev::End { .. } => break,
                Ev::Text(_) => continue,
                Ev::Eof => return Err(DocError::Corrupt("pptx colour")),
            };
            if matches!(name.as_str(), "lumMod" | "lumOff" | "tint" | "shade")
                && mods.len() < MAX_COLOR_MODS
                && let Some(v) = num(&attrs, "val")
            {
                mods.push((name, v / 100_000.0));
            }
            if !empty {
                r.skip_element()?;
            }
        }
    }
    Ok(base.map(|base| RawColor { base, mods }))
}

/// A fill element (solid, gradient, picture, pattern or none), read to its end.
/// Gradients and patterns give their first colour.
fn read_fill(r: &mut Xml, kind: &str, empty: bool) -> Result<Option<Fill>> {
    let (mut color, mut embed) = (None, None);
    if !empty {
        let mut depth = 0usize;
        loop {
            let (name, attrs, empty) = match r.next()? {
                Ev::Start { name, attrs } => (name, attrs, false),
                Ev::Empty { name, attrs } => (name, attrs, true),
                Ev::End { .. } => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    continue;
                }
                Ev::Text(_) => continue,
                Ev::Eof => return Err(DocError::Corrupt("pptx fill")),
            };
            if color.is_none() && COLOR_ELEMS.contains(&name.as_str()) {
                color = read_color(r, &name, &attrs, empty)?;
                continue;
            }
            if name == "blip" && embed.is_none() {
                embed = embed_of(&attrs);
            }
            if !empty {
                depth += 1;
            }
        }
    }
    Ok(match kind {
        "noFill" => Some(Fill::None),
        "solidFill" | "gradFill" | "pattFill" => color.map(Fill::Color),
        "blipFill" => embed.map(Fill::Picture),
        _ => None,
    })
}

fn embed_of(attrs: &Attrs) -> Option<String> {
    attr(attrs, "r:embed").or_else(|| attr(attrs, "embed")).filter(|v| !v.is_empty()).map(str::to_owned)
}

/// A style reference (`<a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef>`).
/// For fills and outlines index 0 means "none"; a font reference's index names a font.
fn read_ref(r: &mut Xml, attrs: &Attrs, empty: bool, indexed: bool) -> Result<Option<RawColor>> {
    let none = indexed && num(attrs, "idx").unwrap_or(0.0) <= 0.0;
    let mut color = None;
    if !empty {
        loop {
            match r.next()? {
                Ev::Start { name, attrs } => {
                    if color.is_none() && COLOR_ELEMS.contains(&name.as_str()) {
                        color = read_color(r, &name, &attrs, false)?;
                    } else {
                        r.skip_element()?;
                    }
                }
                Ev::Empty { name, attrs } => {
                    if color.is_none() && COLOR_ELEMS.contains(&name.as_str()) {
                        color = read_color(r, &name, &attrs, true)?;
                    }
                }
                Ev::End { .. } => break,
                Ev::Text(_) => {}
                Ev::Eof => return Err(DocError::Corrupt("pptx style")),
            }
        }
    }
    Ok(color.filter(|_| !none))
}

fn to_hsl([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if (max - min).abs() < f64::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if (max - r).abs() < f64::EPSILON {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < f64::EPSILON {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    if s <= 0.0 {
        return [l, l, l];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |t: f64| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

fn apply_mods(rgb: [u8; 3], mods: &[(String, f64)]) -> [u8; 3] {
    let mut c = rgb.map(|v| f64::from(v) / 255.0);
    for (name, v) in mods {
        match name.as_str() {
            "lumMod" | "lumOff" => {
                let (h, s, l) = to_hsl(c);
                let l = if name == "lumMod" { l * v } else { l + v };
                c = from_hsl(h, s, l.clamp(0.0, 1.0));
            }
            "tint" => c = c.map(|x| x + (1.0 - x) * (1.0 - v.clamp(0.0, 1.0))),
            "shade" => c = c.map(|x| x * v.clamp(0.0, 1.0)),
            _ => {}
        }
    }
    c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The theme's colours and the master's mapping of roles (tx1, bg1) onto them.
#[derive(Debug, Clone)]
struct Palette {
    theme: HashMap<String, [u8; 3]>,
    map: HashMap<String, String>,
}

impl Palette {
    fn new(theme: HashMap<String, [u8; 3]>) -> Self {
        Palette { theme, map: HashMap::new() }
    }

    fn with_map(&self, map: Option<&HashMap<String, String>>) -> Palette {
        match map {
            Some(m) if !m.is_empty() => Palette { theme: self.theme.clone(), map: m.clone() },
            _ => self.clone(),
        }
    }

    fn slot(&self, name: &str) -> Option<[u8; 3]> {
        let mapped = match self.map.get(name) {
            Some(m) => m.as_str(),
            None => match name {
                "bg1" => "lt1",
                "tx1" => "dk1",
                "bg2" => "lt2",
                "tx2" => "dk2",
                n => n,
            },
        };
        self.theme.get(mapped).copied()
    }

    fn rgb(&self, c: &RawColor) -> Option<[u8; 3]> {
        let base = match &c.base {
            Base::Rgb(v) => *v,
            Base::Scheme(s) => self.slot(s)?,
        };
        Some(apply_mods(base, &c.mods))
    }

    fn hex(&self, c: &RawColor) -> Option<String> {
        self.rgb(c).map(hex)
    }

    fn role(&self, name: &str) -> [u8; 3] {
        self.slot(name).unwrap_or(if name.starts_with("bg") { [255, 255, 255] } else { [0, 0, 0] })
    }
}

fn read_theme(xml: &[u8], budget: &Budget) -> Result<HashMap<String, [u8; 3]>> {
    let mut colors: HashMap<String, [u8; 3]> = DEFAULT_THEME.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
    let mut r = XmlReader::new(xml, budget);
    let mut slot: Option<String> = None;
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if COLOR_ELEMS.contains(&name.as_str()) => {
                if let Some(s) = slot.take()
                    && let Some(Base::Rgb(c)) = color_base(&name, &attrs)
                {
                    colors.insert(s, c);
                }
            }
            Ev::Start { name, .. } if DEFAULT_THEME.iter().any(|(k, _)| *k == name) => slot = Some(name),
            // Only the first colour scheme; later ones are alternatives.
            Ev::End { name } if name == "clrScheme" => break,
            Ev::Eof => break,
            _ => {}
        }
    }
    Ok(colors)
}

fn read_clr_map(attrs: &Attrs) -> HashMap<String, String> {
    attrs.iter().filter(|(k, _)| !k.contains(':')).map(|(k, v)| (k.clone(), v.clone())).collect()
}

// ---------------------------------------------------------------- text

/// Text properties as one level of a list style, a paragraph or a run sets them.
#[derive(Debug, Clone, Default)]
struct Props {
    size: Option<f32>,
    color: Option<RawColor>,
    bold: Option<bool>,
    italic: Option<bool>,
    bullet: Option<bool>,
    /// With `bullet`: numbered (buAutoNum) rather than a symbol.
    numbered: bool,
    align: Option<&'static str>,
}

type Levels = [Props; LEVELS];

static NO_PROPS: Props = Props { size: None, color: None, bold: None, italic: None, bullet: None, numbered: false, align: None };

fn at(levels: &Levels, level: usize) -> &Props {
    levels.get(level).unwrap_or(&NO_PROPS)
}

fn align_of(v: Option<&str>) -> Option<&'static str> {
    match v {
        Some("l") => Some("l"),
        Some("ctr") => Some("ctr"),
        Some("r") => Some("r"),
        Some("just" | "dist" | "justLow" | "thaiDist") => Some("just"),
        _ => None,
    }
}

fn anchor_of(v: Option<&str>) -> Option<&'static str> {
    match v {
        Some("t") => Some("t"),
        Some("ctr") => Some("ctr"),
        Some("b") => Some("b"),
        _ => None,
    }
}

/// rPr or defRPr: size, bold, italic, and a solid colour.
fn read_rpr(r: &mut Xml, attrs: &Attrs, empty: bool, out: &mut Props) -> Result<()> {
    if let Some(b) = flag(attrs, "b") {
        out.bold = Some(b);
    }
    if let Some(i) = flag(attrs, "i") {
        out.italic = Some(i);
    }
    if let Some(s) = num(attrs, "sz").map(|s| (s / 100.0) as f32).filter(|s| (1.0..=400.0).contains(s)) {
        out.size = Some(s);
    }
    if empty {
        return Ok(());
    }
    loop {
        match r.next()? {
            Ev::Start { name, .. } if name == "solidFill" => {
                if let Some(Fill::Color(c)) = read_fill(r, "solidFill", false)? {
                    out.color = Some(c);
                }
            }
            Ev::Start { .. } => r.skip_element()?,
            Ev::Empty { .. } | Ev::Text(_) => {}
            Ev::End { .. } => return Ok(()),
            Ev::Eof => return Err(DocError::Corrupt("pptx run properties")),
        }
    }
}

/// pPr or lvlNpPr: alignment, bullets and default run properties.
fn read_ppr(r: &mut Xml, attrs: &Attrs, empty: bool) -> Result<Props> {
    let mut p = Props { align: align_of(attr(attrs, "algn")), ..Props::default() };
    if empty {
        return Ok(p);
    }
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => return Ok(p),
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx paragraph properties")),
        };
        match name.as_str() {
            "defRPr" => {
                read_rpr(r, &attrs, empty, &mut p)?;
                continue;
            }
            "buNone" => p.bullet = Some(false),
            "buChar" | "buAutoNum" | "buBlip" => {
                p.bullet = Some(true);
                p.numbered = name == "buAutoNum";
            }
            _ => {}
        }
        if !empty {
            r.skip_element()?;
        }
    }
}

/// A list style (lstStyle, titleStyle, bodyStyle...): one set of properties per level.
fn read_levels(r: &mut Xml) -> Result<Levels> {
    let mut levels = Levels::default();
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => return Ok(levels),
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx list style")),
        };
        let level = name
            .strip_prefix("lvl")
            .and_then(|s| s.strip_suffix("pPr"))
            .and_then(|d| d.parse::<usize>().ok())
            .filter(|d| (1..=LEVELS).contains(d));
        match level {
            Some(n) => {
                let props = read_ppr(r, &attrs, empty)?;
                if let Some(slot) = levels.get_mut(n - 1) {
                    *slot = props;
                }
            }
            None if !empty => r.skip_element()?,
            None => {}
        }
    }
}

#[derive(Debug, Clone, Default)]
struct RawRun {
    text: String,
    props: Props,
}

#[derive(Debug, Clone, Default)]
struct RawPara {
    runs: Vec<RawRun>,
    level: u8,
    props: Props,
}

#[derive(Debug, Clone, Default)]
struct Body {
    paras: Vec<RawPara>,
    anchor: Option<&'static str>,
    levels: Levels,
    /// Auto-fit shrink (normAutofit fontScale), 1.0 when none.
    scale: Option<f32>,
}

impl Body {
    fn is_blank(&self) -> bool {
        self.paras.iter().all(|p| p.runs.iter().all(|r| r.text.trim().is_empty()))
    }

    fn plain_text(&self) -> String {
        self.paras.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }
}

/// Limits shared by everything read from one part.
struct Caps {
    text: usize,
    truncated: bool,
}

impl Caps {
    fn new() -> Self {
        Caps { text: 0, truncated: false }
    }

    fn take_text(&mut self, s: &str) -> bool {
        if self.text + s.len() > limits::MAX_FLOW_TEXT_BYTES {
            self.truncated = true;
            return false;
        }
        self.text += s.len();
        true
    }
}

fn read_body_pr(r: &mut Xml, attrs: &Attrs, empty: bool, body: &mut Body) -> Result<()> {
    body.anchor = anchor_of(attr(attrs, "anchor"));
    if empty {
        return Ok(());
    }
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => return Ok(()),
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx text body")),
        };
        if name == "normAutofit" {
            body.scale = num(&attrs, "fontScale").map(|v| (v / 100_000.0).clamp(0.1, 1.0) as f32);
        }
        if !empty {
            r.skip_element()?;
        }
    }
}

/// A text body (txBody), read to its end.
fn read_txbody(r: &mut Xml, caps: &mut Caps) -> Result<Body> {
    let mut body = Body::default();
    let mut para: Option<RawPara> = None;
    let mut run: Option<RawRun> = None;
    let mut in_text = false;
    // Open p, r, fld and t elements; everything else is read or skipped whole.
    let mut depth = 0usize;
    loop {
        match r.next()? {
            Ev::Start { name, attrs } => match name.as_str() {
                "bodyPr" => read_body_pr(r, &attrs, false, &mut body)?,
                "lstStyle" => body.levels = read_levels(r)?,
                "p" => {
                    para = Some(RawPara::default());
                    depth += 1;
                }
                "pPr" => {
                    let level = num(&attrs, "lvl").map_or(0, |l| l.clamp(0.0, 8.0) as u8);
                    let props = read_ppr(r, &attrs, false)?;
                    if let Some(p) = para.as_mut() {
                        p.level = level;
                        p.props = props;
                    }
                }
                "r" | "fld" => {
                    run = Some(RawRun::default());
                    depth += 1;
                }
                "rPr" => {
                    let mut props = Props::default();
                    read_rpr(r, &attrs, false, &mut props)?;
                    if let Some(run) = run.as_mut() {
                        run.props = props;
                    }
                }
                "t" => {
                    in_text = true;
                    depth += 1;
                }
                "br" => {
                    if let Some(p) = para.as_mut() {
                        p.runs.push(RawRun { text: "\n".into(), props: Props::default() });
                    }
                    r.skip_element()?;
                }
                _ => r.skip_element()?,
            },
            Ev::Empty { name, attrs } => match name.as_str() {
                "bodyPr" => read_body_pr(r, &attrs, true, &mut body)?,
                "pPr" => {
                    if let Some(p) = para.as_mut() {
                        p.level = num(&attrs, "lvl").map_or(0, |l| l.clamp(0.0, 8.0) as u8);
                        p.props = read_ppr(r, &attrs, true)?;
                    }
                }
                "rPr" => {
                    if let Some(run) = run.as_mut() {
                        read_rpr(r, &attrs, true, &mut run.props)?;
                    }
                }
                "br" => {
                    if let Some(p) = para.as_mut() {
                        p.runs.push(RawRun { text: "\n".into(), props: Props::default() });
                    }
                }
                // An empty paragraph is a blank line.
                "p" => body.paras.push(RawPara::default()),
                _ => {}
            },
            Ev::Text(t) => {
                if in_text
                    && let Some(run) = run.as_mut()
                    && caps.take_text(&t)
                {
                    run.text.push_str(&t);
                }
            }
            Ev::End { name } => {
                if depth == 0 {
                    return Ok(body);
                }
                depth -= 1;
                match name.as_str() {
                    "t" => in_text = false,
                    "r" | "fld" => {
                        if let (Some(run), Some(p)) = (run.take(), para.as_mut())
                            && !run.text.is_empty()
                        {
                            p.runs.push(run);
                        }
                    }
                    "p" => {
                        if let Some(p) = para.take() {
                            body.paras.push(p);
                        }
                    }
                    _ => {}
                }
            }
            Ev::Eof => return Err(DocError::Corrupt("pptx text")),
        }
    }
}

// ---------------------------------------------------------------- shapes

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Maps a group's child coordinates onto the slide.
#[derive(Debug, Clone, Copy)]
struct Xform {
    ox: f64,
    oy: f64,
    sx: f64,
    sy: f64,
}

impl Xform {
    const IDENTITY: Xform = Xform { ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0 };

    fn apply(&self, r: Rect) -> Rect {
        Rect { x: self.ox + r.x * self.sx, y: self.oy + r.y * self.sy, w: r.w * self.sx, h: r.h * self.sy }
    }
}

#[derive(Debug, Clone, Default)]
struct Ph {
    kind: String,
    idx: Option<String>,
}

impl Ph {
    fn is_title(&self) -> bool {
        matches!(self.kind.as_str(), "title" | "ctrTitle")
    }

    fn is_body(&self) -> bool {
        matches!(self.kind.as_str(), "body" | "obj" | "subTitle")
    }
}

#[derive(Debug, Clone, Default)]
enum RawKind {
    #[default]
    Empty,
    Text(Box<Body>),
    Picture {
        embed: Option<String>,
        crop: Option<[f32; 4]>,
    },
    Table(Vec<Vec<String>>),
    Placeholder(&'static str),
}

#[derive(Debug, Clone, Default)]
struct RawShape {
    off: Option<(f64, f64)>,
    ext: Option<(f64, f64)>,
    rect: Option<Rect>,
    rotation: f32,
    ph: Option<Ph>,
    hidden: bool,
    alt: Option<String>,
    geometry: &'static str,
    fill: Option<Fill>,
    line: Option<Fill>,
    line_width: Option<f32>,
    style_fill: Option<RawColor>,
    style_line: Option<RawColor>,
    style_font: Option<RawColor>,
    kind: RawKind,
}

fn geometry_of(prst: Option<&str>) -> &'static str {
    match prst {
        Some("ellipse" | "donut" | "pie" | "chord") => "ellipse",
        Some(p) if p.starts_with("round") || p == "flowChartAlternateProcess" || p == "snipRoundRect" => "round",
        _ => "rect",
    }
}

/// Fields shared by every kind of shape: the non-visual properties, the
/// position, fill, outline and style references.
fn common(r: &mut Xml, s: &mut RawShape, name: &str, attrs: &Attrs, empty: bool, parent: Option<&str>) -> Result<bool> {
    match (name, parent) {
        ("ph", _) => {
            s.ph = Some(Ph {
                kind: attr(attrs, "type").unwrap_or("obj").to_owned(),
                idx: attr(attrs, "idx").map(str::to_owned),
            })
        }
        ("cNvPr", _) => {
            s.hidden = flag(attrs, "hidden") == Some(true);
            s.alt = attr(attrs, "descr").map(|d| clip(d.trim(), 300)).filter(|d| !d.is_empty());
        }
        ("xfrm", _) => s.rotation = num(attrs, "rot").map_or(0.0, |v| ((v / 60_000.0) % 360.0) as f32),
        ("off", Some("xfrm")) => s.off = num(attrs, "x").zip(num(attrs, "y")),
        ("ext", Some("xfrm")) => s.ext = num(attrs, "cx").zip(num(attrs, "cy")),
        ("prstGeom", Some("spPr")) => s.geometry = geometry_of(attr(attrs, "prst")),
        (f, Some("spPr")) if FILL_ELEMS.contains(&f) => {
            s.fill = read_fill(r, f, empty)?;
            return Ok(true);
        }
        ("ln", Some("spPr")) => {
            s.line_width = num(attrs, "w").map(|w| (w / EMU_PER_POINT).clamp(0.0, 50.0) as f32);
            if !empty {
                loop {
                    let (n, e) = match r.next()? {
                        Ev::Start { name, .. } => (name, false),
                        Ev::Empty { name, .. } => (name, true),
                        Ev::End { .. } => break,
                        Ev::Text(_) => continue,
                        Ev::Eof => return Err(DocError::Corrupt("pptx outline")),
                    };
                    if FILL_ELEMS.contains(&n.as_str()) {
                        s.line = read_fill(r, &n, e)?;
                    } else if !e {
                        r.skip_element()?;
                    }
                }
            }
            return Ok(true);
        }
        ("fillRef", Some("style")) => {
            s.style_fill = read_ref(r, attrs, empty, true)?;
            return Ok(true);
        }
        ("lnRef", Some("style")) => {
            s.style_line = read_ref(r, attrs, empty, true)?;
            return Ok(true);
        }
        ("fontRef", Some("style")) => {
            s.style_font = read_ref(r, attrs, empty, false)?;
            return Ok(true);
        }
        _ => {}
    }
    Ok(false)
}

fn finish(mut s: RawShape) -> RawShape {
    if let (Some((x, y)), Some((w, h))) = (s.off, s.ext) {
        s.rect = Some(Rect { x, y, w, h });
    }
    s
}

/// p:sp, a shape, usually with text.
fn read_sp(r: &mut Xml, caps: &mut Caps) -> Result<RawShape> {
    let mut stack: Vec<String> = Vec::new();
    let mut s = RawShape::default();
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => {
                if stack.pop().is_none() {
                    return Ok(finish(s));
                }
                continue;
            }
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx shape")),
        };
        if name == "txBody" && !empty {
            s.kind = RawKind::Text(Box::new(read_txbody(r, caps)?));
            continue;
        }
        if common(r, &mut s, &name, &attrs, empty, stack.last().map(String::as_str))? {
            continue;
        }
        if !empty {
            stack.push(name);
        }
    }
}

/// p:pic, a picture by its relationship id, with any cropping.
fn read_pic(r: &mut Xml) -> Result<RawShape> {
    let mut stack: Vec<String> = Vec::new();
    let mut s = RawShape::default();
    let (mut embed, mut crop) = (None, None);
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => {
                if stack.pop().is_none() {
                    s.kind = RawKind::Picture { embed, crop };
                    return Ok(finish(s));
                }
                continue;
            }
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx picture")),
        };
        match (name.as_str(), stack.last().map(String::as_str)) {
            ("blip", _) => embed = embed_of(&attrs),
            ("srcRect", _) => {
                let side = |n| num(&attrs, n).map_or(0.0, |v| (v / 100_000.0).clamp(-1.0, 0.99) as f32);
                let c = [side("l"), side("t"), side("r"), side("b")];
                let fits = c[0] + c[2] < 0.99 && c[1] + c[3] < 0.99;
                if fits && c.iter().any(|v| v.abs() > 0.001) {
                    crop = Some(c);
                }
            }
            _ => {
                if common(r, &mut s, &name, &attrs, empty, stack.last().map(String::as_str))? {
                    continue;
                }
            }
        }
        if !empty {
            stack.push(name);
        }
    }
}

/// p:graphicFrame, a table, chart or diagram.
fn read_frame(r: &mut Xml, caps: &mut Caps) -> Result<RawShape> {
    let mut stack: Vec<String> = Vec::new();
    let mut s = RawShape::default();
    let mut label = "Object";
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut table = false;
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => {
                if stack.pop().is_none() {
                    s.kind = if table { RawKind::Table(rows) } else { RawKind::Placeholder(label) };
                    return Ok(finish(s));
                }
                continue;
            }
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx frame")),
        };
        let parent = stack.last().map(String::as_str);
        match (name.as_str(), parent) {
            ("graphicData", _) => {
                let uri = attr(&attrs, "uri").unwrap_or_default();
                table = uri.ends_with("/table");
                label = if uri.contains("chart") {
                    "Chart"
                } else if uri.contains("diagram") {
                    "Diagram"
                } else {
                    "Object"
                };
            }
            ("tr", _) if !empty => {
                if rows.len() < MAX_TABLE_ROWS {
                    rows.push(Vec::new());
                } else {
                    caps.truncated = true;
                }
            }
            ("txBody", Some("tc")) if !empty => {
                let text = read_txbody(r, caps)?.plain_text();
                if rows.len() <= MAX_TABLE_ROWS
                    && let Some(row) = rows.last_mut()
                    && row.len() < MAX_TABLE_COLS
                {
                    row.push(text);
                }
                continue;
            }
            // Charts, diagrams and embedded objects are never opened.
            ("chart" | "relIds" | "oleObj", _) if !empty => {
                r.skip_element()?;
                continue;
            }
            _ => {
                if common(r, &mut s, &name, &attrs, empty, parent)? {
                    continue;
                }
            }
        }
        if !empty {
            stack.push(name);
        }
    }
}

/// The group's own transform from its p:grpSpPr, if it has a usable one.
fn read_group_xfrm(r: &mut Xml) -> Result<Option<Xform>> {
    let mut stack: Vec<String> = Vec::new();
    let (mut off, mut ext, mut ch_off, mut ch_ext) = (None, None, None, None);
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => {
                if stack.pop().is_none() {
                    break;
                }
                continue;
            }
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx group")),
        };
        if stack.last().map(String::as_str) == Some("xfrm") {
            let pair = |a, b| num(&attrs, a).zip(num(&attrs, b));
            match name.as_str() {
                "off" => off = pair("x", "y"),
                "ext" => ext = pair("cx", "cy"),
                "chOff" => ch_off = pair("x", "y"),
                "chExt" => ch_ext = pair("cx", "cy"),
                _ => {}
            }
        }
        if !empty {
            stack.push(name);
        }
    }
    let (Some((gx, gy)), Some((gw, gh)), Some((cx, cy)), Some((cw, ch))) = (off, ext, ch_off, ch_ext) else {
        return Ok(None);
    };
    if cw <= 0.0 || ch <= 0.0 {
        return Ok(None);
    }
    let (kx, ky) = (gw / cw, gh / ch);
    Ok(Some(Xform { ox: gx - cx * kx, oy: gy - cy * ky, sx: kx, sy: ky }))
}

/// Reads the shapes inside a shape tree, group or fallback, up to its end tag.
fn read_children(r: &mut Xml, parent: Xform, out: &mut Vec<RawShape>, caps: &mut Caps) -> Result<()> {
    let mut xf = parent;
    loop {
        let raw = match r.next()? {
            Ev::Start { name, .. } => match name.as_str() {
                "sp" => read_sp(r, caps)?,
                "pic" => read_pic(r)?,
                "graphicFrame" => read_frame(r, caps)?,
                "grpSpPr" => {
                    if let Some(g) = read_group_xfrm(r)? {
                        xf = Xform {
                            ox: parent.ox + parent.sx * g.ox,
                            oy: parent.oy + parent.sy * g.oy,
                            sx: parent.sx * g.sx,
                            sy: parent.sy * g.sy,
                        };
                    }
                    continue;
                }
                "grpSp" => {
                    read_children(r, xf, out, caps)?;
                    continue;
                }
                "AlternateContent" => {
                    read_alternate(r, xf, out, caps)?;
                    continue;
                }
                _ => {
                    r.skip_element()?;
                    continue;
                }
            },
            Ev::End { .. } => return Ok(()),
            Ev::Eof => return Err(DocError::Corrupt("pptx shape tree")),
            Ev::Empty { .. } | Ev::Text(_) => continue,
        };
        if out.len() >= limits::MAX_SHAPES_PER_SLIDE {
            caps.truncated = true;
            continue;
        }
        let rect = raw.rect.map(|rect| xf.apply(rect));
        out.push(RawShape { rect, ..raw });
    }
}

/// mc:AlternateContent: newer features with a plain fallback. Reads the fallback.
fn read_alternate(r: &mut Xml, xf: Xform, out: &mut Vec<RawShape>, caps: &mut Caps) -> Result<()> {
    loop {
        match r.next()? {
            Ev::Start { name, .. } if name == "Fallback" => read_children(r, xf, out, caps)?,
            Ev::Start { .. } => r.skip_element()?,
            Ev::End { .. } => return Ok(()),
            Ev::Eof => return Err(DocError::Corrupt("pptx alternate content")),
            Ev::Empty { .. } | Ev::Text(_) => {}
        }
    }
}

fn read_background(r: &mut Xml) -> Result<Option<Fill>> {
    let (mut out, mut depth) = (None, 0usize);
    loop {
        let (name, attrs, empty) = match r.next()? {
            Ev::Start { name, attrs } => (name, attrs, false),
            Ev::Empty { name, attrs } => (name, attrs, true),
            Ev::End { .. } => {
                if depth == 0 {
                    return Ok(out);
                }
                depth -= 1;
                continue;
            }
            Ev::Text(_) => continue,
            Ev::Eof => return Err(DocError::Corrupt("pptx background")),
        };
        if FILL_ELEMS.contains(&name.as_str()) {
            let fill = read_fill(r, &name, empty)?;
            if out.is_none() {
                out = fill;
            }
        } else if name == "bgRef" {
            if let Some(c) = read_ref(r, &attrs, empty, true)? {
                out.get_or_insert(Fill::Color(c));
            }
        } else if name == "bgPr" && !empty {
            depth += 1;
        } else if !empty {
            r.skip_element()?;
        }
    }
}

/// The master's text styles: titles, body text and everything else.
#[derive(Debug, Clone, Default)]
struct TextStyles {
    title: Levels,
    body: Levels,
    other: Levels,
}

fn read_text_styles(r: &mut Xml) -> Result<TextStyles> {
    let mut t = TextStyles::default();
    loop {
        match r.next()? {
            Ev::Start { name, .. } => match name.as_str() {
                "titleStyle" => t.title = read_levels(r)?,
                "bodyStyle" => t.body = read_levels(r)?,
                "otherStyle" => t.other = read_levels(r)?,
                _ => r.skip_element()?,
            },
            Ev::End { .. } => return Ok(t),
            Ev::Eof => return Err(DocError::Corrupt("pptx text styles")),
            Ev::Empty { .. } | Ev::Text(_) => {}
        }
    }
}

/// Everything read from one slide, layout, master or notes part.
#[derive(Debug, Default)]
struct Part {
    shapes: Vec<RawShape>,
    hidden: bool,
    show_master_shapes: bool,
    background: Option<Fill>,
    clr_map: Option<HashMap<String, String>>,
    text_styles: Option<TextStyles>,
}

fn read_part(xml: &[u8], budget: &Budget, caps: &mut Caps) -> Result<Part> {
    let mut r = XmlReader::new(xml, budget);
    let mut part = Part { show_master_shapes: true, ..Part::default() };
    loop {
        match r.next()? {
            Ev::Start { name, attrs } if matches!(name.as_str(), "sld" | "sldLayout" | "sldMaster" | "notes") => {
                part.hidden = flag(&attrs, "show") == Some(false);
                part.show_master_shapes = flag(&attrs, "showMasterSp") != Some(false);
            }
            Ev::Start { name, .. } if name == "bg" => part.background = read_background(&mut r)?,
            Ev::Start { name, .. } if name == "spTree" => read_children(&mut r, Xform::IDENTITY, &mut part.shapes, caps)?,
            Ev::Start { name, .. } if name == "txStyles" => part.text_styles = Some(read_text_styles(&mut r)?),
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "clrMap" || name == "overrideClrMapping" => {
                part.clr_map = Some(read_clr_map(&attrs));
            }
            Ev::Eof => return Ok(part),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- package

struct Rel {
    id: String,
    kind: String,
    target: String,
}

fn resolve(part: &str, target: &str) -> Option<String> {
    resolve_target(part, &percent_decode(target))
}

/// A part's relationships (internal only: external targets are never followed).
fn rels<R: Read + Seek>(zip: &mut ZipArchive<R>, part: &str, budget: &Budget) -> Result<Vec<Rel>> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
    let Some(xml) = read_entry(zip, &path, limits::MAX_SLIDE_XML_BYTES)? else { return Ok(Vec::new()) };
    let mut r = XmlReader::new(xml.as_slice(), budget);
    let mut out = Vec::new();
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "Relationship" => {
                if attr(&attrs, "TargetMode") == Some("External") {
                    continue;
                }
                if let (Some(id), Some(kind), Some(target)) =
                    (attr(&attrs, "Id"), attr(&attrs, "Type"), attr(&attrs, "Target"))
                    && let Some(target) = resolve(part, target)
                {
                    out.push(Rel { id: id.to_owned(), kind: kind.to_owned(), target });
                }
            }
            Ev::Eof => return Ok(out),
            _ => {}
        }
    }
}

fn rel_of<'a>(rels: &'a [Rel], kind_suffix: &str) -> Option<&'a Rel> {
    rels.iter().find(|r| r.kind.ends_with(kind_suffix))
}

/// The zip entry a picture relationship points at, if it is a picture inside the package.
fn media_of(rels: &[Rel], embed: &str) -> Option<String> {
    rels.iter().find(|r| r.id == embed).map(|r| r.target.clone()).filter(|m| is_picture_name(m))
}

/// What a layout or master placeholder gives the slide's placeholders.
#[derive(Debug, Clone)]
struct Placement {
    ph: Ph,
    rect: Option<Rect>,
    anchor: Option<&'static str>,
    levels: Levels,
}

fn placements(shapes: &[RawShape]) -> Vec<Placement> {
    shapes
        .iter()
        .filter_map(|s| {
            let ph = s.ph.clone()?;
            let (anchor, levels) = match &s.kind {
                RawKind::Text(body) => (body.anchor, body.levels.clone()),
                _ => (None, Levels::default()),
            };
            Some(Placement { ph, rect: s.rect, anchor, levels })
        })
        .collect()
}

fn role(kind: &str) -> &str {
    match kind {
        "ctrTitle" => "title",
        "subTitle" | "obj" => "body",
        t => t,
    }
}

fn same_role(a: &str, b: &str) -> bool {
    role(a) == role(b)
}

/// The layout placeholder matching a slide's (by index, then by role), and the master's (by role).
fn matching<'a>(ph: &Ph, layout: &'a [Placement], master: &'a [Placement]) -> (Option<&'a Placement>, Option<&'a Placement>) {
    let by_idx = ph.idx.as_ref().and_then(|idx| layout.iter().find(|p| p.ph.idx.as_ref() == Some(idx)));
    let in_layout = by_idx.or_else(|| layout.iter().find(|p| same_role(&p.ph.kind, &ph.kind)));
    let role = in_layout.map_or(ph.kind.as_str(), |p| p.ph.kind.as_str());
    let in_master = master.iter().find(|p| same_role(&p.ph.kind, role));
    (in_layout, in_master)
}

fn default_rect(ph: &Ph, (w, h): (f64, f64)) -> Rect {
    let (x, y, rw, rh) = match ph.kind.as_str() {
        "title" => (0.05, 0.04, 0.9, 0.18),
        "ctrTitle" => (0.075, 0.3, 0.85, 0.22),
        "subTitle" => (0.15, 0.55, 0.7, 0.2),
        "dt" | "ftr" | "sldNum" => (0.05, 0.92, 0.9, 0.06),
        _ => (0.05, 0.25, 0.9, 0.68),
    };
    Rect { x: x * w, y: y * h, w: rw * w, h: rh * h }
}

/// Text size when nothing sets one, by placeholder role and level.
fn default_size(ph: Option<&Ph>, level: u8) -> f32 {
    match ph.map(|p| p.kind.as_str()) {
        Some("ctrTitle") => 44.0,
        Some("title") => 40.0,
        Some("subTitle") => 24.0,
        Some("body" | "obj") => match level {
            0 => 28.0,
            1 => 24.0,
            2 => 20.0,
            _ => 18.0,
        },
        Some("dt" | "ftr" | "sldNum") => 12.0,
        _ => 18.0,
    }
}

/// A master: its theme, text styles, placeholders, background and own shapes.
struct Master {
    palette: Palette,
    text_styles: TextStyles,
    placements: Vec<Placement>,
    background: Option<Fill>,
    rels: Vec<Rel>,
    shapes: Vec<RawShape>,
}

struct Layout {
    master: Option<String>,
    placements: Vec<Placement>,
    background: Option<Fill>,
    clr_map: Option<HashMap<String, String>>,
    rels: Vec<Rel>,
    shapes: Vec<RawShape>,
    show_master_shapes: bool,
}

/// What a shape's text inherits from: the deck's palette and styles, and the placeholder chain.
struct Scope<'a> {
    palette: &'a Palette,
    styles: &'a TextStyles,
    defaults: &'a Levels,
    layout: &'a [Placement],
    master: &'a [Placement],
    rels: &'a [Rel],
    size: (f64, f64),
}

fn first<T>(chain: &[&Props], f: impl Fn(&Props) -> Option<T>) -> Option<T> {
    chain.iter().find_map(|p| f(p))
}

impl Scope<'_> {
    fn color(&self, c: Option<&RawColor>) -> Option<String> {
        c.and_then(|c| self.palette.hex(c))
    }

    fn fill(&self, fill: Option<&Fill>, style: Option<&RawColor>) -> Option<String> {
        match fill {
            Some(Fill::Color(c)) => self.palette.hex(c),
            Some(Fill::None | Fill::Picture(_)) => None,
            None => self.color(style),
        }
    }

    fn build(&self, raw: RawShape) -> Option<Shape> {
        if raw.hidden {
            return None;
        }
        let (in_layout, in_master) = match &raw.ph {
            Some(ph) => matching(ph, self.layout, self.master),
            None => (None, None),
        };
        let rect = raw
            .rect
            .or_else(|| in_layout.and_then(|p| p.rect))
            .or_else(|| in_master.and_then(|p| p.rect))
            .or_else(|| raw.ph.as_ref().map(|ph| default_rect(ph, self.size)))?;
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return None;
        }
        let fill = self.fill(raw.fill.as_ref(), raw.style_fill.as_ref());
        let line = match raw.line.as_ref() {
            Some(Fill::Color(c)) => self.palette.hex(c),
            Some(_) => None,
            None => self.color(raw.style_line.as_ref()),
        };
        let content = match raw.kind {
            RawKind::Text(body) if !body.is_blank() => self.text(*body, raw.ph.as_ref(), in_layout, in_master, raw.style_font.as_ref()),
            RawKind::Text(_) | RawKind::Empty => {
                if fill.is_none() && line.is_none() {
                    return None;
                }
                ShapeContent::Decoration
            }
            RawKind::Picture { embed, crop } => match embed.as_deref().and_then(|e| media_of(self.rels, e)) {
                Some(media) => ShapeContent::Picture { media, alt: raw.alt, crop },
                None => ShapeContent::Placeholder { label: "Picture" },
            },
            RawKind::Table(rows) if !rows.is_empty() => ShapeContent::Table { rows },
            RawKind::Table(_) => return None,
            RawKind::Placeholder(label) => ShapeContent::Placeholder { label },
        };
        let frac = |v: f64, of: f64| (v / of).clamp(-1.0, 2.0) as f32;
        Some(Shape {
            x: frac(rect.x, self.size.0),
            y: frac(rect.y, self.size.1),
            w: frac(rect.w, self.size.0),
            h: frac(rect.h, self.size.1),
            rotation: raw.rotation,
            line_width: if line.is_some() { raw.line_width.unwrap_or(0.75) } else { 0.0 },
            fill,
            line,
            geometry: if raw.geometry.is_empty() { "rect" } else { raw.geometry },
            content,
        })
    }

    fn text(
        &self,
        body: Body,
        ph: Option<&Ph>,
        in_layout: Option<&Placement>,
        in_master: Option<&Placement>,
        style_font: Option<&RawColor>,
    ) -> ShapeContent {
        let deck_style = match ph {
            Some(p) if p.is_title() => &self.styles.title,
            Some(p) if p.is_body() => &self.styles.body,
            Some(_) => &self.styles.other,
            None => self.defaults,
        };
        let shape_font = Props { color: style_font.cloned(), ..Props::default() };
        let scale = body.scale.unwrap_or(1.0);
        let anchor = body.anchor.or_else(|| in_layout.and_then(|p| p.anchor)).or_else(|| in_master.and_then(|p| p.anchor)).unwrap_or("t");
        let paragraphs = body
            .paras
            .into_iter()
            .map(|p| {
                let lvl = usize::from(p.level).min(LEVELS - 1);
                let mut chain: Vec<&Props> = vec![&p.props, at(&body.levels, lvl)];
                if let Some(l) = in_layout {
                    chain.push(at(&l.levels, lvl));
                }
                if let Some(m) = in_master {
                    chain.push(at(&m.levels, lvl));
                }
                chain.push(&shape_font);
                chain.push(at(deck_style, lvl));
                // The first level that says anything about bullets decides both kind and presence.
                let (bullet, numbered) = chain.iter().find_map(|x| x.bullet.map(|b| (b, b && x.numbered))).unwrap_or((false, false));
                let align = first(&chain, |x| x.align).unwrap_or("l");
                let runs = p
                    .runs
                    .into_iter()
                    .map(|run| {
                        let mut run_chain = vec![&run.props];
                        run_chain.extend(chain.iter().copied());
                        let size = first(&run_chain, |x| x.size).unwrap_or_else(|| default_size(ph, p.level));
                        SlideRun {
                            bold: first(&run_chain, |x| x.bold).unwrap_or(false),
                            italic: first(&run_chain, |x| x.italic).unwrap_or(false),
                            size: (size * scale).max(1.0),
                            color: first(&run_chain, |x| x.color.clone()).and_then(|c| self.palette.hex(&c)),
                            text: run.text,
                        }
                    })
                    .collect();
                SlidePara { runs, level: p.level, bullet, numbered, align }
            })
            .collect();
        ShapeContent::Text { paragraphs, title: ph.is_some_and(Ph::is_title), anchor }
    }
}

fn background(palette: &Palette, rels: &[Rel], fill: &Fill) -> Option<(String, Option<String>)> {
    match fill {
        Fill::Color(c) => palette.hex(c).map(|h| (h, None)),
        Fill::Picture(embed) => media_of(rels, embed).map(|m| (hex(palette.role("bg1")), Some(m))),
        Fill::None => None,
    }
}

/// Reads and caches layouts and masters as slides need them.
struct Deck {
    layouts: HashMap<String, Layout>,
    masters: HashMap<String, Master>,
}

impl Deck {
    fn layout<R: Read + Seek>(&mut self, zip: &mut ZipArchive<R>, part: &str, budget: &Budget) -> Result<()> {
        if self.layouts.contains_key(part) {
            return Ok(());
        }
        let mut caps = Caps::new();
        let data = match read_entry(zip, part, limits::MAX_SLIDE_XML_BYTES)? {
            Some(xml) => read_part(&xml, budget, &mut caps)?,
            None => Part { show_master_shapes: true, ..Part::default() },
        };
        let rels = rels(zip, part, budget)?;
        let master = rel_of(&rels, "/slideMaster").map(|r| r.target.clone());
        if let Some(m) = &master {
            self.master(zip, m, budget)?;
        }
        let layout = Layout {
            master,
            placements: placements(&data.shapes),
            background: data.background,
            clr_map: data.clr_map,
            rels,
            shapes: data.shapes.into_iter().filter(|s| s.ph.is_none()).collect(),
            show_master_shapes: data.show_master_shapes,
        };
        self.layouts.insert(part.to_owned(), layout);
        Ok(())
    }

    fn master<R: Read + Seek>(&mut self, zip: &mut ZipArchive<R>, part: &str, budget: &Budget) -> Result<()> {
        if self.masters.contains_key(part) {
            return Ok(());
        }
        let mut caps = Caps::new();
        let data = match read_entry(zip, part, limits::MAX_SLIDE_XML_BYTES)? {
            Some(xml) => read_part(&xml, budget, &mut caps)?,
            None => Part::default(),
        };
        let rels = rels(zip, part, budget)?;
        let theme = match rel_of(&rels, "/theme").map(|r| r.target.clone()) {
            Some(t) => match read_entry(zip, &t, limits::MAX_SLIDE_XML_BYTES)? {
                Some(xml) => read_theme(&xml, budget)?,
                None => read_theme(b"", budget)?,
            },
            None => read_theme(b"", budget)?,
        };
        let mut palette = Palette::new(theme);
        if let Some(map) = data.clr_map {
            palette.map = map;
        }
        let master = Master {
            palette,
            text_styles: data.text_styles.unwrap_or_default(),
            placements: placements(&data.shapes),
            background: data.background,
            rels,
            shapes: data.shapes.into_iter().filter(|s| s.ph.is_none()).collect(),
        };
        self.masters.insert(part.to_owned(), master);
        Ok(())
    }
}

/// The deck's default text style (presentation.xml), for text boxes.
fn read_presentation(xml: &[u8], budget: &Budget) -> Result<((u32, u32), Vec<String>, Levels)> {
    let (mut width, mut height) = DEFAULT_SIZE;
    let mut order = Vec::new();
    let mut defaults = Levels::default();
    let mut r = XmlReader::new(xml, budget);
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "sldSz" => {
                let dim = |n| num(&attrs, n).filter(|v| (1.0..=1.0e9).contains(v)).map(|v| v as u32);
                if let (Some(w), Some(h)) = (dim("cx"), dim("cy")) {
                    (width, height) = (w, h);
                }
            }
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "sldId" => {
                if let Some(id) = attr(&attrs, "r:id") {
                    order.push(id.to_owned());
                }
            }
            Ev::Start { name, .. } if name == "defaultTextStyle" => defaults = read_levels(&mut r)?,
            Ev::Eof => return Ok(((width, height), order, defaults)),
            _ => {}
        }
    }
}

pub fn read<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<PptxOut> {
    let mut caps = Caps::new();
    let pres = "ppt/presentation.xml";
    let xml = read_entry(zip, pres, limits::MAX_SLIDE_XML_BYTES)?.ok_or(DocError::Corrupt("pptx presentation"))?;
    let ((width, height), order, defaults) = read_presentation(&xml, budget)?;
    let pres_rels = rels(zip, pres, budget)?;
    let size = (f64::from(width), f64::from(height));
    let fallback_palette = Palette::new(read_theme(b"", budget)?);
    let no_styles = TextStyles::default();

    let mut deck = Deck { layouts: HashMap::new(), masters: HashMap::new() };
    let mut slides = Vec::new();
    let mut info = DocInfo::default();
    for (i, id) in order.iter().enumerate() {
        if slides.len() >= limits::MAX_SLIDES {
            caps.truncated = true;
            break;
        }
        budget.check()?;
        let number = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let Some(part) = pres_rels.iter().find(|r| &r.id == id).map(|r| r.target.clone()) else { continue };
        let Some(xml) = read_entry(zip, &part, limits::MAX_SLIDE_XML_BYTES)? else { continue };
        let slide = read_part(&xml, budget, &mut caps)?;
        let slide_rels = rels(zip, &part, budget)?;

        let layout_part = rel_of(&slide_rels, "/slideLayout").map(|r| r.target.clone());
        if let Some(l) = &layout_part {
            deck.layout(zip, l, budget)?;
        }
        let layout = layout_part.as_ref().and_then(|l| deck.layouts.get(l));
        let master = layout.and_then(|l| l.master.as_ref()).and_then(|m| deck.masters.get(m));

        // Colour mapping: the slide's override, else the layout's, else the master's.
        let base_palette = master.map_or(&fallback_palette, |m| &m.palette);
        let palette = base_palette.with_map(slide.clr_map.as_ref().or(layout.and_then(|l| l.clr_map.as_ref())));
        let styles = master.map_or(&no_styles, |m| &m.text_styles);
        let no_place: &[Placement] = &[];

        let bg = [
            slide.background.as_ref().and_then(|f| background(&palette, &slide_rels, f)),
            layout.and_then(|l| l.background.as_ref().and_then(|f| background(&palette, &l.rels, f))),
            master.and_then(|m| m.background.as_ref().and_then(|f| background(&palette, &m.rels, f))),
        ]
        .into_iter()
        .flatten()
        .next();
        let (background, background_media) = bg.unwrap_or_else(|| (hex(palette.role("bg1")), None));

        let mut shapes = Vec::new();
        let show_master = slide.show_master_shapes && layout.is_none_or(|l| l.show_master_shapes);
        // The master's and layout's own shapes sit behind the slide's.
        if let Some(m) = master.filter(|_| show_master) {
            let scope = Scope { palette: &palette, styles, defaults: &styles.other, layout: no_place, master: no_place, rels: &m.rels, size };
            shapes.extend(m.shapes.iter().filter_map(|s| scope.build(s.clone())));
        }
        if let Some(l) = layout.filter(|_| slide.show_master_shapes) {
            let scope = Scope { palette: &palette, styles, defaults: &styles.other, layout: no_place, master: no_place, rels: &l.rels, size };
            shapes.extend(l.shapes.iter().filter_map(|s| scope.build(s.clone())));
        }
        let scope = Scope {
            palette: &palette,
            styles,
            defaults: &defaults,
            layout: layout.map_or(no_place, |l| &l.placements),
            master: master.map_or(no_place, |m| &m.placements),
            rels: &slide_rels,
            size,
        };
        shapes.extend(slide.shapes.into_iter().filter_map(|s| scope.build(s)));
        if shapes.len() > limits::MAX_SHAPES_PER_SLIDE {
            shapes.truncate(limits::MAX_SHAPES_PER_SLIDE);
            caps.truncated = true;
        }

        // Speaker notes: the notes page's body text.
        if let Some(notes) = rel_of(&slide_rels, "/notesSlide").map(|r| r.target.clone())
            && info.speaker_notes.len() < limits::MAX_INFO_ITEMS
            && let Some(xml) = read_entry(zip, &notes, limits::MAX_SLIDE_XML_BYTES)?
        {
            let part = read_part(&xml, budget, &mut caps)?;
            let text = part
                .shapes
                .iter()
                .filter_map(|s| match (&s.ph, &s.kind) {
                    (Some(ph), RawKind::Text(body)) if ph.kind == "body" => Some(body.plain_text()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            if !text.trim().is_empty() {
                info.speaker_notes.push(SpeakerNote { slide: number, text: clip(text.trim(), limits::MAX_INFO_CHARS) });
            }
        }
        if slide.hidden {
            info.hidden_slides.push(number);
        }
        let text_color = hex(palette.role("tx1"));
        slides.push(Slide { number, hidden: slide.hidden, background, background_media, text_color, shapes });
    }

    Ok(PptxOut { document: Document::Slides { width, height, slides, truncated: caps.truncated }, info })
}

const PICTURE_TYPES: [&str; 6] = ["png", "jpg", "jpeg", "jfif", "gif", "webp"];

fn is_picture_name(name: &str) -> bool {
    name.starts_with("ppt/media/")
        && !name.contains("..")
        && name.rsplit_once('.').is_some_and(|(_, ext)| PICTURE_TYPES.contains(&ext.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relationship_targets_stay_inside_the_package() {
        assert_eq!(resolve("ppt/slides/slide1.xml", "../media/image1.png").as_deref(), Some("ppt/media/image1.png"));
        assert_eq!(resolve("ppt/presentation.xml", "slides/slide2.xml").as_deref(), Some("ppt/slides/slide2.xml"));
        assert_eq!(resolve("ppt/slides/slide1.xml", "/ppt/media/a.png").as_deref(), Some("ppt/media/a.png"));
        assert_eq!(resolve("ppt/slides/slide1.xml", "../../../etc/passwd"), None);
        assert!(!is_picture_name("ppt/media/../../x.png"));
        assert!(!is_picture_name("ppt/media/image1.emf"));
        assert!(is_picture_name("ppt/media/image1.PNG"));
    }

    #[test]
    fn placeholders_match_by_index_then_role() {
        let place = |kind: &str, idx: Option<&str>, x| Placement {
            ph: Ph { kind: kind.into(), idx: idx.map(Into::into) },
            rect: Some(Rect { x, y: 0.0, w: 1.0, h: 1.0 }),
            anchor: None,
            levels: Levels::default(),
        };
        let layout = vec![place("body", Some("1"), 10.0)];
        let master = vec![place("title", None, 20.0), place("body", None, 30.0)];
        let body = Ph { kind: "obj".into(), idx: Some("1".into()) };
        let (l, m) = matching(&body, &layout, &master);
        assert_eq!(l.and_then(|p| p.rect).map(|r| r.x), Some(10.0));
        assert_eq!(m.and_then(|p| p.rect).map(|r| r.x), Some(30.0));
        let title = Ph { kind: "ctrTitle".into(), idx: None };
        let (l, m) = matching(&title, &layout, &master);
        assert!(l.is_none());
        assert_eq!(m.and_then(|p| p.rect).map(|r| r.x), Some(20.0));
        let footer = Ph { kind: "ftr".into(), idx: None };
        assert!((default_rect(&footer, (100.0, 100.0)).y - 92.0).abs() < 1e-9);
    }

    #[test]
    fn theme_colours_roles_and_modifiers() {
        let mut theme: HashMap<String, [u8; 3]> = DEFAULT_THEME.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
        theme.insert("dk2".into(), [0x1f, 0x4e, 0x79]);
        let mut p = Palette::new(theme);
        assert_eq!(hex(p.role("tx1")), "#000000");
        // A dark master maps text onto the light slot.
        p.map = [("tx1".to_owned(), "lt1".to_owned()), ("bg1".to_owned(), "dk2".to_owned())].into_iter().collect();
        assert_eq!(hex(p.role("tx1")), "#ffffff");
        assert_eq!(hex(p.role("bg1")), "#1f4e79");
        let darker = RawColor { base: Base::Rgb([255, 255, 255]), mods: vec![("lumMod".into(), 0.5)] };
        assert_eq!(p.hex(&darker).as_deref(), Some("#808080"));
        let lighter = RawColor { base: Base::Rgb([0, 0, 0]), mods: vec![("lumMod".into(), 0.75), ("lumOff".into(), 0.25)] };
        assert_eq!(p.hex(&lighter).as_deref(), Some("#404040"));
        assert_eq!(hex3("zzzzzz"), None);
    }
}
