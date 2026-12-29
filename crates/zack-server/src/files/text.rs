//! The text of a file. Files come from anywhere, so everything here has a limit. Office files go
//! through `anydoc`, which stops at what unpacks to too much, and PDF through `pdf-inspector`.
use super::{Trouble, drive::FOLDER};

/// The most that is fetched of one file. Google exports no more than this either.
pub(super) const LARGEST: usize = 10 * 1024 * 1024;
/// The most text of one file.
const LONGEST: usize = 4 * 1024 * 1024;
pub(super) const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const PPTX: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
/// What a name says nothing about.
pub(super) const UNKNOWN: &str = "application/octet-stream";

pub(super) struct Text {
    pub text: String,
    /// What is missing in it.
    pub note: Option<String>,
}

/// What Google turns its own files into.
pub(super) fn export(mime: &str) -> Option<&'static str> {
    Some(match mime.strip_prefix("application/vnd.google-apps.")? {
        "document" => "text/markdown",
        // A CSV would be the first sheet only.
        "spreadsheet" => XLSX,
        "presentation" => "text/plain",
        _ => return None,
    })
}
pub(super) fn kind(mime: &str) -> &'static str {
    match mime {
        FOLDER => "folder",
        "application/vnd.google-apps.document" | DOCX | "application/msword" => "document",
        "application/vnd.google-apps.spreadsheet" | XLSX | "text/csv" => "sheet",
        "application/vnd.google-apps.presentation" | PPTX => "slides",
        "application/pdf" => "pdf",
        _ if mime.starts_with("text/") => "document",
        _ if mime.starts_with("video/") => "video",
        _ if mime.starts_with("audio/") => "audio",
        _ if mime.starts_with("image/") => "image",
        _ => "file",
    }
}
/// By the end of the name, where nobody says it.
pub(super) fn mime(name: &str) -> &'static str {
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    match end.to_ascii_lowercase().as_str() {
        "md" | "markdown" => "text/markdown",
        "txt" | "log" | "vtt" | "srt" => "text/plain",
        "csv" | "tsv" => "text/csv",
        "html" | "htm" => "text/html",
        "pdf" => "application/pdf",
        "docx" => DOCX,
        "xlsx" => XLSX,
        "pptx" => PPTX,
        "doc" => "application/msword",
        "xls" => "application/vnd.ms-excel",
        "ppt" => "application/vnd.ms-powerpoint",
        "odt" | "ods" | "odp" => "application/vnd.oasis.opendocument",
        "rtf" => "application/rtf",
        "epub" => "application/epub+zip",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" => "image/*",
        "mp4" | "mov" | "webm" | "mkv" => "video/*",
        "mp3" | "m4a" | "wav" | "ogg" => "audio/*",
        _ => UNKNOWN,
    }
}

pub(super) fn read(bytes: &[u8], mime: &str, name: &str) -> Result<Text, Trouble> {
    // Computers and people name files as they like. The end of the name decides where it says more.
    let mime = if mime == UNKNOWN {
        self::mime(name)
    } else {
        mime
    };
    let office = [
        "application/vnd.openxmlformats",
        "application/vnd.oasis",
        "application/vnd.ms-",
    ];
    let one = [
        "application/msword",
        "application/rtf",
        "application/epub+zip",
    ];
    let (mut text, mut note) = match mime {
        "application/pdf" => pdf(bytes)?,
        _ if one.contains(&mime) || office.iter().any(|t| mime.starts_with(t)) => {
            (papers(bytes, name)?, None)
        }
        _ if ["image/", "video/", "audio/"]
            .iter()
            .any(|t| mime.starts_with(t)) =>
        {
            return Err(Trouble::Unreadable);
        }
        _ => (plain(bytes)?, None),
    };
    if text.len() > LONGEST {
        text.truncate(text.floor_char_boundary(LONGEST));
        note = Some("It is very long, and its end is missing here.".into());
    }
    Ok(Text { text, note })
}
fn plain(bytes: &[u8]) -> Result<String, Trouble> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let all = bytes[2..].chunks_exact(2).map(|two| of([two[0], two[1]]));
        String::from_utf16_lossy(&all.collect::<Vec<_>>())
    };
    let text = match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            // Old files of Windows have one byte for each letter.
            Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
        },
    };
    let strange = |c: &char| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}');
    // A program or a picture is not text, whatever it is called.
    if text.chars().take(4096).filter(strange).count() > 0 {
        return Err(Trouble::Unreadable);
    }
    Ok(text)
}

fn papers(bytes: &[u8], name: &str) -> Result<String, Trouble> {
    use anydoc::{ConvertError, Format};
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    let format = Format::from_bytes(bytes).or_else(|| Format::from_extension(end));
    // A reader may give up loudly on a strange file. That is one file without text, nothing more.
    let read = std::panic::catch_unwind(|| anydoc::to_markdown_bytes(bytes, format));
    read.unwrap_or(Err(ConvertError::Encrypted))
        .map_err(|error| match error {
            ConvertError::ResourceLimit { .. } => Trouble::TooLarge,
            _ => Trouble::Unreadable,
        })
}
fn pdf(bytes: &[u8]) -> Result<(String, Option<String>), Trouble> {
    let read = std::panic::catch_unwind(|| pdf_inspector::process_pdf_mem(bytes));
    let read = read.ok().and_then(Result::ok).ok_or(Trouble::Unreadable)?;
    let text = read.markdown.unwrap_or_default();
    // A scan is a picture of text.
    if text.trim().is_empty() {
        return Err(Trouble::Unreadable);
    }
    let without = read.pages_needing_ocr.len();
    let note = (without > 0).then(|| {
        let all = read.page_count;
        format!("On {without} of {all} pages there are scans or pictures. Their words may be missing here.")
    });
    Ok((text, note))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(vec![]));
        for (name, text) in files {
            let options = zip::write::SimpleFileOptions::default();
            out.start_file(*name, options).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn words_become_text() {
        let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Rent &amp; notice</w:t></w:r></w:p></w:body></w:document>"#;
        let files = [
            ("[Content_Types].xml", types),
            ("_rels/.rels", rels),
            ("word/document.xml", xml),
        ];
        let text = read(&archive(&files), UNKNOWN, "Contract.docx")
            .unwrap()
            .text;
        assert_eq!(text.trim(), "Rent & notice");
        assert!(matches!(
            read(b"no archive", DOCX, "x"),
            Err(Trouble::Unreadable)
        ));
    }
    #[test]
    fn a_sheet_with_a_far_cell_stays_small() {
        let files = [
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Costs" sheetId="1" r:id="r1"/></sheets></workbook>"#,
            ),
            // The last cell of a sheet is there too. A table with every place would need gigabytes.
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Rent</t></is></c><c r="C1"><v>900.5</v></c></row><row r="1048576"><c r="XFD1048576"><v>7</v></c></row></sheetData></worksheet>"#,
            ),
        ];
        match read(&archive(&files), XLSX, "x") {
            Ok(text) => assert!(text.text.contains("900.5") && text.text.len() <= LONGEST),
            Err(trouble) => assert!(matches!(trouble, Trouble::TooLarge), "{trouble:?}"),
        }
    }
    #[test]
    fn text_is_told_from_everything_else() {
        let text = |bytes: &[u8], name: &str| read(bytes, UNKNOWN, name).map(|t| t.text);
        assert_eq!(text("Größe".as_bytes(), "a").unwrap(), "Größe");
        assert_eq!(text(b"Gr\xf6\xdfe", "a.txt").unwrap(), "Größe");
        assert_eq!(text(b"\xff\xfeH\0i\0", "a.txt").unwrap(), "Hi");
        assert!(matches!(
            text(b"\x7fELF\0\0\0", "a"),
            Err(Trouble::Unreadable)
        ));
        assert!(matches!(text(b"x", "a.png"), Err(Trouble::Unreadable)));
        assert!(matches!(
            text(b"%PDF-1.4 broken", "a.pdf"),
            Err(Trouble::Unreadable)
        ));
    }
    #[test]
    fn every_google_file_with_words_has_a_way_out() {
        let google = |kind: &str| export(&format!("application/vnd.google-apps.{kind}"));
        assert_eq!(google("document"), Some("text/markdown"));
        assert_eq!(google("spreadsheet"), Some(XLSX));
        assert_eq!(google("form"), None);
        assert_eq!(export("text/plain"), None);
    }
}
