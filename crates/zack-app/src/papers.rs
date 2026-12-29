//! Reads a document on this computer and makes the text of a wiki page from it. Word, slides, tables
//! and books go through `anydoc`, PDF through `pdf-inspector` below it, the web through
//! [`crate::document::paste`]. Nothing here asks the network.
use crate::document;
use crate::meetings;
use std::fmt::Write;
use std::path::Path;
use zack_proto::{Id, original};

/// Bytes of Markdown on one page. The server takes 256 KiB, and somebody may still write in it.
const PAGE: usize = 200 * 1024;
/// More pages than this is no document for a wiki.
const PARTS: usize = 40;

/// A document as Zack read it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Paper {
    /// The name of the file, as it is kept.
    pub name: String,
    pub title: String,
    pub md: String,
    /// The pages that are only a picture, of how many. Their words are in the file alone.
    pub pictures: (Vec<u32>, u32),
    /// The file itself. Nothing for a recording, which stays where it is.
    pub bytes: Option<Vec<u8>>,
}

/// Why a file does not become a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Zack does not read files of this kind.
    Kind,
    /// Larger than what the server keeps.
    Size,
    Gone,
    Locked,
    Broken,
    Empty,
    /// Longer than [`PARTS`] pages of the wiki.
    Long,
}
impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Self::Kind => t!("voice.why_kind"),
            Self::Size => t!("voice.why_size"),
            Self::Gone => t!("voice.why_gone"),
            Self::Locked => t!("voice.why_locked"),
            Self::Broken => t!("voice.why_broken"),
            Self::Empty => t!("voice.why_empty"),
            Self::Long => t!("voice.why_long"),
        }
    }
}

/// What a person calls the document: its file name without the ending and without underscores.
fn stem(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |x| x.0);
    let words = stem.replace('_', " ");
    let words: Vec<_> = words.split_whitespace().collect();
    words.join(" ")
}
/// The file name in a form every system can keep.
fn tame(name: &str) -> String {
    if original::is_name(name) {
        return name.into();
    }
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, "txt"));
    let mut out: String = stem
        .chars()
        .map(|c| {
            if original::is_name(&format!("a{c}")) {
                c
            } else {
                '-'
            }
        })
        .collect();
    while out.len() > 150 {
        out.pop();
    }
    let out = out.trim_start_matches('.');
    format!("{}.{end}", if out.is_empty() { "document" } else { out })
}

/// What was heard in a recording, which stays where it is.
pub fn written(name: &str, md: String) -> Paper {
    Paper {
        name: name.into(),
        title: stem(name),
        md,
        pictures: (vec![], 0),
        bytes: None,
    }
}

/// Text in whatever way it was written: UTF-8, UTF-16, or what a page of the web says about itself.
/// What says nothing and is no UTF-8 comes from an older Windows.
pub fn words(bytes: &[u8]) -> String {
    use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
    if let Some((of, skip)) = Encoding::for_bom(bytes) {
        return of
            .decode_without_bom_handling(&bytes[skip..])
            .0
            .into_owned();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    let named = head.split("charset=").nth(1).and_then(|x| {
        let x = x.trim_start_matches(['"', '\'']);
        let end = x.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
        Encoding::for_label(&x.as_bytes()[..end.unwrap_or(x.len())])
    });
    let of = named.filter(|e| *e != UTF_8).unwrap_or(WINDOWS_1252);
    of.decode_without_bom_handling(bytes).0.into_owned()
}

/// Reads a document. This takes as long as the file is large, so it never runs on the window.
pub fn read(path: &Path) -> Result<Paper, Why> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = tame(&name);
    if original::kind(&name).is_none() {
        return Err(Why::Kind);
    }
    let size = std::fs::metadata(path).map_err(|_| Why::Gone)?;
    if !size.is_file() {
        return Err(Why::Kind);
    }
    if size.len() > original::MOST as u64 {
        return Err(Why::Size);
    }
    let bytes = std::fs::read(path).map_err(|_| Why::Gone)?;
    // It may have grown since.
    if bytes.len() > original::MOST {
        return Err(Why::Size);
    }
    // A reader that stumbles over a strange file must not take the window with it.
    std::panic::catch_unwind(|| paper(name, bytes)).unwrap_or(Err(Why::Broken))
}
fn paper(name: String, bytes: Vec<u8>) -> Result<Paper, Why> {
    let end = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase());
    let mut title = stem(&name);
    let mut pictures = (vec![], 0);
    let md = match end.as_deref().unwrap_or_default() {
        "pdf" => {
            let read = pdf_inspector::process_pdf_mem(&bytes).map_err(pdf)?;
            let mut without = read.pages_needing_ocr;
            if !without.is_empty() {
                // The first look also names short pages and pages with large pictures.
                let ask: Vec<u32> = without.iter().map(|p| p.saturating_sub(1)).collect();
                let look = pdf_inspector::extract_pages_markdown_mem(&bytes, Some(&ask));
                without = look.map_err(pdf)?.pages_needing_ocr;
            }
            pictures = (without, read.page_count);
            match read.markdown.filter(|m| !m.trim().is_empty()) {
                Some(md) => md,
                // Beside scanned pages it may give up on all of them. Page by page it does not.
                None => {
                    let all = pdf_inspector::extract_pages_markdown_mem(&bytes, None);
                    let all = all.map_err(pdf)?.pages.into_iter().map(|p| p.markdown);
                    all.collect::<Vec<_>>().join("\n\n")
                }
            }
        }
        "md" | "markdown" => {
            let text = words(&bytes).replace("\r\n", "\n");
            let (own, rest) = headed(unfronted(&text));
            title = own.map_or(title, Into::into);
            rest.into()
        }
        "html" | "htm" => {
            let html = words(&bytes);
            title = named(&html).unwrap_or(title);
            document::paste::markdown(&html, "")
        }
        "txt" | "vtt" | "srt" => {
            let text = words(&bytes).replace("\r\n", "\n");
            meetings::transcript(&text).unwrap_or(text)
        }
        _ => {
            let format = anydoc::Format::from_bytes(&bytes);
            let format =
                format.or_else(|| anydoc::Format::from_extension(&end.unwrap_or_default()));
            let md = anydoc::to_markdown_bytes(&bytes, format).map_err(|e| match e {
                anydoc::ConvertError::Encrypted => Why::Locked,
                anydoc::ConvertError::ResourceLimit { .. } => Why::Long,
                anydoc::ConvertError::Unsupported(_) => Why::Kind,
                _ => Why::Broken,
            })?;
            meetings::transcript(&md).unwrap_or(md)
        }
    };
    if md.trim().is_empty() && pictures.0.is_empty() {
        return Err(Why::Empty);
    }
    if md.len() > PAGE * PARTS {
        return Err(Why::Long);
    }
    Ok(Paper {
        name,
        title,
        md: md.trim().into(),
        pictures,
        bytes: Some(bytes),
    })
}
fn pdf(e: pdf_inspector::PdfError) -> Why {
    match e {
        pdf_inspector::PdfError::Encrypted => Why::Locked,
        _ => Why::Broken,
    }
}
/// Without the fields some editors write above the text.
fn unfronted(md: &str) -> &str {
    let body = md.strip_prefix("---\n");
    let end = body.and_then(|b| Some((b, b.find("\n---\n")?)));
    // Between two lines of a text stand words, and no list of fields.
    let field = |l: &str| l.contains(':') || l.starts_with([' ', '-', '#']) || l.is_empty();
    match end {
        Some((b, n)) if b[..n].lines().all(field) => b[n + 5..].trim_start_matches('\n'),
        _ => md,
    }
}
/// The heading a text begins with is its title, and stands above the page already.
fn headed(md: &str) -> (Option<&str>, &str) {
    let body = md.trim_start_matches('\n');
    let (line, rest) = body.split_once('\n').unwrap_or((body, ""));
    match line.strip_prefix("# ").map(str::trim) {
        Some(t) if !t.is_empty() && t.len() <= 200 => (Some(t), rest),
        _ => (None, md),
    }
}
fn named(html: &str) -> Option<String> {
    let low = html.to_ascii_lowercase();
    let at = low.find("<title")?;
    let from = at + low[at..].find('>')? + 1;
    let to = from + low[from..].find("</title")?;
    let words = document::paste::markdown(&format!("<p>{}</p>", &html[from..to]), "");
    let words: Vec<_> = words.split_whitespace().collect();
    let words = words.join(" ");
    (!words.is_empty() && words.len() <= 200).then_some(words)
}

/// "3 MB", the way a person reads it.
pub fn size(bytes: u64) -> String {
    let kb = bytes.div_ceil(1024);
    match kb {
        0..1024 => format!("{kb} KB"),
        _ => {
            let mb = format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0));
            mb.replace('.', t!("voice.decimal_point"))
        }
    }
}
/// "1, 3–5"
fn ranges(pages: &[u32]) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < pages.len() {
        let mut to = at;
        while to + 1 < pages.len() && pages[to + 1] == pages[to] + 1 {
            to += 1;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        let _ = match to - at {
            0 => write!(out, "{}", pages[at]),
            _ => write!(out, "{}–{}", pages[at], pages[to]),
        };
        at = to + 1;
    }
    out
}
impl Paper {
    /// What nobody can search for, because it is only a picture in the file.
    pub fn missing(&self) -> Option<String> {
        let (pages, all) = &self.pictures;
        match pages.len() {
            0 => None,
            n if n as u32 >= *all => Some(t!("voice.scan").into()),
            1 => Some(t!("voice.one_picture", n = pages[0])),
            _ => Some(t!("voice.some_pictures", n = ranges(pages))),
        }
    }
    /// The text of the page with this ID, and of those below it when one cannot hold it all.
    pub fn pages(&self, page: Id) -> Vec<String> {
        let mut head = String::new();
        if let Some(bytes) = &self.bytes {
            let name = self.name.replace(['[', ']'], "");
            let size = size(bytes.len() as u64);
            let _ = write!(head, "[{name}]({}) · {size}", original::path(page));
        }
        if let Some(m) = self.missing() {
            let _ = write!(head, "\n\n> {m}");
        }
        let mut parts = split(&self.md, PAGE);
        let first = parts.first_mut().map(std::mem::take).unwrap_or_default();
        let first = [head, first].into_iter().filter(|x| !x.is_empty());
        let first = first.collect::<Vec<_>>().join("\n\n");
        match parts.first_mut() {
            Some(p) => *p = first,
            None => parts.push(first),
        }
        parts
    }
}

/// Cuts a long text where a person would: before a heading, else between two paragraphs. A table
/// goes on under its head, and code in a fence of its own.
fn split(md: &str, most: usize) -> Vec<String> {
    let mut out = vec![];
    let mut part = String::new();
    let mut fence: Option<String> = None;
    // The two lines a table begins with, as long as it goes on.
    let mut table: Vec<&str> = vec![];
    let close = |part: &mut String, out: &mut Vec<String>| {
        let done = std::mem::take(part);
        let done = done.trim_matches('\n');
        if !done.is_empty() {
            out.push(done.to_owned());
        }
    };
    let mut blank = true;
    for line in md.split_inclusive('\n') {
        let bare = line.trim();
        let mark = ["```", "~~~"].iter().find(|m| bare.starts_with(**m));
        let row = fence.is_none() && bare.starts_with('|');
        if !row {
            table.clear();
        }
        let heading = fence.is_none() && blank && bare.starts_with('#');
        // The last tenth is for finding a good place.
        let good = part.len() > most / 10 * 9 && (heading || blank && fence.is_none() && !row);
        if good || part.len() + line.len() > most {
            if fence.is_some() {
                part.push_str("```\n");
            }
            close(&mut part, &mut out);
            if let Some(f) = &fence {
                part.push_str(f);
            }
            part.extend(table.iter().copied());
        }
        if row && table.len() < 2 {
            table.push(line);
        }
        if let Some(m) = mark {
            fence = match fence {
                None => Some(format!("{m}\n")),
                Some(f) if f.starts_with(*m) => None,
                open => open,
            };
        }
        // A line longer than a page.
        let mut rest = line;
        while part.len() + rest.len() > most {
            let mut at = most.saturating_sub(part.len()).max(4).min(rest.len());
            while !rest.is_char_boundary(at) {
                at -= 1;
            }
            part.push_str(&rest[..at]);
            rest = &rest[at..];
            close(&mut part, &mut out);
        }
        part.push_str(rest);
        blank = bare.is_empty();
    }
    close(&mut part, &mut out);
    out
}

#[cfg(test)]
#[path = "papers_tests.rs"]
mod tests;
