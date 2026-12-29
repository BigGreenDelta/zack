//! The text of a mail: without the history and the signature under it, and the mail that was
//! forwarded in it.

use chrono::{DateTime, FixedOffset, NaiveDate};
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
/// for the case that it went to somebody outside and so is a mail like any other. `at` is when the
/// mail itself was sent, on the clock of whoever sent it.
pub(super) fn sort(subject: &str, whole: &str, at: DateTime<FixedOffset>) -> (Inside, String) {
    let lines: Vec<&str> = whole.lines().collect();
    // What an answer quotes under itself may be a forward, and is history all the same.
    let mark = (0..lines.len())
        .take_while(|&at| !quotes(&lines, at))
        .any(|at| {
            let l = lines[at].to_lowercase();
            let l = l.trim_matches(|c: char| c == '-' || c == '>' || c == ':' || c.is_whitespace());
            MARKS.contains(&l)
        });
    let lower = subject.trim().to_lowercase();
    if !mark && !FORWARD.iter().any(|f| lower.starts_with(f)) {
        return (Inside::Own, clean(&lines));
    }
    let inside = original(subject, &lines, at);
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

/// Whether a header begins here: who it is from, and right below another field.
fn header(lines: &[&str], at: usize, others: &[&[&str]]) -> bool {
    let below = lines[at + 1..].iter().take(4);
    field(lines[at], FROM).is_some()
        && below
            .take_while(|l| !bare(l).is_empty())
            .any(|l| others.iter().any(|names| field(l, names).is_some()))
}

/// The forwarded mail, when its header says who wrote it. The first header is the one that the
/// program of the sender wrote. Those below came with the mail, and whoever wrote it chose them.
fn original(subject: &str, lines: &[&str], sent: DateTime<FixedOffset>) -> Option<Original> {
    let start = (0..lines.len()).find(|&at| header(lines, at, &[TO, CC, SUBJECT, DATE]))?;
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
        at: of(DATE).and_then(|l| day(l, sent)).map(|at| at.to_utc()),
        subject,
        text: clean(&body),
    })
}

/// How the names of the months begin in the languages of `DATE`, from January on.
const MONTHS: [&[&str]; 12] = [
    &["jan", "jän", "gen", "ene"],
    &["feb", "fév", "fev"],
    &["mar", "mär", "maa", "mrt"],
    &["apr", "avr", "abr"],
    &["may", "mai", "mag", "mei"],
    &["jun", "juin", "giu"],
    &["jul", "juil", "lug"],
    &["aug", "aoû", "ago"],
    &["sep", "set"],
    &["oct", "okt", "ott", "out"],
    &["nov"],
    &["dec", "dez", "déc", "dic"],
];
/// When a forwarded mail was sent. Each program writes the day in its own way, and leaves out the
/// time zone: it is the one of whoever forwards it. None for what cannot be read, and for a day
/// that comes after the forward.
fn day(text: &str, sent: DateTime<FixedOffset>) -> Option<DateTime<FixedOffset>> {
    if let Ok(at) = DateTime::parse_from_rfc2822(text) {
        return Some(at).filter(|at| *at <= sent);
    }
    let lower = text.to_lowercase();
    let words = lower.split(|c: char| c.is_whitespace() || c == ',' || c == '\u{202f}');
    let (mut numbers, mut month, mut clock) = (Vec::new(), None, None);
    let (mut noon, mut slashes) = (None, false);
    for word in words.filter(|w| !w.is_empty()) {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let halves = word.trim_end_matches(char::is_alphabetic);
        match &word[halves.len()..] {
            "am" | "a.m" => noon = Some(false),
            "pm" | "p.m" => noon = Some(true),
            _ => {}
        }
        if let Some((hour, rest)) = halves.split_once(':') {
            let minute = rest.get(..2)?.parse::<u32>().ok()?;
            clock = clock.or(Some((hour.parse::<u32>().ok()?, minute)));
        } else if word.starts_with(|c: char| c.is_ascii_digit()) {
            slashes |= word.contains('/');
            let parts = word.split(|c: char| !c.is_ascii_digit());
            numbers.extend(parts.filter_map(|n| n.parse::<u32>().ok()));
        } else if month.is_none() {
            let of = |names: &&[&str]| names.iter().any(|n| word.starts_with(n));
            month = MONTHS
                .iter()
                .position(|names| of(&names))
                .map(|n| n as u32 + 1);
        }
    }
    let (day, month, year) = match (month, numbers.as_slice()) {
        (Some(month), [day, year, ..]) => (*day, month, *year),
        (None, [year, month, day, ..]) if *year > 31 => (*day, *month, *year),
        // Whoever counts the hours twice writes the month first.
        (None, [a, b, year, ..]) if *b > 12 || slashes && noon.is_some() && *a <= 12 => {
            (*b, *a, *year)
        }
        (None, [day, month, year, ..]) => (*day, *month, *year),
        _ => return None,
    };
    let year = if year < 100 { 2000 + year } else { year };
    let (hour, minute) = clock.unwrap_or((12, 0));
    let hour = match noon {
        Some(late) => hour % 12 + if late { 12 } else { 0 },
        None => hour,
    };
    let at = NaiveDate::from_ymd_opt(year.try_into().ok()?, month, day)?;
    let at = at.and_hms_opt(hour, minute, 0)?;
    let at = at.and_local_timezone(*sent.offset()).single()?;
    Some(at).filter(|at| *at <= sent)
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

/// Where the history begins.
fn quotes(lines: &[&str], at: usize) -> bool {
    let line = lines[at].trim();
    let next = lines.get(at + 1).map_or("", |l| l.trim());
    let lower = line.to_lowercase();
    let intro = |start: &str, end: &str| {
        lower.starts_with(start) && (lower.ends_with(end) || next.to_lowercase().ends_with(end))
    };
    line.starts_with("-----") && (lower.contains("original") || lower.contains("ursprüng"))
        || line.len() >= 20 && line.chars().all(|c| c == '_')
        || intro("on ", "wrote:")
        || intro("am ", ":") && format!("{lower} {next}").contains("schrieb")
        || intro("le ", "écrit :")
        || !line.starts_with('>') && header(lines, at, &[DATE])
}
/// Where the signature begins.
fn signs(line: &str) -> bool {
    let lower = line.trim().to_lowercase();
    lower == "--"
        || (lower.starts_with("sent from my ") || lower.starts_with("get outlook for "))
        || lower.starts_with("von meinem ") && lower.ends_with("gesendet")
}

/// The text somebody wrote, without what hangs under it. Never nothing when there was something.
fn clean(lines: &[&str]) -> String {
    let end = (0..lines.len())
        .find(|&at| signs(lines[at]) || quotes(lines, at))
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

    fn sent() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-03-20T10:00:00+01:00").unwrap()
    }
    fn own(text: &str) -> String {
        let (inside, text) = sort("Re: Offer", text, sent());
        assert!(matches!(inside, Inside::Own));
        text
    }
    fn forwarded(subject: &str, text: &str) -> Original {
        match sort(subject, text, sent()).0 {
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
    fn a_day_is_read_as_each_program_writes_it() {
        let read = |text: &str| day(text, sent()).map(|at| at.format("%d %b %H:%M %z").to_string());
        for text in [
            "Mon, 2 Mar 2026 09:05:00 +0100",
            "Mon, Mar 2, 2026 at 9:05 AM",
            "Mon, Mar 2, 2026 at 9:05\u{202f}AM",
            "Monday, March 2, 2026 9:05 AM",
            "2 March 2026 at 09:05:00 CET",
            "2. März 2026 um 09:05:10 MEZ",
            "Montag, 2. März 2026 09:05",
            "Mo., 2. März 2026 um 09:05 Uhr",
            "02.03.2026 09:05",
            "02.03.26, 09:05",
            "2026-03-02 09:05",
            "3/2/2026 9:05 AM",
            "02/03/2026 09:05",
            "lundi 2 mars 2026 09:05",
            "lunes, 2 de marzo de 2026 9:05",
        ] {
            assert_eq!(read(text).as_deref(), Some("02 Mar 09:05 +0100"), "{text}");
        }
        let late = read("Mar 2, 2026, 12:30 PM");
        assert_eq!(late.as_deref(), Some("02 Mar 12:30 +0100"));
        assert_eq!(read("2 March 2026").as_deref(), Some("02 Mar 12:00 +0100"));
        // Not a day, one that there is not, and one after the forward.
        for text in ["", "yesterday", "31.02.2026 09:00", "2 April 2026", "9:7"] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn the_first_header_is_the_one_of_the_forward() {
        let inner = "---------- Forwarded message ---------\nFrom: Bo <bo@example.com>\nDate: Mon, Mar 2, 2026\nSubject: Old\nTo: ada@example.com\n\nBo's words.";
        let outer = format!(
            "From: we should talk\n\n-- \nMara\n\n________________________________\nVon: Ada <ada@example.com>\nGesendet: Dienstag, 3. März 2026 09:00\nAn: mara@example.test\nBetreff: Fwd: Old\n\nAda's words.\n\n{inner}"
        );
        let original = forwarded("WG: Fwd: Old", &outer);
        assert_eq!(original.from.address, "ada@example.com");
        assert!(original.text.starts_with("Ada's words."));
        // A header that names no address does not make room for the next one.
        let text = format!("From: Ada\nTo: Mara\n\nSee below.\n\n{inner}");
        let (inside, _) = sort("Fwd: Old", &text, sent());
        assert!(matches!(inside, Inside::Unreadable));
        // With another subject, the line above still says it, also under a signature.
        let under = format!("fyi\n-- \nMara\n\n{inner}");
        assert_eq!(forwarded("Old", &under).from.address, "bo@example.com");
    }

    #[test]
    fn a_forward_without_an_address_is_unreadable() {
        for text in ["Look at this.", "From: Ada\n\nHello"] {
            let (inside, whole) = sort("Fwd: Question", text, sent());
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
