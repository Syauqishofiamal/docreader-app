//! Safe XML reading shared by the Word, ODS and property readers.
//! - Any DOCTYPE is refused, so no DTD or external entity is ever processed.
//! - Only the five built-in entities and numeric character references are
//!   resolved; anything else is dropped. Nothing is ever fetched.
//! - Nesting depth is capped.
//! - E-book chapters (XHTML) are read in a lenient mode: their DOCTYPE is
//!   skipped (never processed), common HTML entity names such as &nbsp; are
//!   known, and end tags need not match.

use std::io::BufRead;

use quick_xml::Reader;
use quick_xml::events::{BytesRef, BytesStart, Event};

use crate::budget::{Budget, Ticker};
use crate::error::{DocError, Result};
use crate::limits;

pub struct XmlReader<'b, R: BufRead> {
    reader: Reader<R>,
    buf: Vec<u8>,
    depth: usize,
    ticker: Ticker<'b>,
    html: bool,
}

/// One XML event, already converted to owned, safe values.
pub enum Ev {
    Start { name: String, attrs: Vec<(String, String)> },
    Empty { name: String, attrs: Vec<(String, String)> },
    End { name: String },
    Text(String),
    Eof,
}

impl<'b, R: BufRead> XmlReader<'b, R> {
    pub fn new(inner: R, budget: &'b Budget) -> Self {
        let mut reader = Reader::from_reader(inner);
        let cfg = reader.config_mut();
        cfg.trim_text(false);
        cfg.check_end_names = true;
        XmlReader { reader, buf: Vec::with_capacity(4096), depth: 0, ticker: Ticker::new(budget, 4096), html: false }
    }

    /// For XHTML: the DOCTYPE is skipped, HTML entity names are known, and
    /// mismatched end tags are allowed (callers track nesting themselves).
    pub fn xhtml(inner: R, budget: &'b Budget) -> Self {
        let mut r = XmlReader::new(inner, budget);
        r.reader.config_mut().check_end_names = false;
        r.html = true;
        r
    }

    pub fn next(&mut self) -> Result<Ev> {
        loop {
            self.ticker.tick()?;
            self.buf.clear();
            let ev = self.reader.read_event_into(&mut self.buf).map_err(|_| DocError::Corrupt("xml"))?;
            return Ok(match ev {
                Event::Start(e) => {
                    self.depth += 1;
                    if self.depth > limits::MAX_XML_DEPTH {
                        return Err(DocError::Corrupt("xml nested too deeply"));
                    }
                    Ev::Start { name: local(&e), attrs: attrs(&e) }
                }
                Event::Empty(e) => Ev::Empty { name: local(&e), attrs: attrs(&e) },
                Event::End(e) => {
                    self.depth = self.depth.saturating_sub(1);
                    Ev::End { name: e.local_name().as_ref().to_owned() }
                }
                Event::Text(t) => Ev::Text(t.xml_content(quick_xml::XmlVersion::Implicit1_0).into_owned()),
                Event::CData(c) => Ev::Text(c.into_inner().into_owned()),
                Event::GeneralRef(r) => match resolve_ref(&r) {
                    Some(s) => Ev::Text(s),
                    None if self.html => match html_entity(r.as_ref()) {
                        Some(c) => Ev::Text(c.to_string()),
                        None => continue,
                    },
                    None => continue,
                },
                // Skipped unread in XHTML: its entity declarations are never used.
                Event::DocType(_) if self.html => continue,
                Event::DocType(_) => return Err(DocError::Corrupt("xml doctype not allowed")),
                Event::Eof => Ev::Eof,
                Event::Decl(_) | Event::PI(_) | Event::Comment(_) => continue,
            });
        }
    }

    /// Skips everything up to and including the end of the element just started.
    pub fn skip_element(&mut self) -> Result<()> {
        let mut level = 1usize;
        while level > 0 {
            match self.next()? {
                Ev::Start { .. } => level += 1,
                Ev::End { .. } => level -= 1,
                Ev::Eof => return Err(DocError::Corrupt("xml ended early")),
                _ => {}
            }
        }
        Ok(())
    }
}

fn local(e: &BytesStart<'_>) -> String {
    e.local_name().as_ref().to_owned()
}

/// Attributes as (local name, value). A prefixed attribute is also listed
/// under its full name ("r:id"), for elements where the local names clash
/// (`<p:sldId id="256" r:id="rId2"/>`). Values with unknown entities keep the raw text.
fn attrs(e: &BytesStart<'_>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for a in e.attributes().with_checks(false).filter_map(|a| a.ok()) {
        let local = a.key.local_name().as_ref().to_owned();
        let full = a.key.as_ref().to_owned();
        let value = match a.normalized_value(quick_xml::XmlVersion::Implicit1_0) {
            Ok(v) => v.into_owned(),
            Err(_) => a.value.clone().into_owned(),
        };
        if full != local {
            out.push((full, value.clone()));
        }
        out.push((local, value));
    }
    out
}

fn resolve_ref(r: &BytesRef<'_>) -> Option<String> {
    if r.is_char_ref() {
        return r.resolve_char_ref().ok().flatten().map(String::from);
    }
    let name: &str = r.as_ref();
    Some(
        match name {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            _ => return None,
        }
        .to_owned(),
    )
}

/// HTML 4's Latin-1 entity names, for U+00A0 to U+00FF in order.
const LATIN1: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf", "laquo", "not", "shy",
    "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro", "para", "middot", "cedil", "sup1", "ordm",
    "raquo", "frac14", "frac12", "frac34", "iquest", "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig",
    "Ccedil", "Egrave", "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve",
    "Oacute", "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute", "THORN",
    "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil", "egrave", "eacute", "ecirc",
    "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde", "ograve", "oacute", "ocirc", "otilde", "ouml",
    "divide", "oslash", "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
];

/// Other HTML entity names common in e-books.
const HTML_OTHER: [(&str, char); 44] = [
    ("OElig", 'Œ'), ("oelig", 'œ'), ("Scaron", 'Š'), ("scaron", 'š'), ("Yuml", 'Ÿ'), ("fnof", 'ƒ'),
    ("circ", 'ˆ'), ("tilde", '˜'), ("ensp", '\u{2002}'), ("emsp", '\u{2003}'), ("thinsp", '\u{2009}'),
    ("zwnj", '\u{200C}'), ("zwj", '\u{200D}'), ("lrm", '\u{200E}'), ("rlm", '\u{200F}'), ("ndash", '–'),
    ("mdash", '—'), ("lsquo", '‘'), ("rsquo", '’'), ("sbquo", '‚'), ("ldquo", '“'), ("rdquo", '”'),
    ("bdquo", '„'), ("dagger", '†'), ("Dagger", '‡'), ("bull", '•'), ("hellip", '…'), ("permil", '‰'),
    ("prime", '′'), ("Prime", '″'), ("lsaquo", '‹'), ("rsaquo", '›'), ("euro", '€'), ("trade", '™'),
    ("larr", '←'), ("uarr", '↑'), ("rarr", '→'), ("darr", '↓'), ("harr", '↔'), ("minus", '−'),
    ("le", '≤'), ("ge", '≥'), ("ne", '≠'), ("infin", '∞'),
];

fn html_entity(name: &str) -> Option<char> {
    if let Some(i) = LATIN1.iter().position(|n| *n == name) {
        return char::from_u32(0xA0 + u32::try_from(i).ok()?);
    }
    HTML_OTHER.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// Reads Office document properties (docProps/core.xml and app.xml).
pub mod props {
    use super::*;
    use crate::model::{DocInfo, clip};

    pub fn read_core(xml: &[u8], info: &mut DocInfo, budget: &Budget) -> Result<()> {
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
                    if current.is_some() && text.len() < limits::MAX_INFO_CHARS * 4 {
                        text.push_str(&t);
                    }
                }
                Ev::End { name } => {
                    if current.as_deref() == Some(name.as_str()) {
                        let v = clip(text.trim(), limits::MAX_INFO_CHARS);
                        let v = (!v.is_empty()).then_some(v);
                        match name.as_str() {
                            "title" => info.title = v,
                            "creator" => info.author = v,
                            "lastModifiedBy" => info.last_modified_by = v,
                            "created" => info.created = v,
                            "modified" => info.modified = v,
                            "Application" => info.application = v,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(xml: &str, html: bool) -> Result<String> {
        let budget = Budget::new(std::time::Duration::from_secs(5));
        let mut r = if html { XmlReader::xhtml(xml.as_bytes(), &budget) } else { XmlReader::new(xml.as_bytes(), &budget) };
        let mut out = String::new();
        loop {
            match r.next()? {
                Ev::Text(t) => out.push_str(&t),
                Ev::Eof => return Ok(out),
                _ => {}
            }
        }
    }

    #[test]
    fn xhtml_mode_skips_doctype_and_knows_html_entities() {
        let doc = "<!DOCTYPE html><html><p>a&nbsp;b &eacute;&mdash;&amp;&bogus;</p></html>";
        assert!(texts(doc, false).is_err(), "office XML refuses any DOCTYPE");
        assert_eq!(texts(doc, true).ok().as_deref(), Some("a\u{a0}b é—&"));
        assert_eq!(html_entity("yuml"), Some('ÿ'));
        // An entity declared in the DOCTYPE is never expanded.
        let xxe = "<!DOCTYPE d [<!ENTITY x SYSTEM \"http://example.invalid/\">]><p>[&x;]</p>";
        assert_eq!(texts(xxe, true).ok().as_deref(), Some("[]"));
    }
}
