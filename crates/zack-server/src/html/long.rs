//! Long and hostile text on small pages: split into parts, escaped without loss, and put
//! back together after an edit.
use super::esc;
use std::ops::Range;

/// Bytes of markup one part may take. The rest of a page has room next to it.
pub(super) const PART: usize = 5_500;
/// A line without a break is split after about this many characters.
const RUN: usize = 1_000;

/// Escaped for a field a person edits. Unlike `esc` it keeps every character, so saving a
/// text nobody touched changes nothing.
pub(super) fn exact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}
/// Escaped and cut so that the markup stays within `max` bytes.
pub(super) fn fit(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let piece = esc(c.encode_utf8(&mut [0; 4]));
        if out.len() + piece.len() > max {
            out.push('…');
            break;
        }
        out.push_str(&piece);
    }
    out
}
/// Whether `fit` shows all of it.
pub(super) fn fits(text: &str, max: usize) -> bool {
    text.len() <= max && esc(text).len() <= max
}
/// Browsers send line breaks as CRLF. Zack stores LF.
pub(super) fn tidy(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}
/// For a value in the query of a link.
pub(super) fn encode(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            out.push(byte.into());
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Pieces of whole lines. Only a line longer than `RUN` is split, at a space if it has one.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n').flat_map(|line| {
        let mut rest = line;
        std::iter::from_fn(move || {
            if rest.is_empty() {
                return None;
            }
            let end = match rest.char_indices().nth(RUN) {
                Some((end, _)) => rest[..end].rfind(' ').map_or(end, |space| space + 1),
                None => rest.len(),
            };
            let (piece, after) = rest.split_at(end);
            rest = after;
            Some(piece)
        })
    })
}
/// Cuts a text into parts whose markup stays within `PART`, by `weigh`. The parts follow each
/// other without a gap. A part ends before a heading or after an empty line where it can.
pub(super) fn parts(text: &str, weigh: impl Fn(&str) -> usize) -> Vec<Range<usize>> {
    let mut found = vec![];
    // `good` is the latest place in this part where a reader would turn the page.
    let (mut start, mut at, mut size) = (0, 0, 0);
    let mut good: Option<(usize, usize)> = None;
    let mut empty = false;
    for piece in pieces(text) {
        let weight = weigh(piece).max(piece.len());
        if (piece.starts_with('#') || empty) && size > PART / 3 {
            good = Some((at, size));
        }
        empty = piece.trim().is_empty();
        if size + weight > PART && at > start {
            let (end, before) = good.take().unwrap_or((at, size));
            found.push(start..end);
            start = end;
            size -= before;
            // What moved on may be too long together with this piece.
            if size + weight > PART && at > start {
                found.push(start..at);
                start = at;
                size = 0;
            }
        }
        size += weight;
        at += piece.len();
    }
    found.push(start..text.len());
    found
}
/// The part a link asks for, counted from 1, and how many there are.
pub(super) fn pick(parts: &[Range<usize>], asked: &str) -> (usize, Range<usize>) {
    let last = parts.len();
    let number = asked.parse::<usize>().unwrap_or(1).clamp(1, last);
    (number, parts[number - 1].clone())
}
/// Links to the parts before and after this one.
pub(super) fn turn(path: &str, number: usize, of: usize) -> String {
    if of < 2 {
        return String::new();
    }
    let link = |to: usize, label: &str| format!("<a href=\"{path}?part={to}\">{label}</a>");
    format!(
        "<p class=\"turn\">{}<span>Part {number} of {of}</span>{}</p>",
        if number > 1 {
            link(number - 1, "← Back")
        } else {
            String::new()
        },
        if number < of {
            link(number + 1, "Read on →")
        } else {
            String::new()
        }
    )
}

/// What becomes of an edit when the text may have changed since.
#[derive(Debug, PartialEq)]
pub(super) enum Merge {
    /// The whole text with the edit in place. Changes elsewhere are kept.
    Clean(String),
    /// The same lines changed on both sides. This is where they are now.
    Clash(Range<usize>),
    /// The edited lines cannot be found any more.
    Lost,
}
/// `mine` replaces `range` of `base`. `now` is what is stored at this moment.
pub(super) fn merge(base: &str, now: &str, range: Range<usize>, mine: &str) -> Merge {
    let (Some(before), Some(old), Some(after)) = (
        base.get(..range.start),
        base.get(range.clone()),
        base.get(range.end..),
    ) else {
        return Merge::Lost;
    };
    let put = |at: Range<usize>| Merge::Clean([&now[..at.start], mine, &now[at.end..]].concat());
    if now.len() >= before.len() + after.len() && now.starts_with(before) && now.ends_with(after) {
        let here = before.len()..now.len() - after.len();
        let theirs = &now[here.clone()];
        return if theirs == old || theirs == mine {
            put(here)
        } else {
            Merge::Clash(here)
        };
    }
    if let Some(at) = only(now, old) {
        return put(at..at + old.len());
    }
    // Both sides changed these lines, and something else changed too. The place is between the
    // lines around it, as long as each of them is there once.
    let start = if before.is_empty() {
        Some(0)
    } else {
        ends(before).find_map(|near| Some(place(base, now, near)? + near.len()))
    };
    let end = if after.is_empty() {
        Some(now.len())
    } else {
        starts(after).find_map(|near| place(base, now, near))
    };
    match (start, end) {
        (Some(start), Some(end)) if start <= end => {
            if now[start..end] == *mine {
                put(start..end)
            } else {
                Merge::Clash(start..end)
            }
        }
        _ => Merge::Lost,
    }
}
/// Where `part` is in `text`, if it is there exactly once and says anything.
fn only(text: &str, part: &str) -> Option<usize> {
    let mut places = text.match_indices(part);
    match (places.next(), places.next()) {
        (Some((at, _)), None) if !part.trim().is_empty() => Some(at),
        _ => None,
    }
}
fn place(base: &str, now: &str, near: &str) -> Option<usize> {
    only(base, near).and_then(|_| only(now, near))
}
/// How many lines around an edit help to find it again.
const NEAR: usize = 12;
/// The first line of a text, the first two, and so on.
fn starts(text: &str) -> impl Iterator<Item = &str> {
    let ends = text.split_inclusive('\n').scan(0, |at, line| {
        *at += line.len();
        Some(*at)
    });
    ends.take(NEAR).map(|at| &text[..at])
}
/// The last line of a text, the last two, and so on.
fn ends(text: &str) -> impl Iterator<Item = &str> {
    let starts = text
        .split_inclusive('\n')
        .rev()
        .scan(text.len(), |at, line| {
            *at -= line.len();
            Some(*at)
        });
    starts.take(NEAR).map(|at| &text[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_cover_the_text_and_stay_small() {
        let weigh = |piece: &str| esc(piece).len();
        let prose = "# One\nA line of text that says something.\n\n".repeat(900);
        for text in [
            String::new(),
            "short".into(),
            prose.clone(),
            "\"".repeat(100_000),
            "é".repeat(40_000),
            "word ".repeat(30_000),
            "x\n".repeat(20_000),
        ] {
            let parts = parts(&text, weigh);
            let mut at = 0;
            for part in &parts {
                assert_eq!(part.start, at);
                assert!(text.is_char_boundary(part.end));
                // One run of quotes alone is 6,000 bytes of markup.
                assert!(weigh(&text[part.clone()]) <= PART.max(6 * RUN));
                assert!(part.end > part.start || text.is_empty());
                at = part.end;
            }
            assert_eq!(at, text.len());
        }
        for part in &parts(&prose, weigh)[1..] {
            assert!(prose[part.start..].starts_with("# One"));
        }
        let three = [0..1, 1..2, 2..3];
        for (asked, number) in [("", 1), ("0", 1), ("2", 2), ("99", 3), ("x", 1)] {
            assert_eq!(pick(&three, asked).0, number, "{asked}");
        }
    }
    #[test]
    fn edits_survive_changes_elsewhere() {
        let base = "one\ntwo\nthree\n";
        let two = 4..8;
        let clean = |text: &str| Merge::Clean(text.into());
        assert_eq!(
            merge(base, base, two.clone(), "2\n"),
            clean("one\n2\nthree\n")
        );
        let now = "zero\none\ntwo\nthree\nfour\n";
        assert_eq!(
            merge(base, now, two.clone(), "2\n"),
            clean("zero\none\n2\nthree\nfour\n")
        );
        // Both changed the same line.
        assert_eq!(
            merge(base, "one\nTWO!\nthree\n", two.clone(), "2\n"),
            Merge::Clash(4..9)
        );
        // Both wrote the same.
        assert_eq!(
            merge(base, "one\n2\nthree\n", two.clone(), "2\n"),
            clean("one\n2\nthree\n")
        );
        // Both changed the same line, and somebody wrote above and below it as well.
        let busy = "zero\none\nTWO!\nthree\nfour\n";
        assert_eq!(merge(base, busy, two.clone(), "2\n"), Merge::Clash(9..14));
        assert_eq!(merge(base, busy, two.clone(), "TWO!\n"), clean(busy));
        // The same at the first and the last line.
        assert_eq!(merge(base, "1\ntwo\n3\n", 0..4, "I\n"), Merge::Clash(0..2));
        assert_eq!(
            merge(base, "1\ntwo\n3\n", 8..14, "3!\n"),
            Merge::Clash(6..8)
        );
        // A line next to it that is there twice says nothing, the two together do.
        let twins = "a\nx\nold\nx\nb\n";
        let now = "a!\nx\nnew\nx\nb\nc\n";
        assert_eq!(merge(twins, now, 4..8, "mine\n"), Merge::Lost);
        let now = "0\na\nx\nnew\nx\nb\n";
        assert_eq!(merge(twins, now, 4..8, "mine\n"), Merge::Clash(6..10));
        assert_eq!(merge(base, "else", two.clone(), "2\n"), Merge::Lost);
        assert_eq!(merge(base, "a\ntwo\ntwo\nb\n", two, "2\n"), Merge::Lost);
        assert_eq!(merge("é", "é", 1..2, "x"), Merge::Lost);
        // The whole page is always found again.
        assert_eq!(merge("a", "b", 0..1, "c"), Merge::Clash(0..1));
        assert_eq!(merge("", "", 0..0, "c"), clean("c"));
    }
    #[test]
    fn fields_keep_every_character() {
        assert_eq!(exact("\t<a>\u{202E}\"&"), "\t&lt;a&gt;\u{202E}&quot;&amp;");
        assert_eq!(fit("<<<", 9), "&lt;&lt;…");
        assert_eq!(fit("abc", 3), "abc");
        assert!(fits("abc", 3) && !fits("<bc", 3));
        assert_eq!(tidy("a\r\nb\rc\n"), "a\nb\nc\n");
        assert_eq!(encode("a b&c=é"), "a%20b%26c%3D%C3%A9");
    }
}
