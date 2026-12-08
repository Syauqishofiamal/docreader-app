//! E-books (.epub): the chapters in reading order (the spine), as one flowing
//! document, with the book's pictures and its title, author and dates.
//!
//! Books with copy protection (DRM) can't be read and say so; the font
//! scrambling some books use is not protection and is ignored. Scripts in
//! chapters are never run, and links never leave the book.

use std::collections::HashMap;
use std::io::{Read, Seek};

use zip::ZipArchive;

use crate::budget::Budget;
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{Block, DocInfo, Document, clip};
use crate::readers::flow::Flow;
use crate::readers::html;
use crate::xml::{Ev, XmlReader, attr};
use crate::zipguard::{percent_decode, read_entry, resolve_target};

pub struct EpubOut {
    pub document: Document,
    pub info: DocInfo,
}

/// The font-scrambling methods e-books use (IDPF and Adobe); anything else is real encryption.
const FONT_OBFUSCATION: [&str; 2] = ["http://www.idpf.org/2008/embedding", "http://ns.adobe.com/pdf/enc#RC"];
const CHAPTER_TYPES: [&str; 4] = ["application/xhtml+xml", "text/html", "application/xml", "image/svg+xml"];
const SMALL_PART: u64 = 4 * 1024 * 1024;

struct Item {
    path: String,
    media_type: String,
}

#[derive(Default)]
struct Package {
    title: Option<String>,
    creator: Option<String>,
    date: Option<String>,
    modified: Option<String>,
    items: HashMap<String, Item>,
    spine: Vec<String>,
    cover_id: Option<String>,
    cover_path: Option<String>,
}

/// META-INF/container.xml names the package document.
fn package_path(xml: &[u8], budget: &Budget) -> Result<Option<String>> {
    let mut r = XmlReader::new(xml, budget);
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "rootfile" => {
                if let Some(p) = attr(&attrs, "full-path").map(|p| percent_decode(p.trim_start_matches('/')))
                    && !p.is_empty()
                    && !p.contains("..")
                {
                    return Ok(Some(p));
                }
            }
            Ev::Eof => return Ok(None),
            _ => {}
        }
    }
}

/// Whether META-INF/encryption.xml encrypts anything with real encryption.
fn is_protected(xml: &[u8], budget: &Budget) -> Result<bool> {
    let mut r = XmlReader::new(xml, budget);
    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "EncryptionMethod" => {
                let method = attr(&attrs, "Algorithm").unwrap_or_default();
                if !FONT_OBFUSCATION.contains(&method) {
                    return Ok(true);
                }
            }
            Ev::Eof => return Ok(false),
            _ => {}
        }
    }
}

fn read_package(xml: &[u8], opf_path: &str, budget: &Budget) -> Result<Package> {
    let mut r = XmlReader::new(xml, budget);
    let mut pkg = Package::default();
    let mut field: Option<String> = None;
    let mut text = String::new();
    loop {
        match r.next()? {
            Ev::Start { name, attrs } => match name.as_str() {
                "item" | "itemref" => add_entry(&mut pkg, &name, &attrs, opf_path),
                "meta" if attr(&attrs, "name") == Some("cover") => add_entry(&mut pkg, &name, &attrs, opf_path),
                "title" | "creator" | "date" => {
                    field = Some(name);
                    text.clear();
                }
                "meta" if attr(&attrs, "property") == Some("dcterms:modified") => {
                    field = Some("modified".into());
                    text.clear();
                }
                _ => {}
            },
            Ev::Text(t) => {
                if field.is_some() && text.len() < limits::MAX_INFO_CHARS * 2 {
                    text.push_str(&t);
                }
            }
            Ev::End { .. } => {
                if let Some(f) = field.take() {
                    let v = Some(clip(text.trim(), limits::MAX_INFO_CHARS)).filter(|v| !v.is_empty());
                    let slot = match f.as_str() {
                        "title" => &mut pkg.title,
                        "creator" => &mut pkg.creator,
                        "date" => &mut pkg.date,
                        _ => &mut pkg.modified,
                    };
                    if slot.is_none() {
                        *slot = v;
                    }
                }
            }
            Ev::Empty { name, attrs } => add_entry(&mut pkg, &name, &attrs, opf_path),
            Ev::Eof => return Ok(pkg),
        }
    }
}

/// A manifest item, a spine entry or the cover's name.
fn add_entry(pkg: &mut Package, name: &str, attrs: &[(String, String)], opf_path: &str) {
    match name {
        "item" if pkg.items.len() < limits::MAX_ZIP_ENTRIES => {
            let (Some(id), Some(href)) = (attr(attrs, "id"), attr(attrs, "href")) else { return };
            let Some(path) = resolve_target(opf_path, &percent_decode(href)) else { return };
            let media_type = attr(attrs, "media-type").unwrap_or_default().to_ascii_lowercase();
            if attr(attrs, "properties").is_some_and(|p| p.split_whitespace().any(|p| p == "cover-image")) {
                pkg.cover_path = Some(path.clone());
            }
            pkg.items.insert(id.to_owned(), Item { path, media_type });
        }
        "itemref" if pkg.spine.len() < limits::MAX_CHAPTERS => {
            if let Some(id) = attr(attrs, "idref") {
                pkg.spine.push(id.to_owned());
            }
        }
        "meta" if attr(attrs, "name") == Some("cover") => pkg.cover_id = attr(attrs, "content").map(str::to_owned),
        _ => {}
    }
}

fn is_picture(media_type: &str) -> bool {
    matches!(media_type, "image/jpeg" | "image/png" | "image/gif" | "image/webp")
}

pub fn read<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<EpubOut> {
    let container = read_entry(zip, "META-INF/container.xml", SMALL_PART)?.ok_or(DocError::Corrupt("epub container"))?;
    let opf_path = package_path(&container, budget)?.ok_or(DocError::Corrupt("epub package path"))?;
    if let Some(enc) = read_entry(zip, "META-INF/encryption.xml", SMALL_PART)?
        && is_protected(&enc, budget)?
    {
        return Err(DocError::Encrypted);
    }
    let opf = read_entry(zip, &opf_path, limits::MAX_PART_XML_BYTES)?.ok_or(DocError::Corrupt("epub package"))?;
    let pkg = read_package(&opf, &opf_path, budget)?;

    let mut flow = Flow::new();
    let mut chapters = 0usize;
    for id in &pkg.spine {
        let Some(item) = pkg.items.get(id) else { continue };
        if !CHAPTER_TYPES.contains(&item.media_type.as_str()) {
            continue;
        }
        budget.check()?;
        let Some(xml) = read_entry(zip, &item.path, limits::MAX_PART_XML_BYTES)? else { continue };
        html::read_chapter(&xml, &item.path, budget, &mut flow)?;
        chapters += 1;
        if flow.truncated {
            break;
        }
    }
    if chapters == 0 {
        return Err(DocError::Corrupt("epub has no chapters"));
    }

    // The cover, when the book names one and no chapter shows a picture before the text starts.
    let cover = pkg.cover_path.clone().or_else(|| {
        let item = pkg.items.get(pkg.cover_id.as_deref()?)?;
        is_picture(&item.media_type).then(|| item.path.clone())
    });
    let starts_with_picture = matches!(flow.blocks.first(), Some(Block::Picture { .. }));
    if let Some(cover) = cover
        && !starts_with_picture
        && flow.blocks.len() < limits::MAX_BLOCKS
    {
        flow.blocks.insert(0, Block::Picture { media: cover, alt: Some("Cover".into()), width: None, height: None });
    }

    let info = DocInfo {
        title: pkg.title,
        author: pkg.creator,
        created: pkg.date,
        modified: pkg.modified,
        ..DocInfo::default()
    };
    Ok(EpubOut { document: flow.into_document(), info })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_encryption_counts_as_protection() {
        let budget = Budget::new(std::time::Duration::from_secs(5));
        let fonts = br#"<encryption><EncryptedData><EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/></EncryptedData></encryption>"#;
        assert!(!is_protected(fonts, &budget).unwrap_or(true));
        let drm = br#"<encryption><EncryptedData><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></EncryptedData></encryption>"#;
        assert!(is_protected(drm, &budget).unwrap_or(false));
    }
}
