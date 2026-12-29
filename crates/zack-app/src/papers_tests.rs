use super::*;

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/papers")
        .join(name)
}
fn made(name: &str, bytes: &[u8]) -> Result<Paper, Why> {
    paper(name.into(), bytes.into())
}

#[test]
fn a_pdf_and_a_word_file_keep_headings_and_tables() {
    for name in ["report.pdf", "report.docx"] {
        let p = read(&fixture(name)).unwrap();
        assert_eq!((&*p.name, &*p.title), (name, "report"));
        assert!(p.md.lines().any(|l| l.starts_with('#')), "{name}: {}", p.md);
        // A PDF says nothing about tables. This one has no lines around its cells to see one by.
        let table = p.md.lines().any(|l| l.starts_with('|'));
        assert!(table || name.ends_with("pdf"), "{name}: {}", p.md);
        assert_eq!(p.missing(), None);
        assert_eq!(p.bytes.unwrap(), std::fs::read(fixture(name)).unwrap());
    }
}
#[test]
fn a_scan_says_that_it_has_no_words() {
    let p = read(&fixture("scan.pdf")).unwrap();
    assert_eq!(p.md, "");
    let page = Id::new_v4();
    let text = p.pages(page).remove(0);
    assert!(text.contains(&original::path(page)), "{text}");
    assert!(
        text.contains("> A scan, so its words are only in the file."),
        "{text}"
    );
    let half = read(&fixture("half-a-scan.pdf")).unwrap();
    assert!(!half.md.is_empty());
    assert!(half.missing().unwrap().starts_with("Page "), "{half:?}");
}
#[test]
fn a_hostile_or_locked_file_is_refused() {
    assert_eq!(read(&fixture("bomb.docx")), Err(Why::Long));
    assert_eq!(read(&fixture("locked.odt")), Err(Why::Locked));
    assert_eq!(made("a.pdf", b"no pdf"), Err(Why::Broken));
    assert_eq!(made("a.txt", b" \n"), Err(Why::Empty));
    assert_eq!(read(&fixture("none.pdf")), Err(Why::Gone));
    assert_eq!(read(Path::new("/x/run.exe")), Err(Why::Kind));
}
#[test]
fn markdown_and_html_bring_their_title() {
    let p = made("notes.md", b"---\ntags: [a]\n---\n\n# The plan\n\nText\n").unwrap();
    assert_eq!((&*p.title, &*p.md), ("The plan", "Text"));
    let p = made("a_b  c.md", b"Text\n\n---\nmore").unwrap();
    assert_eq!((&*p.title, &*p.md), ("a b c", "Text\n\n---\nmore"));
    let html = "<html><head><meta charset=\"iso-8859-1\"><title>Pr\u{fc}fung &amp; Plan</title>\
                <script>alert(1)</script></head><body><h2>Eins</h2><p>Stra\u{df}e</p></body></html>";
    let latin: Vec<u8> = html.chars().map(|c| c as u8).collect();
    let p = made("x.html", &latin).unwrap();
    assert_eq!(p.title, "Prüfung & Plan");
    assert_eq!(p.md, "## Eins\n\nStraße");
    let wide: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain("Größe".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(made("x.txt", &wide).unwrap().md, "Größe");
}
#[test]
fn a_transcript_becomes_a_meeting() {
    let vtt = b"WEBVTT\n\n00:01.000 --> 00:02.000\n<v Mara>Hello.</v>\n";
    let p = made("Weekly.vtt", vtt).unwrap();
    assert_eq!(p.md, "Mara\n\n**Mara** `0:01` Hello.");
}
#[test]
fn a_name_from_elsewhere_can_be_kept() {
    for name in ["a:b?.pdf", "..pdf", &format!("{}.pdf", "ü".repeat(200))] {
        let kept = tame(name);
        assert!(original::is_name(&kept), "{kept}");
        assert!(kept.ends_with(".pdf"));
    }
}

/// Every word of the text is in the parts, in its order, and no part is too long.
#[test]
fn a_long_text_goes_on_below() {
    let mut md = String::new();
    for n in 0..60 {
        let _ = write!(md, "## Part {n}\n\nWords of {n}, ä.\n\n");
    }
    md.push_str("| a | b |\n| - | - |\n");
    for n in 0..60 {
        let _ = writeln!(md, "| {n} | row |");
    }
    md.push_str("\n```rust\n");
    for n in 0..60 {
        let _ = writeln!(md, "let a{n} = 1;");
    }
    md.push_str("```\n\n");
    md.push_str(&"ß".repeat(700));
    let parts = split(&md, 300);
    assert!(
        parts.iter().all(|p| p.len() <= 340),
        "{:?}",
        parts.iter().map(String::len)
    );
    let words = |t: &str| {
        let noise = ["```", "| a | b |", "| - | - |"];
        let lines = t
            .lines()
            .filter(|l| !noise.iter().any(|n| l.starts_with(n)));
        lines.collect::<String>().replace(' ', "")
    };
    assert_eq!(
        words(&parts.concat().replace("##", "\n##")),
        words(&md.replace("##", "\n##"))
    );
    for p in &parts {
        assert_eq!(p.matches("```").count() % 2, 0, "{p}");
        let table = p.lines().find(|l| l.starts_with('|'));
        assert!(table.is_none_or(|l| l == "| a | b |"), "{p}");
    }
    assert_eq!(split("one\n", 300), ["one"]);
}
#[test]
fn numbers_read_like_a_person_writes_them() {
    assert_eq!(ranges(&[1, 3, 4, 5, 9]), "1, 3–5, 9");
    assert_eq!((&*size(10), &*size(3 << 20)), ("1 KB", "3.0 MB"));
}
