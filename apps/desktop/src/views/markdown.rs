//! A native rendering of wiki pages: headings, paragraphs, lists, checklists, tables, code,
//! quotes and links. Diagrams and HTML artifacts open in the browser.

use super::*;
use rune::{Span, TextStyle};

const H1: TextStyle = TextStyle::new(34.0, 650.0).lh(40.0).tracking(-1.0);
const H2: TextStyle = TextStyle::new(22.5, 650.0).lh(28.0).tracking(-0.5);
const H3: TextStyle = TextStyle::new(17.0, 650.0).lh(23.0);
const CODE: TextStyle = TextStyle::new(13.0, 450.0).lh(20.0).mono();

enum Block<'a> {
    Heading(usize, &'a str),
    Paragraph(String),
    Bullet(&'a str, Option<bool>, usize),
    Numbered(usize, &'a str),
    Quote(String),
    Code(&'a str, String),
    Table(Vec<Vec<String>>),
    Rule,
}

fn blocks(source: &str) -> Vec<Block<'_>> {
    let mut out = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(fence) = trimmed.strip_prefix("```") {
            let lang = fence.trim();
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code.push(lines[i]);
                i += 1;
            }
            i += 1;
            out.push(Block::Code(lang, code.join("\n")));
            continue;
        }
        let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
        if (1..=4).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            out.push(Block::Heading(hashes, trimmed[hashes..].trim()));
            i += 1;
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            out.push(Block::Rule);
            i += 1;
            continue;
        }
        if trimmed.starts_with('|') {
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('|') {
                let cells: Vec<String> = lines[i]
                    .trim()
                    .trim_matches('|')
                    .split('|')
                    .map(|c| c.trim().to_string())
                    .collect();
                let divider = cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
                if !divider {
                    rows.push(cells);
                }
                i += 1;
            }
            out.push(Block::Table(rows));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ").or_else(|| (trimmed == ">").then_some("")) {
            let mut quote = vec![rest];
            i += 1;
            while i < lines.len() && lines[i].trim().starts_with('>') {
                quote.push(lines[i].trim().trim_start_matches('>').trim());
                i += 1;
            }
            out.push(Block::Quote(quote.join(" ")));
            continue;
        }
        let indent = (line.len() - line.trim_start().len()) / 2;
        if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            let (check, text) = if let Some(rest) = item.strip_prefix("[ ] ") {
                (Some(false), rest)
            } else if let Some(rest) = item.strip_prefix("[x] ").or_else(|| item.strip_prefix("[X] ")) {
                (Some(true), rest)
            } else {
                (None, item)
            };
            out.push(Block::Bullet(text, check, indent));
            i += 1;
            continue;
        }
        if let Some((number, rest)) = trimmed.split_once(". ") {
            if let Ok(number) = number.parse::<usize>() {
                out.push(Block::Numbered(number, rest));
                i += 1;
                continue;
            }
        }
        let mut paragraph = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || next.starts_with('#')
                || next.starts_with("```")
                || next.starts_with('|')
                || next.starts_with("- ")
                || next.starts_with("* ")
                || next.starts_with('>')
            {
                break;
            }
            paragraph.push(next);
            i += 1;
        }
        out.push(Block::Paragraph(paragraph.join(" ")));
    }
    out
}

/// Inline marks: **bold**, *italic*, `code` and [links](target).
fn inline(source: &str, color: Color) -> (String, Vec<Span>, Vec<(std::ops::Range<usize>, String)>) {
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        if let Some(body) = rest.strip_prefix("**") {
            if let Some(end) = body.find("**") {
                let start = text.len();
                text.push_str(&body[..end]);
                spans.push(Span::new(start, text.len()).weight(650.0).color(text_1()));
                rest = &body[end + 2..];
                continue;
            }
        }
        if let Some(body) = rest.strip_prefix('`') {
            if let Some(end) = body.find('`') {
                let start = text.len();
                text.push_str(&body[..end]);
                spans.push(Span::new(start, text.len()).mono().color(text_1()).bg(Color::WHITE.alpha(0.08), 3.0));
                rest = &body[end + 1..];
                continue;
            }
        }
        if let Some(body) = rest.strip_prefix('[') {
            if let Some((label_end, target)) = body.find("](").and_then(|mid| {
                body[mid + 2..].find(')').map(|close| (mid, &body[mid + 2..mid + 2 + close]))
            }) {
                let start = text.len();
                text.push_str(&body[..label_end]);
                spans.push(Span::new(start, text.len()).color(strom()).underline(strom().alpha(0.5)));
                links.push((start..text.len(), target.to_string()));
                rest = &body[label_end + 2 + target.len() + 1..];
                continue;
            }
        }
        if let Some(body) = rest.strip_prefix('*').or_else(|| rest.strip_prefix('_')) {
            let mark = &rest[..1];
            if let Some(end) = body.find(mark).filter(|e| *e > 0) {
                let start = text.len();
                text.push_str(&body[..end]);
                spans.push(Span::new(start, text.len()).italic());
                rest = &body[end + 1..];
                continue;
            }
        }
        // Step past the first scalar, not the first byte: German text starts with Ü or Ä.
        let first = rest.chars().next().map_or(1, char::len_utf8);
        let next = rest[first..]
            .find(['*', '`', '[', '_'])
            .map_or(rest.len(), |i| i + first);
        text.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    let _ = color;
    (text, spans, links)
}

fn rich(source: &str, font: TextStyle, color: Color) -> El {
    let (content, spans, links) = inline(source, color);
    let mut el = rune::rich(content, spans).font(font).color(color).w_full().wrap().selectable(true);
    for (range, target) in links {
        el = el.link(rune::Link::new(range, target));
    }
    el.on_link(follow)
}

fn follow(state: &mut State, target: &str, tx: &mut Tx) {
    if let Some(slug) = target.strip_prefix("/wiki/") {
        state.open_doc(slug.trim_end_matches('/'));
    } else if target.starts_with("zack://") {
        State::follow_link(state, target, tx);
    } else if target.starts_with("https://") || target.starts_with("http://") || target.starts_with("mailto:") {
        state.open_url(target, tx);
    } else if let Some(origin) = state.origin().filter(|_| target.starts_with('/')) {
        state.open_url(&format!("{origin}{target}"), tx);
    }
}

fn marker(content: El, body: El, indent: usize) -> El {
    row()
        .w_full()
        .pl(indent as f32 * 20.0)
        .gap(10.0)
        .items_start()
        .child(el().w(18.0).h(24.0).center().child(content))
        .child(col().grow(1.0).min_w(0.0).child(body))
}

pub fn render(state: &State, source: &str, title: &str) -> El {
    let mut page = col()
        .key("doc")
        .w_full()
        .gap(14.0)
        .pt(6.0)
        .child(label(title, H1, text_1()).w_full().wrap().pb(6.0));
    let mut skipped_title = false;
    for block in blocks(source) {
        let element = match block {
            Block::Heading(1, text) if !skipped_title && text == title => {
                skipped_title = true;
                continue;
            }
            Block::Heading(level, text) => {
                let font = match level {
                    1 => H1,
                    2 => H2,
                    _ => H3,
                };
                rich(text, font, text_1()).pt(if level <= 2 { 14.0 } else { 6.0 })
            }
            Block::Paragraph(text) => rich(&text, LEDE, text_2()),
            Block::Bullet(text, None, indent) => {
                marker(el().size(5.0, 5.0).radius(3.0).fill(text_2()), rich(text, LEDE, text_2()), indent)
            }
            Block::Bullet(text, Some(done), indent) => {
                let box_ = if done {
                    el().size(16.0, 16.0)
                        .radius(5.0)
                        .center()
                        .gradient(hex("#ffffff"), hex("#b3bdd0"))
                        .shadow(0.0, 8.0, hex("#9fc0ff").alpha(0.5))
                        .child(icon(&icons::CHECK, 11.0, on_chrome()))
                } else {
                    el().size(16.0, 16.0).radius(5.0).border(1.4, Color::WHITE.alpha(0.45))
                };
                let body = if done {
                    let (content, ..) = inline(text, text_3());
                    rune::text(&content)
                        .font(LEDE)
                        .color(text_3())
                        .strike(0, content.len(), Some(text_3()))
                        .w_full()
                        .wrap()
                } else {
                    rich(text, LEDE, text_1())
                };
                marker(box_, body, indent)
            }
            Block::Numbered(number, text) => {
                marker(label(format!("{number}."), META_STRONG, text_3()), rich(text, LEDE, text_2()), 0)
            }
            Block::Quote(text) => rich(&text, LEDE, text_1())
                .pl(16.0)
                .border_sides([0.0, 0.0, 0.0, 2.0], strom()),
            Block::Rule => el().w_full().h(1.0).fill(line()),
            Block::Code(lang, _) if lang == "mermaid" || lang.split_whitespace().any(|w| w == "artifact") => {
                let (title, lede) = if lang == "mermaid" {
                    ("Diagramm", "Diagramme zeichnet Zack im Browser.")
                } else {
                    ("HTML-Artefakt", "Interaktive Seiten laufen im Browser.")
                };
                tile(row().w_full().padding(16.0).gap(14.0).center_y().radius(18.0))
                    .child(
                        el().size(40.0, 40.0)
                            .radius(12.0)
                            .center()
                            .conic_gradient([0.5, 0.5], 210f32.to_radians(), schimmer_stops())
                            .child(el().size(37.0, 37.0).radius(11.0).fill(ink()).center().child(icon(&icons::BOARD, 18.0, text_1()))),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .child(label(title, STRONG, text_1()))
                            .child(label(lede, META, text_3())),
                    )
                    .child(ghost("doc-open-browser", "Im Browser öffnen", Some(&icons::EXTERNAL), State::open_in_browser))
            }
            Block::Code(_, code) => well(
                col()
                    .w_full()
                    .padding(14.0)
                    .radius(14.0)
                    .child(label(code, CODE, text_1()).w_full().wrap_anywhere().selectable(true)),
            ),
            Block::Table(rows) => {
                let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                let mut table = col()
                    .w_full()
                    .radius(14.0)
                    .border(1.0, line_strong())
                    .clip_rounded(14.0);
                for (index, cells) in rows.iter().enumerate() {
                    let mut line_ = row()
                        .w_full()
                        .min_h(40.0)
                        .center_y()
                        .fill(if index == 0 { Color::WHITE.alpha(0.07) } else { Color::TRANSPARENT });
                    if index > 0 {
                        line_ = line_.border_sides([1.0, 0.0, 0.0, 0.0], line());
                    }
                    for column in 0..columns {
                        let text = cells.get(column).map_or("", String::as_str);
                        line_ = line_.child(
                            col()
                                .grow(1.0)
                                .w(0.0)
                                .min_w(0.0)
                                .px(14.0)
                                .py(9.0)
                                .child(rich(text, if index == 0 { META_STRONG } else { BODY }, if index == 0 { text_1() } else { text_2() })),
                        );
                    }
                    table = table.child(line_);
                }
                table
            }
        };
        page = page.child(element);
    }
    let _ = state;
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_blocks_the_wiki_uses() {
        let source = "# Titel\n\nEin **fetter** Satz mit [Link](/wiki/a).\n\n- [x] fertig\n- offen\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```mermaid\ngraph LR\n```\n\n```html artifact\n<p>x</p>\n```\n";
        let parsed = blocks(source);
        assert!(matches!(parsed[0], Block::Heading(1, "Titel")));
        assert!(matches!(parsed[2], Block::Bullet("fertig", Some(true), 0)));
        assert!(matches!(&parsed[4], Block::Table(rows) if rows.len() == 2));
        assert!(matches!(parsed[5], Block::Code("mermaid", _)));
        assert!(matches!(parsed[6], Block::Code("html artifact", _)));
        let (text, spans, links) = inline("Ein **fetter** Satz mit [Link](/wiki/a).", text_1());
        assert_eq!(text, "Ein fetter Satz mit Link.");
        assert_eq!(spans.len(), 2);
        assert_eq!(links[0].1, "/wiki/a");
        // German text: segments that start with a multibyte character.
        let (text, spans, _) = inline("Überblick: **Fett**–weiter, *kursiv*ä und `Code`ß", text_1());
        assert_eq!(text, "Überblick: Fett–weiter, kursivä und Codeß");
        assert_eq!(spans.len(), 3);
        assert!(blocks("Überblick\n\n- Ärzte").len() == 2);
    }
}
