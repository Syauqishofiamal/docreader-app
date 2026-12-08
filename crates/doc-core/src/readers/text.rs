//! Plain text, JSON, XML (shown as text) and Markdown (rendered to blocks).
//! Markdown's raw HTML is dropped, never passed through.

use std::io::Read;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::budget::{Budget, Ticker};
use crate::detect::Format;
use crate::error::Result;
use crate::limits;
use crate::model::{Block, Document, Run, push_run, runs_are_blank};

/// Reads up to `MAX_TEXT_SHOWN_BYTES`, cut on a character boundary.
pub fn read_capped<R: Read>(input: R, budget: &Budget) -> Result<(String, bool)> {
    let cap = limits::MAX_TEXT_SHOWN_BYTES;
    let mut bytes = Vec::new();
    let mut limited = input.take(cap + 1);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        budget.check()?;
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(buf.get(..n).unwrap_or_default());
    }
    let truncated = bytes.len() as u64 > cap;
    bytes.truncate(usize::try_from(cap).unwrap_or(usize::MAX));
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        bytes = rest.to_vec();
    }
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => {
            let err = e.utf8_error();
            let mut b = e.into_bytes();
            // A character cut in half at the cap: drop the partial bytes.
            if truncated && err.error_len().is_none() {
                b.truncate(err.valid_up_to());
            }
            String::from_utf8_lossy(&b).into_owned()
        }
    };
    Ok((text, truncated))
}

pub fn read<R: Read>(input: R, format: Format, budget: &Budget) -> Result<Document> {
    let (text, truncated) = read_capped(input, budget)?;
    Ok(match format {
        Format::Markdown => markdown(&text, truncated, budget)?,
        Format::Json => {
            let pretty = if truncated {
                None
            } else {
                // serde_json limits nesting depth (128) and errors instead of overflowing.
                serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| serde_json::to_string_pretty(&v).ok())
                    .filter(|p| p.len() as u64 <= limits::MAX_TEXT_SHOWN_BYTES * 2)
            };
            Document::Text { content: pretty.unwrap_or(text), kind_of_text: "json", truncated }
        }
        Format::Xml => Document::Text { content: text, kind_of_text: "xml", truncated },
        _ => Document::Text { content: text, kind_of_text: "text", truncated },
    })
}

#[derive(Default)]
struct ListFrame {
    ordered: bool,
    items: Vec<Vec<Run>>,
}

fn markdown(text: &str, mut truncated: bool, budget: &Budget) -> Result<Document> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let mut ticker = Ticker::new(budget, 4096);

    let mut blocks: Vec<Block> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let (mut bold, mut italic) = (0u32, 0u32);
    let mut heading: Option<u8> = None;
    let mut lists: Vec<ListFrame> = Vec::new();
    let mut table: Option<Vec<Vec<Vec<Run>>>> = None;
    let mut row: Vec<Vec<Run>> = Vec::new();
    let mut kept: usize = 0;

    for ev in Parser::new_ext(text, opts) {
        ticker.tick()?;
        if blocks.len() >= limits::MAX_BLOCKS || kept >= limits::MAX_FLOW_TEXT_BYTES {
            truncated = true;
            break;
        }
        match ev {
            Event::Start(Tag::Heading { level, .. }) => heading = Some(level as u8),
            Event::End(TagEnd::Heading(_)) => {
                let level = heading.take().unwrap_or(1);
                let r = std::mem::take(&mut runs);
                if !runs_are_blank(&r) {
                    blocks.push(Block::Heading { level, runs: r });
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::CodeBlock | TagEnd::BlockQuote(_)) => {
                if lists.is_empty() && table.is_none() {
                    let r = std::mem::take(&mut runs);
                    if !runs_are_blank(&r) {
                        blocks.push(Block::Paragraph { runs: r });
                    }
                } else {
                    push_run(&mut runs, " ", false, false);
                }
            }
            Event::Start(Tag::List(start)) => {
                // A nested list continues the outer one; keep what the item said so far.
                if let Some(outer) = lists.last_mut() {
                    let r = std::mem::take(&mut runs);
                    if !runs_are_blank(&r) {
                        outer.items.push(r);
                    }
                }
                lists.push(ListFrame { ordered: start.is_some(), items: Vec::new() });
            }
            Event::End(TagEnd::Item) => {
                let mut r = std::mem::take(&mut runs);
                let nested = lists.len() > 1;
                if let Some(frame) = lists.last_mut()
                    && !runs_are_blank(&r)
                {
                    if nested && let Some(first) = r.first_mut() {
                        first.text.insert_str(0, "– ");
                    }
                    frame.items.push(r);
                }
            }
            Event::End(TagEnd::List(_)) => {
                if let Some(frame) = lists.pop() {
                    match lists.last_mut() {
                        Some(outer) => outer.items.extend(frame.items),
                        None => blocks.push(Block::List { ordered: frame.ordered, items: frame.items }),
                    }
                }
            }
            Event::Start(Tag::Table(_)) => table = Some(Vec::new()),
            Event::Start(Tag::TableHead | Tag::TableRow) => row.clear(),
            Event::End(TagEnd::TableCell) => row.push(std::mem::take(&mut runs)),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if let Some(t) = table.as_mut() {
                    t.push(std::mem::take(&mut row));
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(rows) = table.take() {
                    blocks.push(Block::Table { rows, widths: Vec::new(), cells: Vec::new() });
                }
            }
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Text(t) | Event::Code(t) => {
                kept += t.len();
                push_run(&mut runs, &t, bold > 0, italic > 0);
            }
            Event::SoftBreak => push_run(&mut runs, " ", bold > 0, italic > 0),
            Event::HardBreak => push_run(&mut runs, "\n", bold > 0, italic > 0),
            Event::TaskListMarker(done) => push_run(&mut runs, if done { "☑ " } else { "☐ " }, false, false),
            // Raw HTML is never rendered.
            Event::Html(_) | Event::InlineHtml(_) => {}
            _ => {}
        }
    }
    if !runs_are_blank(&runs) {
        blocks.push(Block::Paragraph { runs });
    }
    Ok(Document::Flow { blocks, truncated })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use std::time::Duration;

    #[test]
    fn markdown_blocks() {
        let b = Budget::new(Duration::from_secs(5));
        let md = "# Title\n\nSome **bold** and *it*.\n\n- a\n- b\n\n1. x\n\n<script>alert(1)</script>\n";
        let Document::Flow { blocks, .. } = markdown(md, false, &b).unwrap() else { unreachable!() };
        assert!(matches!(&blocks[0], Block::Heading { level: 1, .. }));
        let Block::Paragraph { runs } = &blocks[1] else { unreachable!() };
        assert!(runs.iter().any(|r| r.bold && r.text == "bold"));
        assert!(matches!(&blocks[2], Block::List { ordered: false, items } if items.len() == 2));
        assert!(matches!(&blocks[3], Block::List { ordered: true, .. }));
        let all = format!("{blocks:?}");
        assert!(!all.contains("script"), "raw HTML must be dropped");
    }
}
