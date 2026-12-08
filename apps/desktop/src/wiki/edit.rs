//! Markdown editing for people who do not think in Markdown: the blocks of the web's slash
//! menu, list continuation, indenting, bold/italic/link and checklist toggles. Every helper is a
//! pure function from the text and its selection to one [`Splice`], so it can be tested and
//! applied as a single undo step.

use super::model::fence_marker;

/// Replace `start..end` with `text`, then select `caret` (in the new text's byte offsets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splice {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub caret: (usize, usize),
}

impl Splice {
    /// The text after the splice.
    #[cfg(test)]
    pub fn apply_to(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.start], self.text, &text[self.end..])
    }
}

pub const MERMAID_TEMPLATE: &str = "graph TD\n  A[Idee] --> B[Entwurf]\n  B --> C[Fertig]";
pub const ARTIFACT_TEMPLATE: &str =
    "<div style=\"padding:12px;border-radius:12px;background:#161a22\">\n  Hallo aus dem Artefakt\n</div>";

/// One block of the slash menu and the toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Text,
    Heading(u8),
    Bullets,
    Numbers,
    Checklist,
    Table,
    Code,
    Quote,
    Rule,
    Upload,
    Mermaid,
    Artifact,
}

pub struct SlashItem {
    pub block: Block,
    pub title: &'static str,
    pub glyph: &'static str,
    /// The Markdown that does the same, shown as a hint.
    pub hint: &'static str,
    pub keywords: &'static [&'static str],
}

/// The web's slash menu (`apps/web/src/wiki/editor/SlashMenu.tsx`), in its order.
pub const SLASH: &[SlashItem] = &[
    SlashItem { block: Block::Text, title: "Text", glyph: "¶", hint: "", keywords: &["absatz", "paragraph"] },
    SlashItem { block: Block::Heading(1), title: "Überschrift 1", glyph: "H1", hint: "#", keywords: &["heading", "titel", "h1"] },
    SlashItem { block: Block::Heading(2), title: "Überschrift 2", glyph: "H2", hint: "##", keywords: &["heading", "titel", "h2"] },
    SlashItem { block: Block::Heading(3), title: "Überschrift 3", glyph: "H3", hint: "###", keywords: &["heading", "titel", "h3"] },
    SlashItem { block: Block::Bullets, title: "Liste", glyph: "•", hint: "-", keywords: &["bullet", "aufzählung", "punkte"] },
    SlashItem { block: Block::Numbers, title: "Nummerierte Liste", glyph: "1.", hint: "1.", keywords: &["ordered", "zahlen"] },
    SlashItem { block: Block::Checklist, title: "Checkliste", glyph: "[ ]", hint: "[ ]", keywords: &["todo", "aufgaben", "task", "checkbox"] },
    SlashItem { block: Block::Table, title: "Tabelle", glyph: "|·|", hint: "", keywords: &["table", "spalten"] },
    SlashItem { block: Block::Code, title: "Code", glyph: "{}", hint: "```", keywords: &["codeblock", "snippet"] },
    SlashItem { block: Block::Quote, title: "Zitat", glyph: "»", hint: ">", keywords: &["quote", "blockquote"] },
    SlashItem { block: Block::Rule, title: "Trennlinie", glyph: "—", hint: "---", keywords: &["hr", "linie", "divider"] },
    SlashItem { block: Block::Upload, title: "Bild oder Datei", glyph: "↑", hint: "", keywords: &["image", "upload", "anhang", "foto"] },
    SlashItem { block: Block::Mermaid, title: "Mermaid-Diagramm", glyph: "A→B", hint: "", keywords: &["diagramm", "flowchart", "graph", "mermaid"] },
    SlashItem { block: Block::Artifact, title: "HTML-Artefakt", glyph: "</>", hint: "", keywords: &["html", "artefakt", "artifact", "widget"] },
];

/// The slash items matching what was typed after `/`.
pub fn filter(query: &str) -> Vec<&'static SlashItem> {
    let q = query.trim().to_lowercase();
    SLASH
        .iter()
        .filter(|item| q.is_empty() || item.title.to_lowercase().contains(&q) || item.keywords.iter().any(|k| k.starts_with(&q)))
        .collect()
}

/// Byte range of the line holding `at`.
pub fn line_at(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    (start, end)
}

/// Whether `at` sits inside a fenced code block (the fence lines count as inside).
pub fn in_fence(text: &str, at: usize) -> bool {
    let mut open: Option<String> = None;
    let mut offset = 0;
    for line in text.split('\n') {
        let end = offset + line.len();
        let marker = fence_marker(line);
        let was_open = open.is_some();
        match (&open, marker) {
            (Some(o), Some(m)) if m.starts_with(&o[..1]) && m.len() >= o.len() => open = None,
            (None, Some(m)) => open = Some(m),
            _ => {}
        }
        if at >= offset && at <= end {
            return was_open || open.is_some();
        }
        offset = end + 1;
    }
    false
}

/// The `/query` before a collapsed caret, if a slash menu should be open: `/` at the start of a
/// line or after a space, no space in the query, outside code.
pub fn slash_at(text: &str, caret: usize) -> Option<(usize, String)> {
    let (line_start, _) = line_at(text, caret);
    let before = &text[line_start..caret];
    let slash = before.rfind('/')?;
    let query = &before[slash + 1..];
    if query.chars().any(char::is_whitespace) || query.chars().count() > 24 {
        return None;
    }
    let lead = &before[..slash];
    if !(lead.is_empty() || lead.ends_with(' ') || lead.ends_with('\u{a0}')) {
        return None;
    }
    // A slash after a list marker or heading starts a word too.
    if in_fence(text, caret) {
        return None;
    }
    Some((line_start + slash, query.to_string()))
}

/// The list marker a line starts with: (indent, marker, content offset), for `- `, `* `,
/// `- [ ] `, `- [x] ` and `1. `.
pub fn list_marker(line: &str) -> Option<(usize, String, usize)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[indent..];
    for bullet in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "- ", "* "] {
        if rest.starts_with(bullet) {
            return Some((indent, bullet.to_string(), indent + bullet.len()));
        }
        if rest == bullet.trim_end() {
            return Some((indent, bullet.to_string(), line.len()));
        }
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let after = &rest[digits..];
        if after.starts_with(". ") || after == "." {
            let marker = format!("{}. ", &rest[..digits]);
            return Some((indent, marker, (indent + digits + 2).min(line.len())));
        }
    }
    None
}

/// The block prefix a line starts with (`# `, `> `, a list marker), as a byte length.
fn block_prefix(line: &str) -> usize {
    if let Some((_, _, content)) = list_marker(line) {
        return content;
    }
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return hashes + 1;
    }
    if line.starts_with("> ") {
        return 2;
    }
    if line == ">" {
        return 1;
    }
    0
}

/// Enter in the body: a list item continues with the next marker (numbers count on, a checked
/// box starts unchecked); Enter on an empty item outdents it, or ends the list at the top level.
pub fn enter(text: &str, (start, end): (usize, usize)) -> Option<Splice> {
    if start != end || in_fence(text, start) {
        return None;
    }
    let (line_start, line_end) = line_at(text, start);
    let line = &text[line_start..line_end];
    let (indent, marker, content) = list_marker(line)?;
    if start < line_start + content.min(line.len()) {
        return None;
    }
    if line[content.min(line.len())..].trim().is_empty() {
        // An empty item: one level out (an item of the parent's list), or out of the list.
        let replacement = match parent_item(text, line_start, indent) {
            Some((out, parent)) if indent > 0 => format!("{}{}", " ".repeat(out), next_marker(&parent)),
            _ => String::new(),
        };
        let caret = line_start + replacement.len();
        return Some(Splice { start: line_start, end: line_end, text: replacement, caret: (caret, caret) });
    }
    let insert = format!("\n{}{}", " ".repeat(indent), next_marker(&marker));
    let caret = start + insert.len();
    Some(Splice { start, end, text: insert, caret: (caret, caret) })
}

/// The marker of the item after one with `marker`: numbers count on, a box starts unchecked.
fn next_marker(marker: &str) -> String {
    match marker.trim_end() {
        m if m.ends_with(']') => format!("{}[ ] ", &marker[..2]),
        m if m.ends_with('.') => {
            let number: usize = m.trim_end_matches('.').parse().unwrap_or(1);
            format!("{}. ", number + 1)
        }
        _ => marker.to_string(),
    }
}

/// The nearest list item above `line_start` with less indent than `indent`: (indent, marker).
fn parent_item(text: &str, line_start: usize, indent: usize) -> Option<(usize, String)> {
    for line in text[..line_start].lines().rev() {
        if line.trim().is_empty() {
            continue;
        }
        match list_marker(line) {
            Some((i, marker, _)) if i < indent => return Some((i, marker)),
            Some(_) => continue,
            None => return None,
        }
    }
    None
}

/// Tab and Shift+Tab on a list item: nest it under the item above (at that item's content
/// column, 2 for bullets and 3 for `1. `, as the web writes nested lists), or take it out a level.
pub fn indent(text: &str, (start, end): (usize, usize), out: bool) -> Option<Splice> {
    let (line_start, line_end) = line_at(text, start);
    let line = &text[line_start..line_end];
    let (indent, _, _) = list_marker(line)?;
    let above: Vec<(usize, usize)> = text[..line_start]
        .lines()
        .rev()
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| list_marker(l).map(|(i, _, c)| (i, c)))
        .collect();
    let target = if out {
        if indent == 0 {
            return None;
        }
        // The indent of the item this one is nested under.
        above.iter().find(|(_, content)| *content <= indent).map_or(0, |(i, _)| *i)
    } else {
        // Under the nearest item above at the same level, at its content column.
        let sibling = above.iter().take_while(|(i, _)| *i >= indent).find(|(i, _)| *i == indent)?;
        sibling.1
    };
    if target == indent {
        return None;
    }
    // The whole item moves: its continuation lines and children (every following line indented
    // deeper than its marker), with the blank lines between them.
    let mut block_end = line_end;
    let mut at = line_end;
    while at < text.len() {
        let (next_start, next_end) = line_at(text, at + 1);
        let next = &text[next_start..next_end];
        if !next.trim().is_empty() {
            if next.len() - next.trim_start_matches(' ').len() <= indent {
                break;
            }
            block_end = next_end;
        }
        at = next_end;
    }
    let shift = target as isize - indent as isize;
    // Each line's old start, new start and how far its text moved.
    let mut lines = Vec::new();
    let mut replacement = String::new();
    let mut offset = line_start;
    for (index, line) in text[line_start..block_end].split('\n').enumerate() {
        if index > 0 {
            replacement.push('\n');
        }
        let lead = line.len() - line.trim_start_matches(' ').len();
        let delta = if line.trim().is_empty() { 0 } else { shift.max(-(lead as isize)) };
        lines.push((offset, line_start + replacement.len(), delta));
        if delta >= 0 {
            replacement.push_str(&" ".repeat(delta as usize));
            replacement.push_str(line);
        } else {
            replacement.push_str(&line[(-delta) as usize..]);
        }
        offset += line.len() + 1;
    }
    let grown = replacement.len() as isize - (block_end - line_start) as isize;
    let moved = |at: usize| -> usize {
        if at > block_end {
            return (at as isize + grown) as usize;
        }
        let (old, new, delta) = lines.iter().rev().find(|(old, ..)| *old <= at).copied().unwrap_or((line_start, line_start, 0));
        (new as isize + ((at - old) as isize + delta).max(0)) as usize
    };
    Some(Splice { start: line_start, end: block_end, text: replacement, caret: (moved(start), moved(end)) })
}

/// Wraps the selection in `mark` (`**` or `*`), or unwraps it when it already is; an empty
/// selection gets an empty pair with the caret inside.
pub fn wrap(text: &str, (start, end): (usize, usize), mark: &str) -> Splice {
    let n = mark.len();
    let selected = &text[start..end];
    if start >= n && text[..start].ends_with(mark) && text[end..].starts_with(mark) && !selected.is_empty() {
        let caret = (start - n, end - n);
        return Splice { start: start - n, end: end + n, text: selected.to_string(), caret };
    }
    // Marks hug words: keep spaces at the edges of the selection outside them.
    let lead = selected.len() - selected.trim_start().len();
    let trail = selected.len() - selected.trim_end().len();
    let inner = selected.trim();
    if inner.is_empty() {
        let text = format!("{selected}{mark}{mark}");
        let caret = start + selected.len() + n;
        return Splice { start, end, text, caret: (caret, caret) };
    }
    let wrapped = format!("{}{mark}{inner}{mark}{}", &selected[..lead], &selected[selected.len() - trail..]);
    let a = start + lead + n;
    Splice { start, end, text: wrapped, caret: (a, a + inner.len()) }
}

/// Makes the selection a link and selects the address to type; with nothing selected, a
/// placeholder text is selected first.
pub fn link(text: &str, (start, end): (usize, usize)) -> Splice {
    let selected = text[start..end].trim();
    let url = "https://";
    if selected.is_empty() {
        let label = "Linktext";
        let inserted = format!("[{label}]({url})");
        return Splice { start, end, text: inserted, caret: (start + 1, start + 1 + label.len()) };
    }
    let looks_like_url = selected.starts_with("http://") || selected.starts_with("https://");
    let (label, target) = if looks_like_url { (selected, selected) } else { (selected, url) };
    let inserted = format!("[{label}]({target})");
    let a = start + 1 + label.len() + 2;
    Splice { start, end, text: inserted, caret: (a, a + target.len()) }
}

/// Puts a block at the selection. Line blocks (headings, lists, quote, text) change the current
/// line's prefix; the others go on their own lines, separated by blank lines, replacing the
/// current line when it is empty. `remove` is the typed `/query` to take out first.
pub fn insert_block(text: &str, selection: (usize, usize), block: Block, remove: Option<(usize, usize)>) -> Splice {
    // Work on the text with the `/query` removed, then express it as one splice over the
    // original line(s).
    let (mut working, mut caret) = (text.to_string(), selection.1);
    if let Some((a, b)) = remove {
        working.replace_range(a..b, "");
        caret = a;
    }
    let (line_start, line_end) = line_at(&working, caret);
    let line = working[line_start..line_end].to_string();
    let prefix = block_prefix(&line);
    let content = line[prefix..].to_string();
    let line_prefix = match block {
        Block::Text => Some(String::new()),
        Block::Heading(level) => Some(format!("{} ", "#".repeat(level as usize))),
        Block::Bullets => Some("- ".into()),
        Block::Numbers => Some("1. ".into()),
        Block::Checklist => Some("- [ ] ".into()),
        Block::Quote => Some("> ".into()),
        _ => None,
    };
    let (new_text, new_caret) = if let Some(new_prefix) = line_prefix {
        let replaced = format!("{new_prefix}{content}");
        let offset_in_content = caret.saturating_sub(line_start).saturating_sub(prefix).min(content.len());
        let at = line_start + new_prefix.len() + offset_in_content;
        let mut out = working.clone();
        out.replace_range(line_start..line_end, &replaced);
        (out, (at, at))
    } else {
        let (body, select): (String, (usize, usize)) = match block {
            Block::Table => {
                let table = "| Spalte 1 | Spalte 2 | Spalte 3 |\n| -------- | -------- | -------- |\n|          |          |          |\n|          |          |          |".to_string();
                (table, (2, 10))
            }
            Block::Code => ("```\n\n```".into(), (4, 4)),
            Block::Rule => ("---".into(), (3, 3)),
            Block::Mermaid => {
                let body = format!("```mermaid\n{MERMAID_TEMPLATE}\n```");
                (body, (11, 11 + MERMAID_TEMPLATE.len()))
            }
            Block::Artifact => {
                let body = format!("```html artifact\n{ARTIFACT_TEMPLATE}\n```");
                (body, (17, 17 + ARTIFACT_TEMPLATE.len()))
            }
            _ => (String::new(), (0, 0)),
        };
        place_block(&working, caret, &body, select, block == Block::Rule)
    };
    // Express as one splice over the smallest differing range.
    diff_splice(text, &new_text, new_caret)
}

/// Inserts Markdown that stands on its own lines (an image, a file link, a table) at `caret`:
/// on the current line when it is empty, otherwise after it, with blank lines around.
/// `select` is relative to `body`. A rule leaves the caret on a fresh line below it.
pub fn place_block(text: &str, caret: usize, body: &str, select: (usize, usize), rule: bool) -> (String, (usize, usize)) {
    let (line_start, line_end) = line_at(text, caret);
    let empty = text[line_start..line_end].trim().is_empty();
    let (cut_start, cut_end) = if empty { (line_start, line_end) } else { (line_end, line_end) };
    let before = &text[..cut_start];
    let after = &text[cut_end..];
    let mut lead = String::new();
    if !before.is_empty() {
        let trailing = before.len() - before.trim_end_matches('\n').len();
        lead = "\n".repeat(2usize.saturating_sub(trailing));
    }
    let after_trimmed = after.trim_start_matches('\n');
    let tail = if after_trimmed.is_empty() {
        if rule { "\n\n".to_string() } else { String::new() }
    } else {
        "\n\n".to_string()
    };
    let out = format!("{before}{lead}{body}{tail}{after_trimmed}");
    let base = before.len() + lead.len();
    let selection = if rule {
        let at = base + body.len() + tail.len().min(2);
        (at, at)
    } else {
        (base + select.0, base + select.1)
    };
    (out, selection)
}

/// The one splice that turns `old` into `new`, with `caret` in `new`'s offsets.
pub fn diff_splice(old: &str, new: &str, caret: (usize, usize)) -> Splice {
    let prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let mut prefix = prefix.min(old.len()).min(new.len());
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let max_suffix = (old.len() - prefix).min(new.len() - prefix);
    let mut suffix = old.bytes().rev().zip(new.bytes().rev()).take(max_suffix).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    Splice { start: prefix, end: old.len() - suffix, text: new[prefix..new.len() - suffix].to_string(), caret }
}

/// Toggles the checkbox on line `line` (0-based) of `text`, if it is a checklist item.
pub fn toggle_check(text: &str, line: usize) -> Option<String> {
    let mut offset = 0;
    for (index, content) in text.split('\n').enumerate() {
        if index == line {
            let indent = content.len() - content.trim_start().len();
            let rest = &content[indent..];
            let flipped = if let Some(after) = rest.strip_prefix("- [ ]").or_else(|| rest.strip_prefix("* [ ]")) {
                format!("{}[x]{after}", &rest[..2])
            } else if let Some(after) = rest
                .strip_prefix("- [x]")
                .or_else(|| rest.strip_prefix("- [X]"))
                .or_else(|| rest.strip_prefix("* [x]"))
                .or_else(|| rest.strip_prefix("* [X]"))
            {
                format!("{}[ ]{after}", &rest[..2])
            } else {
                return None;
            };
            let start = offset + indent;
            return Some(format!("{}{}{}", &text[..start], flipped, &text[offset + content.len()..]));
        }
        offset += content.len() + 1;
    }
    None
}

/// Markdown for an uploaded file: an image for the formats the web shows inline, otherwise a
/// link to the download.
pub fn file_markdown(name: &str, id: &str, image: bool) -> String {
    let label: String = name
        .chars()
        .flat_map(|c| match c {
            '[' | ']' | '\\' => vec!['\\', c],
            '\n' | '\r' => vec![' '],
            c => vec![c],
        })
        .collect();
    let src = format!("/api/v1/files/{id}");
    if image { format!("![{label}]({src})") } else { format!("[{label}]({src})") }
}

/// The MIME type for a file name, by extension, as browsers report it for uploads.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

/// The image formats the web shows inline (`showable` in `uploads.ts`; no SVG).
pub fn showable(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, splice: &Splice) -> String {
        splice.apply_to(text)
    }

    #[test]
    fn continues_and_ends_lists() {
        let text = "- eins";
        let s = enter(text, (6, 6)).unwrap();
        assert_eq!(run(text, &s), "- eins\n- ");
        assert_eq!(s.caret, (9, 9));
        let text = "3. drei";
        assert_eq!(run(text, &enter(text, (7, 7)).unwrap()), "3. drei\n4. ");
        let text = "- [x] fertig";
        assert_eq!(run(text, &enter(text, (12, 12)).unwrap()), "- [x] fertig\n- [ ] ");
        let text = "- eins\n- ";
        assert_eq!(run(text, &enter(text, (9, 9)).unwrap()), "- eins\n");
        let text = "- eins\n  - ";
        assert_eq!(run(text, &enter(text, (11, 11)).unwrap()), "- eins\n- ");
        let text = "- eins\n  - zwei\n  - \n# Architektur";
        assert_eq!(run(text, &enter(text, (20, 20)).unwrap()), "- eins\n  - zwei\n- \n# Architektur");
        assert!(enter("Text", (4, 4)).is_none());
        assert!(enter("```\n- x\n```", (7, 7)).is_none());
    }

    #[test]
    fn tab_moves_a_whole_item_with_its_lines_and_children() {
        let text = "- a\n- b\n  weiter\n\n  - c\n    - d\n- e";
        let at = text.find("- b").unwrap() + 3;
        let splice = indent(text, (at, at), false).unwrap();
        let nested = splice.apply_to(text);
        assert_eq!(nested, "- a\n  - b\n    weiter\n\n    - c\n      - d\n- e");
        assert_eq!(&nested[splice.caret.0 - 1..splice.caret.0], "b", "the caret stays after the b");
        let back = indent(&nested, splice.caret, true).unwrap();
        assert_eq!(back.apply_to(&nested), text);
    }

    #[test]
    fn indents_under_the_item_above() {
        let text = "- eins\n- zwei";
        let s = indent(text, (13, 13), false).unwrap();
        assert_eq!(run(text, &s), "- eins\n  - zwei");
        assert_eq!(s.caret, (15, 15));
        let text = "1. eins\n2. zwei";
        assert_eq!(run(text, &indent(text, (15, 15), false).unwrap()), "1. eins\n   2. zwei");
        let text = "- eins\n  - zwei";
        assert_eq!(run(text, &indent(text, (15, 15), true).unwrap()), "- eins\n- zwei");
        // The first item has nothing to nest under.
        assert!(indent("- eins", (6, 6), false).is_none());
    }

    #[test]
    fn wraps_and_unwraps_marks() {
        let text = "ein Wort hier";
        let s = wrap(text, (4, 8), "**");
        assert_eq!(run(text, &s), "ein **Wort** hier");
        let wrapped = run(text, &s);
        let back = wrap(&wrapped, s.caret, "**");
        assert_eq!(run(&wrapped, &back), text);
        let s = wrap(text, (3, 9), "*");
        assert_eq!(run(text, &s), "ein *Wort* hier");
        let s = wrap("", (0, 0), "**");
        assert_eq!((s.text.as_str(), s.caret), ("****", (2, 2)));
        let s = link("siehe Doku", (6, 10));
        assert_eq!(run("siehe Doku", &s), "siehe [Doku](https://)");
    }

    #[test]
    fn inserts_blocks_like_the_slash_menu() {
        let text = "Absatz\n/tab";
        let slash = slash_at(text, text.len()).unwrap();
        assert_eq!(slash, (7, "tab".to_string()));
        let s = insert_block(text, (11, 11), Block::Table, Some((7, 11)));
        let out = run(text, &s);
        assert_eq!(out, "Absatz\n\n| Spalte 1 | Spalte 2 | Spalte 3 |\n| -------- | -------- | -------- |\n|          |          |          |\n|          |          |          |");
        assert_eq!(&out[s.caret.0..s.caret.1], "Spalte 1");
        let text = "Erst\n\nDann";
        let s = insert_block(text, (4, 4), Block::Mermaid, None);
        let out = run(text, &s);
        assert!(out.starts_with("Erst\n\n```mermaid\ngraph TD"));
        assert!(out.ends_with("```\n\nDann"));
        let text = "Punkt";
        assert_eq!(run(text, &insert_block(text, (5, 5), Block::Checklist, None)), "- [ ] Punkt");
        let text = "## Titel";
        assert_eq!(run(text, &insert_block(text, (8, 8), Block::Text, None)), "Titel");
        let text = "/";
        let s = insert_block(text, (1, 1), Block::Code, Some((0, 1)));
        assert_eq!(run(text, &s), "```\n\n```");
        assert_eq!(s.caret, (4, 4));
        assert!(slash_at("a/b", 3).is_none());
        assert!(slash_at("```\n/x", 6).is_none());
        assert_eq!(filter("liste").len(), 3);
        assert_eq!(filter("h2")[0].title, "Überschrift 2");
    }

    #[test]
    fn toggles_checkboxes_by_line() {
        let text = "# A\n- [ ] eins\n  - [x] zwei";
        assert_eq!(toggle_check(text, 1).unwrap(), "# A\n- [x] eins\n  - [x] zwei");
        assert_eq!(toggle_check(text, 2).unwrap(), "# A\n- [ ] eins\n  - [ ] zwei");
        assert!(toggle_check(text, 0).is_none());
    }

    #[test]
    fn writes_file_markdown() {
        assert_eq!(file_markdown("Plan [v2].png", "f1", true), "![Plan \\[v2\\].png](/api/v1/files/f1)");
        assert_eq!(file_markdown("a.pdf", "f2", false), "[a.pdf](/api/v1/files/f2)");
        assert!(showable(mime_for("x.JPG")) && !showable(mime_for("x.svg")));
    }
}
