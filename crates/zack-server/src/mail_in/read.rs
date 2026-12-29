//! The text of a mail: without the history and the signature under it, and the mail that was
//! forwarded in it.

use zack_core::crm::mail::{Inside, Original};

/// The longest text of a note.
const TEXT: usize = 20_000;

/// How programs begin a subject of a forwarded mail.
const FORWARD: [&str; 7] = ["fwd:", "fw:", "wg:", "tr:", "rv:", "enc:", "doorst:"];
/// The line some programs put above a forwarded mail.
const MARKS: [&str; 6] = [
    "forwarded message",
    "begin forwarded message",
    "weitergeleitete nachricht",
    "anfang der weitergeleiteten nachricht",
    "message transféré",
    "mensaje reenviado",
];

/// What is inside, and the text of the mail itself. A forwarded mail keeps its whole text there,
/// for the case that it went to somebody outside and so is a mail like any other.
pub(super) fn sort(subject: &str, whole: &str) -> (Inside, String) {
    let lines: Vec<&str> = whole.lines().collect();
    let mark = lines.iter().position(|l| {
        let l = l.to_lowercase();
        let l = l.trim_matches(|c: char| c == '-' || c == '>' || c == ':' || c.is_whitespace());
        MARKS.contains(&l)
    });
    let lower = subject.trim().to_lowercase();
    if mark.is_none() && !FORWARD.iter().any(|f| lower.starts_with(f)) {
        return (Inside::Own, clean(&lines));
    }
    let inside = original(subject, &lines[mark.map_or(0, |m| m + 1)..]);
    (
        inside.map_or(Inside::Unreadable, Inside::Forwarded),
        whole.trim().to_owned(),
    )
}

/// A line of a forwarded header, without the marks of a quote or of bold print.
fn bare(line: &str) -> &str {
    line.trim_start_matches(|c: char| c == '>' || c == '*' || c.is_whitespace())
}
fn field<'a>(line: &'a str, names: &[&str]) -> Option<&'a str> {
    let (name, value) = bare(line).split_once(':')?;
    let name = name.trim_end_matches('*').trim().to_lowercase();
    names
        .contains(&name.as_str())
        .then(|| value.trim_start_matches('*').trim())
}
const FROM: &[&str] = &["from", "von", "de", "da", "van"];
const TO: &[&str] = &["to", "an", "à", "para", "aan"];
const CC: &[&str] = &["cc", "kopie", "copie"];
const SUBJECT: &[&str] = &[
    "subject",
    "betreff",
    "objet",
    "asunto",
    "oggetto",
    "onderwerp",
];
const DATE: &[&str] = &[
    "date", "datum", "sent", "gesendet", "envoyé", "fecha", "enviado", "data", "inviato",
];

/// The forwarded mail, when its header says who wrote it.
fn original(subject: &str, lines: &[&str]) -> Option<Original> {
    let start = lines.iter().position(|l| field(l, FROM).is_some())?;
    let quoted = lines[start].trim_start().starts_with('>');
    let end = lines[start..]
        .iter()
        .take(15)
        .position(|l| bare(l).is_empty())
        .map_or(lines.len().min(start + 15), |n| start + n);
    // A long list of receivers runs over several lines.
    let mut header: Vec<String> = Vec::new();
    for line in &lines[start..end] {
        let known = [FROM, TO, CC, SUBJECT, DATE]
            .iter()
            .any(|names| field(line, names).is_some());
        match header.last_mut() {
            Some(last) if !known => {
                last.push(' ');
                last.push_str(bare(line));
            }
            _ => header.push(bare(line).to_owned()),
        }
    }
    let of = |names: &[&str]| header.iter().find_map(|l| field(l, names));
    let from = person(of(FROM)?)?;
    let mut to = people(of(TO).unwrap_or_default());
    to.extend(people(of(CC).unwrap_or_default()));
    let body: Vec<&str> = lines[end..]
        .iter()
        .map(|l| match (quoted, l.strip_prefix('>')) {
            (true, Some(l)) => l.strip_prefix(' ').unwrap_or(l),
            _ => l,
        })
        .collect();
    let subject = of(SUBJECT).map_or_else(|| unprefixed(subject), str::to_owned);
    Some(Original {
        from,
        to,
        subject,
        text: clean(&body),
    })
}

fn unprefixed(subject: &str) -> String {
    let subject = subject.trim();
    FORWARD
        .iter()
        .find_map(|f| {
            let head = subject.get(..f.len())?;
            (head.to_lowercase() == *f).then(|| subject[f.len()..].trim())
        })
        .unwrap_or(subject)
        .to_owned()
}

/// `Ada <ada@example.com>` as Outlook and others write it into a text as well.
fn person(text: &str) -> Option<zack_core::crm::mail::Person> {
    let text = text.replace("[mailto:", "<").replace(']', ">");
    let found = super::addresses(&text).into_iter();
    found
        .into_iter()
        .find(|p| zack_core::crm::mail::usable(&p.address))
}
/// Receivers, with commas or with semicolons between them.
fn people(text: &str) -> Vec<zack_core::crm::mail::Person> {
    text.split(';').flat_map(super::addresses).collect()
}

/// Where the history or the signature begins.
fn begins(lines: &[&str], at: usize) -> bool {
    let line = lines[at].trim();
    let next = lines.get(at + 1).map_or("", |l| l.trim());
    let lower = line.to_lowercase();
    let intro = |start: &str, end: &str| {
        lower.starts_with(start) && (lower.ends_with(end) || next.to_lowercase().ends_with(end))
    };
    line == "--"
        || (lower.starts_with("sent from my ") || lower.starts_with("get outlook for "))
        || lower.starts_with("von meinem ") && lower.ends_with("gesendet")
        || line.starts_with("-----") && (lower.contains("original") || lower.contains("ursprüng"))
        || line.len() >= 20 && line.chars().all(|c| c == '_')
        || intro("on ", "wrote:")
        || intro("am ", ":") && format!("{lower} {next}").contains("schrieb")
        || intro("le ", "écrit :")
        || field(line, &["from", "von"]).is_some()
            && !line.starts_with('>')
            && lines[at + 1..]
                .iter()
                .take(4)
                .any(|l| field(l, DATE).is_some())
}

/// The text somebody wrote, without what hangs under it. Never nothing when there was something.
fn clean(lines: &[&str]) -> String {
    let end = (0..lines.len())
        .find(|&at| begins(lines, at))
        .unwrap_or(lines.len());
    let mut kept = &lines[..end];
    while kept
        .last()
        .is_some_and(|l| l.trim().is_empty() || l.starts_with('>'))
    {
        kept = &kept[..kept.len() - 1];
    }
    let kept = kept.join("\n").trim().to_owned();
    if kept.is_empty() {
        lines.join("\n").trim().to_owned()
    } else {
        kept
    }
}

/// The names of what was attached, which itself is not kept.
pub(super) fn files(names: &[String]) -> String {
    let names: Vec<String> = names
        .iter()
        .take(20)
        .map(|n| n.chars().filter(|c| !c.is_control()).take(200).collect())
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!("📎 {}", names.join(", "))
    }
}
/// The text and the names of the files, together no longer than a note may be.
pub(super) fn join(text: &str, files: &str) -> String {
    let room = match files {
        "" => TEXT,
        _ => TEXT.saturating_sub(files.chars().count() + 2),
    };
    let text: String = text.trim().chars().take(room).collect();
    match (text.is_empty(), files.is_empty()) {
        (_, true) => text,
        (true, false) => files.to_owned(),
        (false, false) => format!("{text}\n\n{files}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(text: &str) -> String {
        let (inside, text) = sort("Re: Offer", text);
        assert!(matches!(inside, Inside::Own));
        text
    }
    fn forwarded(subject: &str, text: &str) -> Original {
        match sort(subject, text).0 {
            Inside::Forwarded(original) => original,
            _ => panic!("not read as forwarded: {text}"),
        }
    }

    #[test]
    fn history_and_signature_are_cut() {
        for tail in [
            "-- \nMara\nExample Ltd",
            "On Mon, 2 Mar 2026 at 09:00, Ada <ada@example.com> wrote:\n> Hello",
            "On Mon, 2 Mar 2026 at 09:00, Ada Lane\n<ada@example.com> wrote:\n> Hello",
            "Am 02.03.2026 um 09:00 schrieb Ada <ada@example.com>:\n> Hallo",
            "Sent from my iPhone",
            "-----Original Message-----\nFrom: Ada",
            "________________________________\nFrom: Ada <ada@example.com>\nSent: Monday",
            "From: Ada <ada@example.com>\nSent: Monday\nTo: Mara\n\nHello",
            "> an old line\n> another",
        ] {
            assert_eq!(
                own(&format!("Sounds good.\n\n{tail}")),
                "Sounds good.",
                "{tail}"
            );
        }
        // A quote in the middle belongs to the answer.
        assert_eq!(own("> When?\nTomorrow."), "> When?\nTomorrow.");
        assert_eq!(own("Am Montag passt es."), "Am Montag passt es.");
        // With nothing above it, what is there stays.
        assert_eq!(own("-- \nMara"), "-- \nMara");
    }

    #[test]
    fn a_forwarded_header_is_read_as_each_program_writes_it() {
        let gmail = "fyi\n\n---------- Forwarded message ---------\nFrom: Ada Lane <Ada@Example.com>\nDate: Mon, Mar 2, 2026 at 9:00 AM\nSubject: Question\nTo: Mara <mara@example.test>, Bo <bo@example.com>,\n cy@example.com\n\nCan you call me?\n\n-- \nAda";
        let original = forwarded("Fwd: Question", gmail);
        assert_eq!(original.from.address, "ada@example.com");
        assert_eq!(original.from.name.as_deref(), Some("Ada Lane"));
        assert_eq!(original.to.len(), 3);
        assert_eq!(
            (original.subject.as_str(), original.text.as_str()),
            ("Question", "Can you call me?")
        );

        let apple = "\nBegin forwarded message:\n\n> From: Ada Lane <ada@example.com>\n> Subject: Question\n> Date: 2 March 2026\n> To: mara@example.test\n> \n> Can you call me?";
        let original = forwarded("Fwd: Question", apple);
        assert_eq!(original.text, "Can you call me?");

        let outlook = "________________________________\nVon: Ada Lane [mailto:ada@example.com]\nGesendet: Montag, 2. März 2026 09:00\nAn: Mara; bo@example.com\nBetreff: Frage\n\nRufst du an?";
        let original = forwarded("WG: Frage", outlook);
        assert_eq!(original.from.address, "ada@example.com");
        assert_eq!(original.to.len(), 1);
        assert_eq!(
            (original.subject.as_str(), original.text.as_str()),
            ("Frage", "Rufst du an?")
        );
    }

    #[test]
    fn a_forward_without_an_address_is_unreadable() {
        for text in ["Look at this.", "From: Ada\n\nHello"] {
            let (inside, whole) = sort("Fwd: Question", text);
            assert!(matches!(inside, Inside::Unreadable), "{text}");
            assert_eq!(whole, text);
        }
    }

    #[test]
    fn files_stay_in_a_text_that_is_cut() {
        let names = files(&["a.pdf".into(), "b\r\n.png".into()]);
        assert_eq!(names, "📎 a.pdf, b.png");
        let long = join(&"ä".repeat(30_000), &names);
        assert_eq!(long.chars().count(), TEXT);
        assert!(long.ends_with(&names));
        assert_eq!(join("", &names), names);
    }
}
