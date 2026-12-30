//! What somebody wrote in an editor of the other program, as text.

/// Text with its lines, lists and addresses. Styles, scripts, pictures and comments are left out.
pub(super) fn plain(html: &str) -> String {
    let mut out = Out::default();
    let mut rest = html;
    let mut link: Option<(String, usize)> = None;
    // Inside a point of a list a paragraph is only a line.
    let mut points = 0u32;
    while let Some(at) = rest.find(['<', '&']) {
        out.words(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('&') {
            let (sign, after) = entity(rest);
            out.sign(sign);
            rest = after;
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let begins =
            rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let Some(end) = end(rest).filter(|_| begins) else {
            out.words(&rest[..1]);
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let (closes, tag) = match tag.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, tag),
        };
        let name = tag
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match &*name {
            "script" | "style" | "head" | "title" if !closes => {
                // Nothing in there was written by anybody.
                let low = rest.to_ascii_lowercase();
                let close = low.find(&format!("</{name}")).unwrap_or(rest.len());
                rest = &rest[close..];
            }
            "br" => out.line(1),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "table" | "ul"
            | "ol" | "pre" => out.line(if points > 0 { 1 } else { 2 }),
            "div" | "tr" | "section" | "article" | "hr" => out.line(1),
            "li" if !closes => {
                points += 1;
                out.line(1);
                out.words("- ");
            }
            "li" => {
                points = points.saturating_sub(1);
                out.line(1);
            }
            "td" | "th" if closes => out.words(" "),
            "a" if !closes => link = address(tag).map(|to| (to, out.text.len())),
            "a" => {
                if let Some((to, from)) = link.take() {
                    let said = out.text.get(from..).unwrap_or_default().trim();
                    // Whoever wrote the address itself does not need it twice.
                    let bare = to.trim_start_matches("mailto:").trim_end_matches('/');
                    let bare = bare.split_once("://").map_or(bare, |(_, rest)| rest);
                    if !said.is_empty() && !said.contains(bare) && !to.starts_with('#') {
                        out.words(&format!(" ({})", to.trim_start_matches("mailto:")));
                    }
                }
            }
            _ => {}
        }
    }
    out.words(rest);
    out.text.trim_end().to_owned()
}
/// Where a tag ends. A `>` between quotes does not end it.
fn end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(at),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    // A quote that never ends is a mistake of whoever wrote it.
    tag.find('>')
}
fn address(tag: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let at = low.find("href=")? + 5;
    let value = tag.get(at..)?;
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
    let value = match quote {
        Some(q) => value[1..].split(q).next()?,
        None => value.split_whitespace().next()?,
    };
    let mut to = String::new();
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        to.push_str(&rest[..at]);
        let (sign, after) = entity(&rest[at..]);
        to.push(sign);
        rest = after;
    }
    to.push_str(rest);
    let fine = ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| to.to_ascii_lowercase().starts_with(s));
    fine.then_some(to)
}
/// The sign at the start of the text, and what follows it.
fn entity(text: &str) -> (char, &str) {
    let plain = ('&', &text[1..]);
    let Some(end) = text
        .char_indices()
        .take(12)
        .find(|(_, c)| *c == ';')
        .map(|(at, _)| at)
    else {
        return plain;
    };
    let name = &text[1..end];
    let number = name
        .strip_prefix('#')
        .and_then(|n| match n.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => n.parse().ok(),
        });
    const SIGNS: &[(&str, char)] = &[
        ("amp", '&'),
        ("lt", '<'),
        ("gt", '>'),
        ("quot", '"'),
        ("apos", '\''),
        ("nbsp", ' '),
        ("auml", 'ä'),
        ("ouml", 'ö'),
        ("uuml", 'ü'),
        ("Auml", 'Ä'),
        ("Ouml", 'Ö'),
        ("Uuml", 'Ü'),
        ("szlig", 'ß'),
        ("eacute", 'é'),
        ("egrave", 'è'),
        ("agrave", 'à'),
        ("ccedil", 'ç'),
        ("euro", '€'),
        ("pound", '£'),
        ("ndash", '–'),
        ("mdash", '—'),
        ("hellip", '…'),
        ("bull", '•'),
        ("middot", '·'),
        ("copy", '©'),
        ("reg", '®'),
        ("lsquo", '‘'),
        ("rsquo", '’'),
        ("ldquo", '“'),
        ("rdquo", '”'),
        ("bdquo", '„'),
        ("laquo", '«'),
        ("raquo", '»'),
        ("zwnj", ' '),
        ("shy", '\u{ad}'),
    ];
    let named = || SIGNS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    match number.and_then(char::from_u32).or_else(named) {
        Some('\0') | None => plain,
        Some(sign) => (sign, &text[end + 1..]),
    }
}

#[derive(Default)]
struct Out {
    text: String,
}
impl Out {
    /// Blanks count once, as a browser shows them.
    fn words(&mut self, text: &str) {
        for c in text.chars() {
            self.sign(c);
        }
    }
    fn sign(&mut self, c: char) {
        match c {
            // What nobody sees was not written.
            '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{feff}' | '\0' => {}
            c if c.is_whitespace() => {
                if !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
                    self.text.push(' ');
                }
            }
            c => self.text.push(c),
        }
    }
    /// At least so many ends of a line.
    fn line(&mut self, n: usize) {
        while self.text.ends_with(' ') && !self.text.ends_with("- ") {
            self.text.pop();
        }
        // A paragraph in a list stays in its line.
        if self.text.is_empty() || self.text.ends_with("- ") {
            return;
        }
        let has = self.text.len() - self.text.trim_end_matches('\n').len();
        for _ in has..n {
            self.text.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn what_was_written_stays_and_what_was_drawn_goes() {
        for (html, text) in [
            ("Just words", "Just words"),
            ("a &lt; b &amp;&amp; c", "a < b && c"),
            ("3 < 4 and 5 > 4", "3 < 4 and 5 > 4"),
            ("<p>One</p><p>Two<br>Three</p>", "One\n\nTwo\nThree"),
            (
                "<div style=\"x>y\">Gr&uuml;&szlig;e,&nbsp;<b>Mia</b></div>",
                "Grüße, Mia",
            ),
            (
                "<ul><li><p>first</p></li><li>second</li></ul>end",
                "- first\n- second\n\nend",
            ),
            (
                "<style>p{color:red}</style><!-- no --><script>bad()</script>Good<img src=x>",
                "Good",
            ),
            (
                "See <a href=\"https://example.com/a?b=1&amp;c=2\">the plan</a>.",
                "See the plan (https://example.com/a?b=1&c=2).",
            ),
            (
                "<a href='https://example.com/'>example.com</a>",
                "example.com",
            ),
            ("<a href='javascript:x()'>press</a>", "press"),
            ("&#8364; 5 &#x41;&unknown; R&D", "€ 5 A&unknown; R&D"),
            (
                "<table><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></table>",
                "a b\nc",
            ),
            ("<script>never ends", ""),
            ("<p title=\"open>text</p>", "text"),
        ] {
            assert_eq!(plain(html), text, "{html}");
        }
    }
}
