//! What was said in a meeting, from the files that Meet, Teams, Zoom and recorders write: who, when
//! and the words. Lines of one person that follow each other become one paragraph.
use std::fmt::Write;

/// Something somebody said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub who: String,
    /// Seconds from the start.
    pub at: Option<u32>,
    pub words: String,
}

/// "1:02:03", "02:03.450" or "00:02:03,450" as seconds.
fn clock(text: &str) -> Option<u32> {
    let whole = text.trim().split(['.', ',']).next()?;
    let parts: Vec<&str> = whole.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let digits = |p: &&str| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    parts.iter().all(digits).then_some(())?;
    let sum = parts.iter().map(|p| p.parse::<u32>().unwrap_or(0));
    Some(sum.fold(0, |all, n| all * 60 + n))
}
pub fn time(at: u32) -> String {
    match at / 3600 {
        0 => format!("{}:{:02}", at / 60, at % 60),
        h => format!("{h}:{:02}:{:02}", at / 60 % 60, at % 60),
    }
}
/// A name as people have one, and no sentence that happens to have a colon.
fn is_name(text: &str) -> bool {
    let words = text.split_whitespace().count();
    let sign = |c: char| c.is_alphanumeric() || " .-'’()_@&/,".contains(c);
    let first = text.chars().next();
    (1..=6).contains(&words)
        && text.chars().count() <= 60
        && text.chars().all(sign)
        && first.is_some_and(|c| c.is_uppercase() || c.is_numeric() || c == '@')
        && !["http", "https", "Re", "PS"].contains(&text)
}
/// "Mara Lind: What I mean is" as who and what.
fn spoken(line: &str) -> (Option<&str>, &str) {
    match line.split_once(':') {
        Some((who, words)) if is_name(who.trim()) && words.starts_with([' ', '\t']) => {
            (Some(who.trim()), words.trim())
        }
        _ => (None, line.trim()),
    }
}
/// Without the marks of a subtitle: `<v Mara Lind>`, `<i>`, `<00:01.000>`.
fn untagged(line: &str) -> (Option<String>, String) {
    let (mut who, mut out, mut rest) = (None, String::new(), line);
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        let Some((tag, more)) = after.split_once('>') else {
            out.push('<');
            rest = after;
            continue;
        };
        if let Some(name) = tag.strip_prefix('v').filter(|n| n.starts_with([' ', '.'])) {
            who = name.split_once(' ').map(|n| n.1.trim().to_owned());
        }
        rest = more;
    }
    out.push_str(rest);
    let plain = [
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&nbsp;", " "),
    ];
    for (from, to) in plain {
        out = out.replace(from, to);
    }
    (who, out)
}

/// "00:01.000 --> 00:03.000 align:start", and nothing that a person wrote behind it.
fn is_arrow(line: &str) -> bool {
    let Some((from, to)) = line.split_once("-->") else {
        return false;
    };
    let mut to = to.split_whitespace();
    let until = to.next().and_then(clock);
    clock(from).is_some() && until.is_some() && to.all(|w| w.contains(':'))
}
/// Whether the whole text is subtitles. One paragraph that is none makes it an ordinary text, for
/// nobody may lose a sentence of it.
fn are_subtitles(text: &str) -> bool {
    let lines: Vec<&str> = text.trim().lines().map(str::trim).collect();
    let vtt = lines.first().is_some_and(|l| l.starts_with("WEBVTT"));
    let blocks = lines.split(|l| l.is_empty()).filter(|b| !b.is_empty());
    let mut cues = 0;
    for (n, block) in blocks.enumerate() {
        let first = block[0];
        let note = ["NOTE", "STYLE", "REGION"]
            .iter()
            .any(|w| first.starts_with(w));
        if vtt && (n == 0 || note) {
            continue;
        }
        let id = vtt || first.bytes().all(|b| b.is_ascii_digit());
        if !is_arrow(first) && !(id && block.get(1).is_some_and(|l| is_arrow(l))) {
            return false;
        }
        cues += 1;
    }
    cues > 0
}

/// WebVTT and SubRip: a line with an arrow, and what is said until the next blank line.
fn subtitles(text: &str) -> Vec<Said> {
    let mut out: Vec<Said> = vec![];
    let mut open = false;
    for line in text.lines().map(str::trim) {
        if let Some((from, _)) = line.split_once("-->") {
            let at = clock(from);
            out.push(Said {
                at,
                ..Said::default()
            });
            open = true;
        } else if line.is_empty() {
            open = false;
        } else if open && let Some(cue) = out.last_mut() {
            let (tag, words) = untagged(line);
            let (name, words) = match (&tag, cue.words.is_empty()) {
                (None, true) => spoken(&words),
                _ => (None, words.trim()),
            };
            if let Some(who) = tag.as_deref().or(name) {
                cue.who = who.into();
            }
            if !cue.words.is_empty() {
                cue.words.push(' ');
            }
            cue.words.push_str(words);
        }
    }
    out
}

/// The time a line begins or ends with, with or without brackets, and the rest of it.
fn timed(line: &str) -> Option<(u32, &str)> {
    let line = line.trim();
    let bare = |w: &str| {
        let w = w.trim_matches(['[', ']', '(', ')', '-', '–']);
        clock(w)
    };
    let (first, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    if let Some(at) = bare(first) {
        return Some((at, rest.trim()));
    }
    let (rest, last) = line.rsplit_once(char::is_whitespace)?;
    bare(last).map(|at| (at, rest.trim()))
}
/// Plain text the way Teams, Zoom and Meet write it: a name with a time on a line and the words below,
/// or both in one line.
fn lines(text: &str) -> Vec<Said> {
    let mut out: Vec<Said> = vec![];
    let mut now = None;
    for line in text.lines() {
        // Word files come with the marks of Markdown.
        let line = line.replace("**", "").replace('\\', "");
        let line = line.trim().trim_start_matches('#').trim();
        if line.is_empty() {
            continue;
        }
        let (at, rest) = match timed(line) {
            Some((at, rest)) => (Some(at), rest),
            None => (None, line),
        };
        // Google writes the time on a line of its own above some minutes of talk.
        if at.is_some() && rest.is_empty() {
            now = at;
            continue;
        }
        let (who, words) = spoken(rest);
        if let Some(who) = who {
            let at = at.or(now.take());
            out.push(Said {
                who: who.into(),
                at,
                words: words.into(),
            });
        } else if at.is_some() && is_name(rest.trim_end_matches(':')) {
            out.push(Said {
                who: rest.trim_end_matches(':').into(),
                at,
                words: String::new(),
            });
        } else if at.is_some() {
            out.push(Said {
                who: String::new(),
                at,
                words: rest.into(),
            });
        } else if let Some(last) = out.last_mut() {
            if !last.words.is_empty() {
                last.words.push(' ');
            }
            last.words.push_str(rest);
        } else {
            // What stands above the first word: a title, a date, who was there.
            out.push(Said {
                who: String::new(),
                at: None,
                words: rest.into(),
            });
        }
    }
    out
}

/// The transcript as a page. `None` when the text is none.
pub fn transcript(text: &str) -> Option<String> {
    if are_subtitles(text) {
        return Some(page(&subtitles(text)));
    }
    let said = lines(text);
    // An ordinary text has a colon or a time here and there. A transcript has little else.
    let turns = said.iter().filter(|s| !s.who.is_empty()).count();
    let timed = said.iter().filter(|s| s.at.is_some()).count();
    let filled = text.lines().filter(|l| !l.trim().is_empty()).count();
    let mut names: Vec<&str> = said.iter().map(|s| &*s.who).collect();
    names.sort_unstable();
    names.dedup();
    let again = turns > names.iter().filter(|n| !n.is_empty()).count();
    let talk = turns >= 3 && again && (timed * 2 >= turns || turns * 2 >= filled);
    talk.then(|| page(&said))
}

/// The words of a transcript as a page: who was there, then what everybody said.
pub fn page(said: &[Said]) -> String {
    let mut out = String::new();
    let mut names: Vec<&str> = vec![];
    for s in said.iter().filter(|s| !s.who.is_empty()) {
        if !names.contains(&&*s.who) {
            names.push(&s.who);
        }
    }
    if !names.is_empty() {
        let _ = write!(out, "{}", names.join(", "));
    }
    let mut last: Option<&Said> = None;
    let mut long = 0;
    for s in said.iter().filter(|s| !s.words.is_empty()) {
        let same = last.is_some_and(|l| l.who == s.who);
        // Nobody finds their place in a paragraph that goes on for minutes.
        if same && (long < 600 || s.at.is_none()) {
            out.push(' ');
        } else {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            long = 0;
            match (&*s.who, s.at) {
                ("", None) => {}
                ("", Some(at)) => _ = write!(out, "`{}` ", time(at)),
                (who, None) => _ = write!(out, "**{who}** "),
                (who, Some(at)) => _ = write!(out, "**{who}** `{}` ", time(at)),
            }
        }
        long += s.words.len();
        out.push_str(&escaped(&s.words));
        last = Some(s);
    }
    out
}
/// Spoken words are no Markdown.
pub fn escaped(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for c in words.chars() {
        if matches!(c, '*' | '_' | '`' | '[' | ']' | '<' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "Mara Lind, Tom\n\n";

    #[test]
    fn teams_writes_who_in_a_tag() {
        let vtt = "WEBVTT\n\nNOTE made by a machine\n\n1\n00:00:01.000 --> 00:00:03.000\n<v Mara Lind>Good \
                   morning.</v>\n\n00:00:04.000 --> 00:00:06.000\n<v Mara Lind>Shall we\nstart?</v>\n\n\
                   01:02:03.500 --> 01:02:05.000\n<v Tom>Yes &amp; no</v>\n";
        let page = transcript(vtt).unwrap();
        let want =
            "**Mara Lind** `0:01` Good morning. Shall we start?\n\n**Tom** `1:02:03` Yes & no";
        assert_eq!(page, format!("{HEAD}{want}"));
    }
    #[test]
    fn zoom_writes_who_before_the_words() {
        let vtt = "WEBVTT\r\n\r\n1\r\n00:00:01.000 --> 00:00:03.000\r\nMara Lind: One thing: money.\r\n\r\n2\r\n\
                   00:00:04.000 --> 00:00:06.000\r\nTom: *Agreed*\r\n";
        let want = "**Mara Lind** `0:01` One thing: money.\n\n**Tom** `0:04` \\*Agreed\\*";
        assert_eq!(transcript(vtt).unwrap(), format!("{HEAD}{want}"));
    }
    #[test]
    fn subrip_may_not_know_who_spoke() {
        let srt = "1\n00:00:01,000 --> 00:00:03,000\n<i>Good morning.</i>\n\n2\n00:00:03,000 --> 00:00:04,000\nHello.\n";
        assert_eq!(transcript(srt).unwrap(), "`0:01` Good morning. Hello.");
    }
    #[test]
    fn a_name_with_a_time_may_stand_above_the_words() {
        let teams = "Weekly\n\n**Mara Lind** 0:03\nGood morning.\n\n**Tom** 0:09\nHello.\n\n**Mara Lind** 0:12\nLet us start.\n";
        let want = "Weekly\n\n**Mara Lind** `0:03` Good morning.\n\n**Tom** `0:09` Hello.\n\n**Mara Lind** `0:12` Let us start.";
        assert_eq!(transcript(teams).unwrap(), format!("{HEAD}{want}"));
        let zoom = "[00:00:03] Mara Lind: Good morning.\n[00:00:09] Tom: Hello.\n[00:00:12] Mara Lind: Let us start.";
        let want = want.strip_prefix("Weekly\n\n").unwrap();
        assert_eq!(transcript(zoom).unwrap(), format!("{HEAD}{want}"));
    }
    #[test]
    fn google_writes_a_time_every_few_minutes() {
        let meet = "00:00:00\n\nMara Lind: Good morning.\nTom: Hello.\n\n00:05:00\n\nMara Lind: Let us start.\n";
        let want = "**Mara Lind** `0:00` Good morning.\n\n**Tom** Hello.\n\n**Mara Lind** `5:00` Let us start.";
        assert_eq!(transcript(meet).unwrap(), format!("{HEAD}{want}"));
    }
    #[test]
    fn notes_with_a_time_in_them_keep_every_sentence() {
        for text in [
            "Agenda\n\n09:00 --> 10:00\nPlanung\n\nBeschluss",
            "Agenda\n09:00 --> 10:00\nPlanung",
            "09:00 --> 10:00 Planung\n\n10:00 --> 11:00 Beschluss",
            "WEBVTT\n\n00:01.000 --> 00:02.000\nHello\n\nBeschluss",
        ] {
            assert_eq!(transcript(text), None, "{text}");
        }
    }
    #[test]
    fn an_ordinary_text_is_no_transcript() {
        for text in [
            "Hello Tom,\n\nTwo things: money and time.\nNote: we meet at 10:30\n\nMara",
            "Name: Mara\nPhone: 123\nCity: Berlin\nStreet: Long",
            "Opening hours\nMonday 10:00\nTuesday 11:00\nWednesday 12:00",
            "",
        ] {
            assert_eq!(transcript(text), None, "{text}");
        }
    }
}
