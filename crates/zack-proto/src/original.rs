//! The file a wiki page was made from: what the app sends, what the server keeps, and how a page
//! names it. A page has at most one, under its own ID.
use crate::Id;

/// Bytes of one file.
pub const MOST: usize = 25 * 1024 * 1024;

/// What Zack takes, by the ending of the name, and what it is sent back as.
const KINDS: [(&str, &str); 20] = [
    ("pdf", "application/pdf"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("doc", "application/msword"),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("rtf", "application/rtf"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("ppt", "application/vnd.ms-powerpoint"),
    ("odp", "application/vnd.oasis.opendocument.presentation"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("xls", "application/vnd.ms-excel"),
    ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
    ("csv", "text/csv; charset=utf-8"),
    ("epub", "application/epub+zip"),
    ("md", "text/markdown; charset=utf-8"),
    ("markdown", "text/markdown; charset=utf-8"),
    ("txt", "text/plain; charset=utf-8"),
    // Read as text wherever it lands. It comes back as a download, never as a page.
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("vtt", "text/vtt; charset=utf-8"),
    ("srt", "application/x-subrip"),
];

/// The endings Zack takes, in lower case.
pub fn endings() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|k| k.0)
}
/// The media type of a file with this name. `None` when Zack does not take it.
pub fn kind(name: &str) -> Option<&'static str> {
    let end = name.rsplit_once('.')?.1.to_ascii_lowercase();
    KINDS.iter().find(|k| k.0 == end).map(|k| k.1)
}
/// A name and not a path, short enough for every disk.
pub fn is_name(name: &str) -> bool {
    let bad = |c: char| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    };
    !name.is_empty() && name.len() <= 200 && !name.starts_with('.') && !name.contains(bad)
}
/// The name as part of an address or a header.
pub fn escaped(name: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b.into());
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Where the original of a page is, on the server of the page. Its text links there.
pub fn path(page: Id) -> String {
    format!("/originals/{page}")
}
/// The page a link of a text means, if it is one of these.
pub fn page(link: &str) -> Option<Id> {
    let id = link.strip_prefix("/originals/")?;
    id.parse().ok().filter(|p: &Id| p.to_string() == id)
}
/// Where version 1 kept its files. Texts of then still link there.
pub fn old_path(file: Id) -> String {
    format!("/api/v1/files/{file}")
}
/// The file of version 1 that a link means. A question or a mark behind the address says nothing.
pub fn old(link: &str) -> Option<Id> {
    let id = link.split(['?', '#']).next()?;
    let id = id.strip_prefix("/api/v1/files/")?;
    id.parse()
        .ok()
        .filter(|p: &Id| p.to_string() == id.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_no_path() {
        for good in ["Contract 2026.pdf", "Prüfung (2).docx", "a.b.md"] {
            assert!(is_name(good) && kind(good).is_some(), "{good}");
        }
        for bad in ["", ".pdf", "../a.pdf", "a\\b.pdf", "a\n.pdf", "C:a.pdf"] {
            assert!(!is_name(bad), "{bad}");
        }
        for foreign in ["run.exe", "macro.docm", "pdf", "a.pdf.lnk"] {
            assert_eq!(kind(foreign), None, "{foreign}");
        }
        assert_eq!(kind("SCAN.PDF"), Some("application/pdf"));
        assert_eq!(escaped("Prüf 1.pdf"), "Pr%C3%BCf%201.pdf");
    }
    #[test]
    fn a_link_names_one_page() {
        let id = Id::from_u128(7);
        assert_eq!(page(&path(id)), Some(id));
        for bad in [
            "/originals/",
            "/originals/../keys",
            "/wiki/a",
            "https://x.test/originals/1",
        ] {
            assert_eq!(page(bad), None, "{bad}");
        }
        assert_eq!(page(&format!("{}/x", path(id))), None);
    }
}
