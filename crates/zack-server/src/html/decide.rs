//! All of a decision that is too long for its card. The last part carries the button, so
//! nobody approves what they had no chance to read.
use super::{home::*, lists::*, long::*, *};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kin {
    Head,
    Plain,
    Gone,
    New,
}
type Row = (Kin, String);
/// Characters in one row. Escaped it still fits on a page.
const ROW: usize = 800;
/// Unchanged lines around a change.
const AROUND: usize = 2;
/// Lines compared one by one. Longer texts are shown as replaced in one block.
const COMPARED: usize = 1_500;

/// Characters that a page would leave out are named, so they cannot hide anything.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if unprintable(c) {
            let _ = write!(out, "⟨U+{:04X}⟩", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}
fn push(out: &mut Vec<Row>, kin: Kin, text: &str) {
    for line in plain(text).split('\n') {
        let mut rest = line;
        loop {
            // Between two words, as long as there are any.
            let end = rest.char_indices().nth(ROW).map_or(rest.len(), |(at, _)| {
                rest[..at].rfind(' ').map_or(at, |space| space + 1)
            });
            out.push((kin, rest[..end].into()));
            rest = &rest[end..];
            if rest.is_empty() {
                break;
            }
        }
    }
}
/// The lines that go and come, with a little of what stays around them.
fn compared(before: &str, after: &str) -> Vec<Row> {
    let (a, b): (Vec<&str>, Vec<&str>) =
        (before.split('\n').collect(), after.split('\n').collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let rest = a.len().min(b.len()) - head;
    let tail = a.iter().rev().zip(b.iter().rev()).take(rest);
    let tail = tail.take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut steps: Vec<(Kin, &str)> = a[..head].iter().map(|l| (Kin::Plain, *l)).collect();
    if x.len() > COMPARED || y.len() > COMPARED {
        steps.extend(x.iter().map(|l| (Kin::Gone, *l)));
        steps.extend(y.iter().map(|l| (Kin::New, *l)));
    } else {
        // The longest common lines, counted from the end.
        let width = y.len() + 1;
        let mut common = vec![0_u16; (x.len() + 1) * width];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                common[i * width + j] = if x[i] == y[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() || j < y.len() {
            if i < x.len() && j < y.len() && x[i] == y[j] {
                steps.push((Kin::Plain, x[i]));
                (i, j) = (i + 1, j + 1);
            } else if j == y.len()
                || i < x.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]
            {
                steps.push((Kin::Gone, x[i]));
                i += 1;
            } else {
                steps.push((Kin::New, y[j]));
                j += 1;
            }
        }
    }
    steps.extend(a[a.len() - tail..].iter().map(|l| (Kin::Plain, *l)));

    let near = |n: usize| {
        let around = n.saturating_sub(AROUND)..(n + AROUND + 1).min(steps.len());
        steps[around].iter().any(|(kin, _)| *kin != Kin::Plain)
    };
    let (mut out, mut skipped) = (vec![], false);
    for (n, (kin, text)) in steps.iter().enumerate() {
        if near(n) {
            push(&mut out, *kin, text);
            skipped = false;
        } else if !skipped {
            push(&mut out, Kin::Plain, "…");
            skipped = true;
        }
    }
    out
}
/// What a person calls a field of a change.
pub(super) fn label(name: &str) -> String {
    match name {
        "markdown" | "body" => "Text".into(),
        "slug" => "Page name".into(),
        "due_on" => "Due".into(),
        "planned_on" => "Planned".into(),
        "renew_backlog" => "Keep in the backlog".into(),
        _ => {
            let mut letters = name.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            first.unwrap_or_default() + &letters.as_str().replace('_', " ")
        }
    }
}
/// The first sentence of a long question, and the rest.
pub(super) fn sentence(text: &str) -> (&str, &str) {
    if text.chars().count() <= 160 {
        return (text, "");
    }
    let mut last = ' ';
    for (n, (at, c)) in text.char_indices().enumerate() {
        if n > 200 {
            break;
        }
        if c == '\n' && n > 0 || n > 20 && c == ' ' && matches!(last, '.' | '?' | '!') {
            return (&text[..at], text[at..].trim_start());
        }
        last = c;
    }
    (text, "")
}
/// The lines of all changes, each field under its name.
fn changed(d: &Decision) -> Vec<Row> {
    let mut out = vec![];
    for (name, before, after) in &d.changes {
        push(&mut out, Kin::Head, name);
        if before.is_empty() {
            push(&mut out, Kin::New, after);
        } else {
            out.extend(compared(before, after));
        }
    }
    out
}
/// The beginning of a change that is too long for its card, about one screen of a phone.
pub(super) fn excerpt(d: &Decision) -> String {
    let mut out = String::from("<div class=\"whole\">");
    let mut left = 900;
    for row in changed(d) {
        let piece = markup(&row);
        if piece.len() > left {
            out.push_str("<p>…</p>");
            break;
        }
        left -= piece.len();
        out.push_str(&piece);
    }
    out + "</div>"
}
/// Everything the card may have cut.
fn everything(d: &Decision) -> Vec<Row> {
    let mut out = vec![];
    let mut say = |head: &str, text: &str| {
        push(&mut out, Kin::Head, head);
        push(&mut out, Kin::Plain, text);
    };
    say(&format!("From {}", d.requester), &d.question);
    if !d.context.is_empty() {
        say("Why", &d.context.join("\n\n"));
    }
    if !d.keys.is_empty() {
        say("Keys", &d.keys.join("\n"));
    }
    for (n, option) in d.options.iter().enumerate() {
        say(&format!("Answer {}", n + 1), option);
    }
    out.extend(changed(d));
    out
}
fn markup((kin, text): &Row) -> String {
    let text = esc(text);
    match kin {
        Kin::Head => format!("<h2>{text}</h2>"),
        Kin::Plain => format!("<p>{text}</p>"),
        Kin::Gone => format!("<del>{text}</del>"),
        Kin::New => format!("<ins>{text}</ins>"),
    }
}
fn leaves(rows: &[Row]) -> Vec<std::ops::Range<usize>> {
    let (mut found, mut start, mut size) = (vec![], 0, 0);
    for (n, row) in rows.iter().enumerate() {
        let weight = markup(row).len();
        if size + weight > PART + 1_500 && n > start {
            found.push(start..n);
            (start, size) = (n, 0);
        }
        size += weight;
    }
    found.push(start..rows.len());
    found
}
/// What the token on the last part stands for.
pub(super) fn read_to_the_end(d: &Decision) -> String {
    format!("/approve/{}/all#{}", d.id, d.rev)
}

pub(super) async fn all(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let Ok(id) = id.parse::<Id>() else {
        return failed(ErrorCode::NotFound);
    };
    let path = format!("/approve/{id}");
    signed(&app, request, &path, async |caller, look| {
        let d = decision(&app, &caller, id)
            .await?
            .ok_or(ErrorCode::NotFound)?;
        if d.withheld {
            return Ok(withheld(403));
        }
        let rows = everything(&d);
        let leaves = leaves(&rows);
        let (number, range) = pick(&leaves, &look.part);
        let text: String = rows[range].iter().map(markup).collect();
        let last = number == leaves.len();
        let mut main = format!(
            "<div class=\"bar\"><p><a href=\"{path}\">← Back to the decision</a></p></div><article class=\"card whole\">{text}{}",
            turn(&format!("{path}/all"), number, leaves.len())
        );
        if last && d.open() && d.blocked() == Some(TOO_LARGE) {
            let _ = write!(
                main,
                "<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><input type=\"hidden\" name=\"whole\" value=\"{}\"><button class=\"p\" name=\"action\" value=\"approve\">Approve</button><button name=\"action\" value=\"reject\">Reject</button></form>",
                csrf(&app, &holder(&caller), &path),
                d.rev,
                csrf(&app, &holder(&caller), &read_to_the_end(&d))
            );
        }
        main.push_str("</article>");
        Ok(shell(200, "Decision", Tab::Inbox, &main))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &[Row]) -> String {
        let sign = |kin| match kin {
            Kin::Head => "#",
            Kin::Plain => " ",
            Kin::Gone => "-",
            Kin::New => "+",
        };
        let lines: Vec<_> = rows
            .iter()
            .map(|(k, t)| format!("{}{t}", sign(*k)))
            .collect();
        lines.join("|")
    }
    #[test]
    fn a_comparison_shows_every_change() {
        assert_eq!(text(&compared("a\nb\nc", "a\nx\nc")), " a|-b|+x| c");
        let long: Vec<String> = (0..40).map(|n| format!("l{n}")).collect();
        let mut new = long.clone();
        new[20] = "changed".into();
        new.remove(3);
        assert_eq!(
            text(&compared(&long.join("\n"), &new.join("\n"))),
            " …| l1| l2|-l3| l4| l5| …| l18| l19|-l20|+changed| l21| l22| …"
        );
        // The tail may not overlap the head.
        assert_eq!(text(&compared("a\na", "a")), " a|-a");
        assert_eq!(text(&compared("", "a")), "-|+a");
        // Nothing hides in characters without a shape.
        assert_eq!(text(&compared("a", "a\u{202E}")), "-a|+a⟨U+202E⟩");
    }
    #[test]
    fn a_long_line_breaks_between_words_and_loses_nothing() {
        let words = "two suppliers ".repeat(200);
        for line in [
            words.clone(),
            "é".repeat(2_000),
            format!(" {}", "x".repeat(2_000)),
        ] {
            let mut rows = vec![];
            push(&mut rows, Kin::Plain, &line);
            assert!(rows.len() > 2 && rows.iter().all(|(_, t)| t.chars().count() <= ROW));
            assert_eq!(
                rows.iter().map(|(_, t)| t.as_str()).collect::<String>(),
                line
            );
            assert!(line != words || rows.iter().all(|(_, t)| t.ends_with(' ')));
        }
    }
    #[test]
    fn a_long_question_starts_with_one_sentence() {
        assert_eq!(sentence("Go? Now."), ("Go? Now.", ""));
        let more = "Because of many things. ".repeat(12);
        let long = format!("Which of these plans fits best? {more}");
        assert_eq!(
            sentence(&long),
            ("Which of these plans fits best?", more.as_str())
        );
        let lines = format!("Pick one\n\n{more}");
        assert_eq!(sentence(&lines), ("Pick one", more.as_str()));
        // Nothing to cut at, so nothing is cut.
        let one = "é".repeat(500);
        assert_eq!(sentence(&one), (one.as_str(), ""));
    }
    #[test]
    fn fields_have_names_for_people() {
        for (name, said) in [
            ("markdown", "Text"),
            ("title", "Title"),
            ("some_thing", "Some thing"),
            ("", ""),
        ] {
            assert_eq!(label(name), said);
        }
    }
    #[test]
    fn large_texts_split_into_pages() {
        let before = "\"quoted\"\n".repeat(3_000);
        let after = "'other'\n".repeat(3_000);
        let rows = compared(&before, &after);
        assert_eq!(rows.iter().filter(|r| r.0 == Kin::New).count(), 3_000);
        let mut at = 0;
        for part in leaves(&rows) {
            assert_eq!(part.start, at);
            at = part.end;
            let size: usize = rows[part].iter().map(|r| markup(r).len()).sum();
            assert!(size <= PART + 1_500, "{size}");
        }
        assert_eq!(at, rows.len());
        let mut wide = vec![];
        push(&mut wide, Kin::New, &"\"".repeat(5_000));
        assert!(leaves(&wide).len() > 1);
    }
}
