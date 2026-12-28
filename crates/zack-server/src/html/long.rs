//! Long and hostile text on small pages: split into parts, escaped without loss, and put
//! back together after an edit.
use super::esc;
use std::ops::Range;

/// Bytes of markup one part may take. The rest of a page has room next to it.
pub(super) const PART: usize = 5_500;
/// A line without a break is split after about this many characters.
const RUN: usize = 1_000;

/// Escaped for a text field a person edits. Unlike `esc` it keeps every character, so saving a
/// text nobody touched changes nothing. A sign is only escaped where it could begin something,
/// so a text full of them does not grow many times over.
pub(super) fn typed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let next = rest.peek().copied().unwrap_or('/');
        match c {
            '&' if next.is_alphanumeric() || "#/".contains(next) => out.push_str("&amp;"),
            '<' if next.is_alphabetic() || "/!?".contains(next) => out.push_str("&lt;"),
            c => out.push(c),
        }
    }
    out
}
/// The same for the value of an attribute.
pub(super) fn exact(text: &str) -> String {
    typed(text).replace('"', "&quot;")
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

/// Pieces of a line with at most `max` characters, split between two words where it has any.
pub(super) fn runs(line: &str, max: usize) -> impl Iterator<Item = &str> {
    let mut rest = line;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = match rest.char_indices().nth(max) {
            Some((end, _)) => rest[..end].rfind(' ').map_or(end, |space| space + 1),
            None => rest.len(),
        };
        let (piece, after) = rest.split_at(end);
        rest = after;
        Some(piece)
    })
}
/// Pieces of whole lines. Only a line longer than `RUN` is split.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n').flat_map(|line| runs(line, RUN))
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

/// Where an edit belongs when the text may have changed since. All places are in the text as
/// it is now.
#[derive(Debug, PartialEq)]
pub(super) enum Merge {
    /// It replaces what nobody else touched. Changes elsewhere are kept.
    Clean(Range<usize>),
    /// Somebody else changed this part too.
    Clash(Range<usize>),
    /// The part cannot be found any more, or not without a doubt.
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
    let theirs = |here: Range<usize>| match &now[here.clone()] {
        text if text == old || text == mine => Merge::Clean(here),
        _ => Merge::Clash(here),
    };
    let around =
        now.len() >= before.len() + after.len() && now.starts_with(before) && now.ends_with(after);
    let held = around.then(|| theirs(before.len()..now.len() - after.len()));
    if let Some(Merge::Clean(here)) = held {
        return Merge::Clean(here);
    }
    // Its own text says where it is, if both versions have it exactly once and as whole lines.
    let edge =
        |text: &str, at: usize| at == 0 || at == text.len() || text.as_bytes()[at - 1] == b'\n';
    if let Some(at) = place(base, now, old) {
        // The same edit may be there already, around what it replaced. A page that always
        // looked like that does not tell.
        let there = |text: &str, at: usize| {
            let start = at.checked_sub(mine.find(old)?)?;
            let here = start..start + mine.len();
            (text.get(here.clone()) == Some(mine)).then_some(here)
        };
        if let Some(here) = there(now, at).filter(|_| there(base, range.start).is_none()) {
            return Merge::Clean(here);
        }
        let here = at..at + old.len();
        if edge(now, here.start) >= edge(base, range.start)
            && edge(now, here.end) >= edge(base, range.end)
        {
            return Merge::Clean(here);
        }
    }
    if let Some(clash) = held {
        return clash;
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
        (Some(start), Some(end)) if start <= end => theirs(start..end),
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
/// Where `part` is in `now`, if both versions have it exactly once.
fn place(base: &str, now: &str, part: &str) -> Option<usize> {
    only(base, part).and_then(|_| only(now, part))
}
/// Where the block begins in which the first difference between two versions is.
pub(super) fn passage(old: &str, new: &str) -> Option<usize> {
    let same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b);
    let mut at = same.count();
    if at == new.len() && at == old.len() {
        return None;
    }
    while !new.is_char_boundary(at) {
        at -= 1;
    }
    Some(new[..at].rfind("\n\n").map_or(0, |end| end + 2))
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
    /// The text after the edit, or what `merge` says instead.
    fn merged(base: &str, now: &str, range: Range<usize>, mine: &str) -> Result<String, Merge> {
        match merge(base, now, range, mine) {
            Merge::Clean(at) => Ok([&now[..at.start], mine, &now[at.end..]].concat()),
            other => Err(other),
        }
    }
    #[test]
    fn edits_survive_changes_elsewhere() {
        let base = "one\ntwo\nthree\n";
        let two = 4..8;
        let clean = |text: &str| Ok(text.to_owned());
        let clash = |range| Err(Merge::Clash(range));
        assert_eq!(
            merged(base, base, two.clone(), "2\n"),
            clean("one\n2\nthree\n")
        );
        let now = "zero\none\ntwo\nthree\nfour\n";
        assert_eq!(
            merged(base, now, two.clone(), "2\n"),
            clean("zero\none\n2\nthree\nfour\n")
        );
        // Something new right above it is no change of the line itself.
        assert_eq!(
            merged(base, "one\nnew\ntwo\nthree\n", two.clone(), "2\n"),
            clean("one\nnew\n2\nthree\n")
        );
        // Both changed the same line.
        assert_eq!(
            merged(base, "one\nTWO!\nthree\n", two.clone(), "2\n"),
            clash(4..9)
        );
        // Both wrote the same.
        assert_eq!(
            merged(base, "one\n2\nthree\n", two.clone(), "2\n"),
            clean("one\n2\nthree\n")
        );
        // Both changed the same line, and somebody wrote above and below it as well.
        let busy = "zero\none\nTWO!\nthree\nfour\n";
        assert_eq!(merged(base, busy, two.clone(), "2\n"), clash(9..14));
        assert_eq!(merged(base, busy, two.clone(), "TWO!\n"), clean(busy));
        // The same edit once more, after somebody wrote above it, adds nothing.
        for mine in ["two\nmore\n", "more\ntwo\n", "2\n"] {
            let now = format!("zero\none\n{mine}three\n");
            assert_eq!(merged(base, &now, two.clone(), mine), clean(&now));
        }
        // A line that was there before is no sign of it.
        assert_eq!(
            merged(base, "zero\none\ntwo\nthree\n", two.clone(), "two\nthree\n"),
            clean("zero\none\ntwo\nthree\nthree\n")
        );
        // The same at the first and the last line.
        assert_eq!(merged(base, "1\ntwo\n3\n", 0..4, "I\n"), clash(0..2));
        assert_eq!(merged(base, "1\ntwo\n3\n", 8..14, "3!\n"), clash(6..8));
        // A line next to it that is there twice says nothing, the two together do.
        let twins = "a\nx\nold\nx\nb\n";
        let now = "a!\nx\nnew\nx\nb\nc\n";
        assert_eq!(merged(twins, now, 4..8, "mine\n"), Err(Merge::Lost));
        let now = "0\na\nx\nnew\nx\nb\n";
        assert_eq!(merged(twins, now, 4..8, "mine\n"), clash(6..10));
        assert_eq!(merged(base, "else", two.clone(), "2\n"), Err(Merge::Lost));
        assert_eq!(
            merged(base, "a\ntwo\ntwo\nb\n", two, "2\n"),
            Err(Merge::Lost)
        );
        assert_eq!(merged("é", "é", 1..2, "x"), Err(Merge::Lost));
        // The whole page is always found again, and never as a piece of another word.
        assert_eq!(merged("a", "b", 0..1, "c"), clash(0..1));
        assert_eq!(merged("word", "password", 0..4, "c"), clash(0..8));
        assert_eq!(merged("", "", 0..0, "c"), clean("c"));
    }
    #[test]
    fn a_part_that_is_there_twice_is_never_guessed() {
        let part = "the same line\n".repeat(5);
        let base = part.repeat(2);
        // Somebody replaced the first copy and wrote below the second. What is left of the two
        // is not the one this edit is about.
        let now = format!("Other editor\n{part}Last line\n");
        let found = merge(&base, &now, 0..part.len(), "Mine\n");
        assert_eq!(found, Merge::Lost);
        // The other way round: once in the old version, twice now.
        let base = format!("above\n{part}below\n");
        let now = format!("new\n{part}above\n{part}below\n");
        let here = now.rfind(&part).unwrap();
        let found = merge(&base, &now, 6..6 + part.len(), "Mine\n");
        assert_eq!(found, Merge::Clean(here..here + part.len()));
        let now = format!("new\n{part}other\n{part}end\n");
        let found = merge(&base, &now, 6..6 + part.len(), "Mine\n");
        assert_eq!(found, Merge::Lost);
    }
    #[test]
    fn a_saved_page_opens_where_it_was_changed() {
        let old = "# One\n\nfirst é\n\nsecond\nline\n\nthird";
        for (new, start) in [
            (old.replace("line", "word"), Some("second")),
            (old.replace('é', "è"), Some("first")),
            (old.replace("One", "Two"), Some("# Two")),
            (format!("{old}!"), Some("third")),
            (old.replace("\n\nthird", ""), Some("second")),
            (old.into(), None),
        ] {
            let at = passage(old, &new);
            assert_eq!(at.is_some(), start.is_some());
            assert!(at.is_none_or(|at| new[at..].starts_with(start.unwrap())));
        }
    }
    #[test]
    fn fields_keep_every_character() {
        assert_eq!(exact("\t<a>\u{202E}\"&"), "\t&lt;a>\u{202E}&quot;&amp;");
        // Nothing that is left as it is can end a field or begin a name.
        assert_eq!(
            typed("</textarea>&lt;&#39;<"),
            "&lt;/textarea>&amp;lt;&amp;#39;&lt;"
        );
        assert_eq!(typed("a & b < c <3 && \""), "a & b < c <3 && \"");
        assert!(typed(&"&".repeat(4_000)).len() < 4_010);
        assert!(typed(&"\"<>".repeat(1_000)).len() < 3_010);
        assert_eq!(fit("<<<", 9), "&lt;&lt;…");
        assert_eq!(fit("abc", 3), "abc");
        assert!(fits("abc", 3) && !fits("<bc", 3));
        assert_eq!(tidy("a\r\nb\rc\n"), "a\nb\nc\n");
        assert_eq!(encode("a b&c=é"), "a%20b%26c%3D%C3%A9");
    }
}
