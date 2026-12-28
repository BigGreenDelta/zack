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
/// All lines with their cells. The first line says whether commas, semicolons or tabs part them.
pub fn read(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let head = text.lines().next().unwrap_or_default();
    let count = |c: &char| head.matches(*c).count();
    let part = [',', ';', '\t']
        .into_iter()
        .rev()
        .max_by_key(count)
        .unwrap_or(',');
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
