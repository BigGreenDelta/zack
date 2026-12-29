//! Tables as text, to give to a spreadsheet and to take from another program.

/// One line. A cell that a spreadsheet would run as a formula stays text.
pub fn line<'a>(cells: impl IntoIterator<Item = &'a str>) -> String {
    let cell = |c: &str| {
        let formula = c.starts_with(['=', '+', '-', '@', '\t', '\r']);
        let c = if formula { format!("'{c}") } else { c.into() };
        match c.contains([',', ';', '"', '\n', '\r']) {
            true => format!("\"{}\"", c.replace('"', "\"\"")),
            false => c,
        }
    };
    let cells: Vec<String> = cells.into_iter().map(cell).collect();
    cells.join(",") + "\n"
}
/// All lines with their cells. The heads say whether commas, semicolons or tabs part them.
pub fn read(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    // Excel puts this before the heads.
    let said = text.split_once('\n').and_then(|(first, rest)| {
        let part = first.trim().trim_matches('"').strip_prefix("sep=")?;
        Some((part.chars().next(), rest))
    });
    let (said, text) = said.unwrap_or((None, text));
    let part = said.unwrap_or_else(|| {
        // What stands in quotes parts nothing, and a head can go over several lines.
        let mut quoted = false;
        let mut counts = [('\t', 0), (';', 0), (',', 0)];
        for c in text.chars() {
            match c {
                '"' => quoted = !quoted,
                '\n' if !quoted => break,
                c if !quoted => counts
                    .iter_mut()
                    .filter(|(p, _)| *p == c)
                    .for_each(|(_, n)| *n += 1),
                _ => {}
            }
        }
        let most = counts.into_iter().max_by_key(|(_, n)| *n);
        most.map_or(',', |(c, _)| c)
    });
    let (mut rows, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            c if c == part && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}

/// The text of a file, however an old program or a spreadsheet wrote it.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks().0.iter().copied().map(of).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            Err(_) => bytes.iter().map(|b| western(*b)).collect(),
        },
    }
}
/// Windows-1252, which Excel writes in Western Europe.
fn western(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// A file with its lines. The first one has the heads.
#[cfg(feature = "files")]
pub struct Table {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}
/// The tables of a file, or of all files in a zip, as HubSpot sends a large export.
#[cfg(feature = "files")]
pub fn tables(name: &str, bytes: &[u8]) -> Result<Vec<Table>, String> {
    use std::io::Read;
    /// Unpacked and together. More than that is no list of customers.
    const LARGEST: u64 = 1024 * 1024 * 1024;
    if !bytes.starts_with(b"PK\x03\x04") {
        let rows = read(&decode(bytes));
        let name = name.to_owned();
        return Ok(vec![Table { name, rows }]);
    }
    let broken = |_| format!("{name} cannot be unpacked.");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(broken)?;
    let (mut tables, mut left) = (vec![], LARGEST);
    for n in 0..zip.len() {
        let mut file = zip.by_index(n).map_err(broken)?;
        let inner = file.name().map_err(broken)?.into_owned();
        // A Mac adds a shadow of every file.
        let table = [".csv", ".tsv", ".txt"]
            .iter()
            .any(|e| inner.to_lowercase().ends_with(e));
        if !table || inner.starts_with("__MACOSX") {
            continue;
        }
        let mut bytes = vec![];
        let read_in = file.by_ref().take(left + 1).read_to_end(&mut bytes);
        let size = read_in.map_err(|_| format!("{inner} in {name} cannot be unpacked."))?;
        left = left
            .checked_sub(size as u64)
            .ok_or_else(|| format!("{name} is too large."))?;
        tables.push(Table {
            name: inner,
            rows: read(&decode(&bytes)),
        });
    }
    match tables.is_empty() {
        true => Err(format!("There is no table in {name}.")),
        false => Ok(tables),
    }
}

#[test]
fn old_files_and_spreadsheets_read_as_well() {
    assert_eq!(decode("\u{feff}Müller".as_bytes()), "Müller");
    assert_eq!(decode(b"M\xfcller \x80 5"), "Müller € 5");
    let wide: Vec<u8> = "\u{feff}Zoë"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(decode(&wide), "Zoë");
    assert_eq!(read("sep=;\r\na;b\r\n1;2\r\n"), [["a", "b"], ["1", "2"]]);
    // Neither what the first line says nor what stands in quotes is a guess.
    let heads = [["Name, first, last", "Note, long, too"], ["Ida", "1,5"]];
    let text = "\"Name, first, last\";\"Note, long, too\"\nIda;1,5\n";
    assert_eq!(read(&format!("sep=;\n{text}")), heads);
    assert_eq!(read(text), heads);
    assert_eq!(read("sep=|\na|b\n1|2\n"), [["a", "b"], ["1", "2"]]);
}
#[cfg(feature = "files")]
#[test]
fn a_zip_holds_several_tables() {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let how = zip::write::SimpleFileOptions::default();
    for (name, text) in [
        ("a.csv", "x,y\n1,2\n"),
        ("__MACOSX/a.csv", "?"),
        ("b.CSV", "z\n3\n"),
        ("read.me", "-"),
    ] {
        zip.start_file(name, how).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let all = tables("export.zip", &bytes).unwrap();
    let names: Vec<_> = all
        .iter()
        .map(|t| (t.name.as_str(), t.rows.len()))
        .collect();
    assert_eq!(names, [("a.csv", 2), ("b.CSV", 2)]);
    assert!(tables("x.zip", b"PK\x03\x04 and no more").is_err());
}
#[test]
fn what_is_written_reads_the_same() {
    let cells = ["a", "b, c", "say \"no\"", "two\nlines", "", "ü"];
    let text = line(cells) + &line(["1"; 6]);
    assert_eq!(
        read(&text),
        [cells.map(String::from).to_vec(), vec!["1".into(); 6]]
    );
    assert_eq!(line(["=1+1", "-2", "+3", "@x"]), "'=1+1,'-2,'+3,'@x\n");
    assert_eq!(
        read("\u{feff}a;b,c;d\r\n1;2;3\r\n\r\n"),
        [["a", "b,c", "d"], ["1", "2", "3"]]
    );
}
