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

/// Whether a line only says that a forwarded mail comes next.
fn marks(line: &str) -> bool {
    let line = line.to_lowercase();
    let line = line.trim_matches(|c: char| "-_>:".contains(c) || c.is_whitespace());
    MARKS.contains(&line)
}

/// What is inside, and the text of the mail itself. A forwarded mail keeps its whole text there,
/// for the case that it went to somebody outside and so is a mail like any other. `at` is when the
/// mail itself was sent, on the clock of whoever sent it.
pub(super) fn sort(subject: &str, whole: &str, at: DateTime<FixedOffset>) -> (Inside, String) {
    let lines: Vec<&str> = whole.lines().collect();
    // What an answer quotes under itself may be a forward, and is history all the same.
    let mark = (0..lines.len())
        .take_while(|&at| !quotes(&lines, at))
        .any(|at| marks(lines[at]));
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

/// Further fields of a header, which tell nothing that is needed here.
const OTHER: &[&str] = &[
    "bcc",
    "reply-to",
    "antwort an",
    "importance",
    "wichtigkeit",
    "priority",
    "priorität",
    "attachments",
    "anlagen",
];
/// Which field a line begins, as a place in the list.
fn begins(line: &str) -> Option<usize> {
    let all = [FROM, TO, CC, SUBJECT, DATE, OTHER];
    all.iter().position(|names| field(line, names).is_some())
}
/// Whether a line without a field goes on with the receivers or the sender above it.
fn goes_on(above: &str, line: &str) -> bool {
    let whole = |part: &str| {
        let part = part.trim().trim_end_matches('>');
        // An address alone, or one in brackets behind a name. A sentence with one is neither.
        match part.rsplit_once('<') {
            Some((_, address)) => !address.contains(char::is_whitespace) && address.contains('@'),
            None => !part.contains(char::is_whitespace) && part.contains('@'),
        }
    };
    let mut parts = line.split([',', ';']).filter(|p| !p.trim().is_empty());
    above.trim_end().ends_with([',', ';']) || parts.all(whole)
}
/// The fields of a header that begins with the first of these lines, and how many lines it has. It
/// ends with an empty line, or right where the text begins: whatever is no field of it is the text.
/// A line above another field belongs to the header, whatever it says.
fn fields(lines: &[&str]) -> (Vec<(usize, String)>, usize) {
    let mut header: Vec<(usize, String)> = Vec::new();
    let has = |header: &[(usize, String)], which| header.iter().any(|(w, _)| *w == which);
    for (at, line) in lines.iter().enumerate() {
        if bare(line).is_empty() {
            return (header, at);
        }
        if let Some(which) = begins(line) {
            // Each stands there once. A second one is what somebody wrote.
            if has(&header, which) && which < 5 {
                return (header, at);
            }
            header.push((which, bare(line).to_owned()));
            continue;
        }
        // A name or a subject runs over a few lines, and nobody should wait for more of them.
        let below = lines[at + 1..].iter().take(10);
        let mut below = below.take_while(|l| !bare(l).is_empty());
        let more = below.any(|l| begins(l).is_some_and(|w| w < 5 && !has(&header, w)));
        match header.last_mut() {
            Some((which, last)) if more || *which < 3 && goes_on(last, line) => {
                last.push(' ');
                last.push_str(bare(line));
            }
            _ => return (header, at),
        }
    }
    (header, lines.len())
}

/// The forwarded mail, when its header says who wrote it. The first header is the one that the
/// program of the sender wrote. Those below came with the mail, and whoever wrote it chose them.
fn original(subject: &str, lines: &[&str], sent: DateTime<FixedOffset>) -> Option<Original> {
    let start = (0..lines.len()).find(|&at| header(lines, at, &[TO, CC, SUBJECT, DATE]))?;
    let quoted = lines[start].trim_start().starts_with('>');
    let body = |from: usize| {
        let body: Vec<&str> = lines[from..]
            .iter()
            .map(|l| match (quoted, l.strip_prefix('>')) {
                (true, Some(l)) => l.strip_prefix(' ').unwrap_or(l),
                _ => l,
            })
            .collect();
        clean(&body)
    };
    let (header, end) = fields(&lines[start..]);
    let mut text = body(start + end);
    if text.is_empty() {
        // Whatever the header has taken: a mail never comes without the text it had.
        text = lines.join("\n").trim().to_owned();
    }
    let of = |names: &[&str]| header.iter().find_map(|(_, l)| field(l, names));
    let from = person(of(FROM)?)?;
    let mut to = people(of(TO).unwrap_or_default());
    to.extend(people(of(CC).unwrap_or_default()));
    let subject = of(SUBJECT).map_or_else(|| unprefixed(subject), str::to_owned);
    // Where English is spoken, some write the month first and others the day.
    let day_first = field(lines[start], &["from"]).is_none();
    Some(Original {
        from,
        to,
        at: of(DATE)
            .and_then(|l| day(l, day_first, sent))
            .map(|at| at.to_utc()),
        subject,
        text,
    })
}

/// The names of the months in the languages of `DATE` and how programs shorten them, from January
/// on. One that is not here is not guessed.
const MONTHS: [&str; 12] = [
    "january januar jan jän jänner janvier janv enero ene gennaio gen januari janeiro",
    "february februar feb février févr fév febrero febbraio febr februari fevereiro fev",
    "march märz mär mrz maerz mars marzo maart mrt março",
    "april apr avril avr abril abr aprile",
    "may mai mayo maggio mag mei maio",
    "june juni jun juin junio giugno giu junho",
    "july juli jul juillet juil julio luglio lug julho",
    "august aug août aoû aout agosto ago augustus",
    "september sept sep septembre septiembre setiembre settembre sett set setembro",
    "october oktober oct okt octobre octubre ottobre ott outubro out",
    "november nov novembre noviembre novembro",
    "december dezember dec dez décembre déc diciembre dicembre dic dezembro",
];
/// March for some, and Tuesday for others.
const MARCH_OR_TUESDAY: &str = "mar";
/// What stands between the parts of a day.
const OF: [&str; 5] = ["de", "del", "do", "of", "the"];

/// The time zones that programs name, in hours ahead of UTC.
const ZONES: [(&str, f32); 28] = [
    ("UTC", 0.0),
    ("GMT", 0.0),
    ("UT", 0.0),
    ("Z", 0.0),
    ("WET", 0.0),
    ("WEST", 1.0),
    ("BST", 1.0),
    ("CET", 1.0),
    ("MEZ", 1.0),
    ("CEST", 2.0),
    ("MESZ", 2.0),
    ("EET", 2.0),
    ("EEST", 3.0),
    ("EST", -5.0),
    ("EDT", -4.0),
    ("CST", -6.0),
    ("CDT", -5.0),
    ("MST", -7.0),
    ("MDT", -6.0),
    ("PST", -8.0),
    ("PDT", -7.0),
    ("JST", 9.0),
    ("KST", 9.0),
    ("AWST", 8.0),
    ("AEST", 10.0),
    ("AEDT", 11.0),
    ("NZST", 12.0),
    ("NZDT", 13.0),
];
/// Short words behind the clock that are no time zone.
const HOURS: [&str; 5] = ["uhr", "uur", "hrs", "ore", "horas"];
/// Seconds ahead of UTC, from `+0200`, `-3` or `+05:30`. `Some(None)` for one that there is not.
fn ahead(text: &str) -> Option<Option<i32>> {
    let mut rest = text.chars();
    let sign = match rest.next()? {
        '+' => 1,
        '-' | '\u{2212}' => -1,
        _ => return None,
    };
    let digits: String = rest.filter(|c| *c != ':').collect();
    let number: i32 = digits.parse().ok()?;
    let (hours, minutes) = match digits.len() {
        1 | 2 => (number, 0),
        3 | 4 => (number / 100, number % 100),
        _ => return Some(None),
    };
    let there = hours <= 14 && minutes < 60;
    Some(there.then_some(sign * (hours * 3600 + minutes * 60)))
}

/// What the words of a date say, as far as they were read.
#[derive(Default)]
struct Said {
    /// Day and year, or a whole date.
    numbers: Vec<u32>,
    /// A whole date in one word, and what stands between its parts.
    date: Option<([u32; 3], char)>,
    month: Option<u32>,
    /// Whether [`MARCH_OR_TUESDAY`] was there.
    maybe: bool,
    clock: Option<(u32, u32)>,
    noon: Option<bool>,
    offset: Option<i32>,
    zone: Option<i32>,
    /// A zone that nobody knows here.
    elsewhere: bool,
}
impl Said {
    /// None where a word leaves open which day it is.
    fn read(text: &str) -> Option<Self> {
        let mut said = Self::default();
        let apart = |c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')';
        // `2026-06-02T09:05` are two words.
        let text = text.replace(|c: char| c.is_control(), " ");
        let mut words: Vec<&str> = Vec::new();
        for word in text.split(apart).filter(|w| !w.is_empty()) {
            match word.split_once('T') {
                Some((day, time))
                    if day.ends_with(|c: char| c.is_ascii_digit())
                        && time.starts_with(|c: char| c.is_ascii_digit()) =>
                {
                    words.extend([day, time]);
                }
                _ => words.push(word),
            }
        }
        for (n, word) in words.iter().enumerate() {
            match said.clock {
                None => said.before(word)?,
                Some(_) => said.after(word, words.get(n + 1).copied())?,
            }
        }
        Some(said)
    }
    fn dated(&self) -> bool {
        self.date.is_some() || self.numbers.iter().any(|n| *n >= 1970)
    }
    /// A word up to the clock.
    fn before(&mut self, word: &str) -> Option<()> {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let lower = word.to_lowercase();
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            // `9h05` is how it is written in French.
            let french = |(a, b): (&str, &str)| {
                let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
                digits(a) && digits(b)
            };
            if word.contains(':') || lower.split_once('h').is_some_and(french) {
                return self.time(&lower.replacen('h', ":", 1));
            }
            return self.day(&lower);
        }
        if word.is_empty() {
            return Some(());
        }
        if lower == MARCH_OR_TUESDAY {
            self.maybe = true;
            return Some(());
        }
        let known = MONTHS
            .iter()
            .position(|m| m.split(' ').any(|m| m == lower))
            .map(|n| n as u32 + 1);
        match (known, self.month) {
            (Some(month), Some(other)) if month != other => return None,
            (Some(month), _) => self.month = Some(month),
            // A month that is not known here.
            (None, _) if !self.numbers.is_empty() && !self.dated() => {
                return OF.contains(&&*lower).then_some(());
            }
            _ => {}
        }
        Some(())
    }
    /// `2`, `2nd`, `2026`, `02.03.2026` or `2-Jun-2026`.
    fn day(&mut self, word: &str) -> Option<()> {
        let mark = word.chars().find(|c| matches!(c, '.' | '/' | '-'));
        if let Some(mark) = mark {
            let parts: Vec<&str> = word.split(mark).collect();
            let numbers: Option<Vec<u32>> = parts.iter().map(|p| p.parse().ok()).collect();
            if let Some([a, b, c]) = numbers.as_deref() {
                let one = self.date.replace(([*a, *b, *c], mark)).is_none();
                return one.then_some(());
            }
            for part in parts {
                if !part.starts_with(|c: char| c.is_ascii_digit()) {
                    self.before(part)?;
                } else {
                    self.numbers.push(part.parse().ok()?);
                }
            }
            return Some(());
        }
        let digits = word.trim_end_matches(|c: char| !c.is_ascii_digit());
        self.numbers.push(digits.parse().ok()?);
        Some(())
    }
    /// `9:05`, `09:05:10`, `9:05pm` or `00:30:00+09:00`.
    fn time(&mut self, word: &str) -> Option<()> {
        let (hour, rest) = word.split_once(':')?;
        let two = |text: &str| text.get(..2)?.parse::<u32>().ok();
        self.clock = Some((hour.parse().ok()?, two(rest)?));
        let mut rest = &rest[2..];
        if let Some(seconds) = rest.strip_prefix(':') {
            two(seconds)?;
            rest = seconds[2..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
        }
        match rest.trim_matches('.') {
            "" => Some(()),
            rest => self.after(&rest.to_uppercase(), None),
        }
    }
    /// A word behind the clock.
    fn after(&mut self, word: &str, next: Option<&str>) -> Option<()> {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric() && !"+-\u{2212}".contains(c));
        let lower = word.to_lowercase();
        let half = match (&*lower, next.map(str::to_lowercase).as_deref()) {
            ("am" | "a.m", _) | ("a", Some("m." | "m")) => Some(false),
            ("pm" | "p.m", _) | ("p", Some("m." | "m")) => Some(true),
            _ => None,
        };
        if half.is_some() {
            self.noon = self.noon.or(half);
            return Some(());
        }
        // `GMT+2` is one word.
        let at = word.find(['+', '-', '\u{2212}']).unwrap_or(word.len());
        let (name, offset) = word.split_at(at);
        if let Some(offset) = ahead(offset) {
            self.offset = Some(offset?);
        } else if name.starts_with(|c: char| c.is_ascii_digit()) {
            // A day can come last.
            return if self.dated() {
                Some(())
            } else {
                self.day(&lower)
            };
        }
        let mut zones = ZONES.iter();
        let zone = zones.find(|(zone, _)| zone.eq_ignore_ascii_case(name));
        if let Some((_, hours)) = zone {
            self.zone = Some((hours * 3600.0) as i32);
        } else if !self.dated() {
            self.before(name)?;
        } else {
            let short = (2..=5).contains(&name.len()) && !HOURS.contains(&&*lower);
            let short = short && name.chars().all(|c| c.is_ascii_alphabetic());
            // `Pacific Daylight Time`, `Mitteleuropäische Sommerzeit`
            self.elsewhere |= short || lower.ends_with("time") || lower.ends_with("zeit");
        }
        Some(())
    }
    fn date(&self, day_first: bool) -> Option<NaiveDate> {
        let (day, month, year) = match (self.month, self.date, &*self.numbers) {
            (None, Some(([a, b, c], mark)), []) => match mark {
                _ if a >= 1970 => (c, b, a),
                '.' => (a, b, c),
                // Two figures could be a year in front as well.
                '-' if c < 1970 => return None,
                _ if a > 12 || a == b => (a, b, c),
                _ if b > 12 => (b, a, c),
                _ if day_first => (a, b, c),
                _ => return None,
            },
            (month, None, [a, b]) => {
                let month = month.or(self.maybe.then_some(3))?;
                match (*a >= 1970, *b >= 1970) {
                    (false, true) => (*a, month, *b),
                    (true, false) => (*b, month, *a),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let year = if year < 100 { 2000 + year } else { year };
        NaiveDate::from_ymd_opt(year.try_into().ok()?, month, day)
    }
}

/// When a forwarded mail was sent. Each program writes the day in its own way, and many leave out
/// the time zone: then it is the one of whoever forwards it. `day_first` is whether `02/03` can only
/// be the second of March. None for what cannot be read for certain, and for a day that comes after
/// the forward.
fn day(text: &str, day_first: bool, sent: DateTime<FixedOffset>) -> Option<DateTime<FixedOffset>> {
    let said = Said::read(text)?;
    let date = said.date(day_first)?;
    let (hour, minute) = said.clock.unwrap_or((12, 0));
    let hour = match said.noon {
        Some(late) if hour <= 12 => hour % 12 + if late { 12 } else { 0 },
        Some(false) => return None,
        _ => hour,
    };
    let at = date.and_hms_opt(hour, minute, 0)?;
    let zone = match (said.offset, said.zone) {
        (Some(seconds), _) => FixedOffset::east_opt(seconds)?,
        _ if said.elsewhere => return None,
        (None, Some(seconds)) => FixedOffset::east_opt(seconds)?,
        (None, None) => *sent.offset(),
    };
    let at = at.and_local_timezone(zone).single()?;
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
    let text = text.trim();
    let text = match text.char_indices().nth(room) {
        Some(_) => text.chars().take(room - 1).chain(['…']).collect(),
        None => text.to_owned(),
    };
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

    /// Whatever stands right below the header is the text, not a part of the header.
    #[test]
    fn a_text_begins_where_the_header_ends() {
        let head = "From: Ada <ada@example.com>\nDate: Mon, Mar 2, 2026 at 9:00 AM\nSubject: Offer";
        let to = "To: Mara <mara@example.test>";
        for text in [
            "We accept.",
            "We accept.\n\nAda",
            "Note: we accept.",
            "We accept.\nDate: Friday\nTo: be done",
            "To: be done",
            "Hello Mara,\nwe accept.",
        ] {
            let original = forwarded("Fwd: Offer", &format!("{head}\n{to}\n{text}"));
            assert_eq!(original.text, text);
            assert_eq!((original.to.len(), original.subject.as_str()), (1, "Offer"));
            let quoted = format!("{head}\n{to}\n{text}").replace('\n', "\n> ");
            assert_eq!(forwarded("Fwd: Offer", &format!("> {quoted}")).text, text);
        }
        // The subject comes last in Outlook.
        let outlook = "Von: Ada <ada@example.com>\nGesendet: Montag, 2. März 2026 09:00\nAn: Mara\nBetreff: Angebot\nPassend.";
        let original = forwarded("WG: Angebot", outlook);
        assert_eq!(
            (original.subject.as_str(), original.text.as_str()),
            ("Angebot", "Passend.")
        );
        // What is still a header: more receivers on more lines than anybody counts, a name that
        // runs over, and fields that nobody knows here.
        let many: String = (0..30).map(|n| format!(",\n p{n}@example.com")).collect();
        let long =
            format!("{head}\nReply-To: ada@example.com\nImportance: high\n{to}{many}\nWe accept.");
        let original = forwarded("Fwd: Offer", &long);
        assert_eq!(
            (original.to.len(), original.text.as_str()),
            (31, "We accept.")
        );
        let wrapped = "From: Ada\n<ada@example.com>\nDate: Mon, Mar 2,\n2026 at 9:00 AM\nSubject: Offer for\nyou\nTo: Mara\n<mara@example.test>\nWe accept.";
        let original = forwarded("Fwd: Offer", wrapped);
        assert_eq!(
            (original.subject.as_str(), original.text.as_str()),
            ("Offer for you", "We accept.")
        );
        assert!(original.at.is_some() && original.to.len() == 1);
        // Somebody who wants the server to be busy gets no more of it than others.
        let many = "x\n".repeat(400_000);
        let busy = forwarded("Fwd: Offer", &format!("{head}\n{many}{to}"));
        assert!(busy.text.starts_with("x\nx"));
    }

    /// Whatever is taken for the header: a mail with a text never ends up without one.
    #[test]
    fn a_text_is_never_lost() {
        let mark = "---------- Forwarded message ---------";
        let head = "From: Ada <ada@example.com>\nDate: Mon, Mar 2, 2026 at 9:00 AM\nSubject: Offer";
        let to = "To: Mara <mara@example.test>";
        for text in [
            // It looks like one more receiver.
            format!("{head}\n{to}\nContact me at <bill@example.org>"),
            format!("{head}\n{to}\nbill@example.org"),
            format!("They accept.\n\n{mark}\n{head}\n{to}\nContact me at <bill@example.org>"),
            // It looks like a part of the header, with a field below it.
            format!("From: Ada <ada@example.com>\nWe accept.\n{to}"),
            // Nothing came with it but the words above, or nothing at all.
            format!("They accept.\n\n{mark}\n{head}\n{to}"),
            format!("{mark}\n{head}\n{to}"),
        ] {
            let original = forwarded("Fwd: Offer", &format!("\n{text}\n\n"));
            assert_eq!(original.text, text);
            assert_eq!(original.from.address, "ada@example.com");
        }
    }

    #[test]
    fn a_month_is_known_or_it_is_not() {
        let sent = DateTime::parse_from_rfc3339("2026-11-20T10:00:00+01:00").unwrap();
        let read = |text: &str, day_first: bool| {
            day(text, day_first, sent).map(|at| at.format("%d %b %H:%M %z").to_string())
        };
        for text in [
            "mardi 2 juin 2026 09:05",
            "mar. 2 juin 2026 à 09:05",
            "martes, 2 de junio de 2026 9:05",
            "mar, 2 jun 2026, 9:05",
            "martedì 2 giugno 2026 09:05",
            "mar 2 giu 2026 alle ore 09:05",
            "dinsdag 2 juni 2026 09:05",
            "terça-feira, 2 de junho de 2026 09:05",
            "Dienstag, 2. Juni 2026 09:05",
            "mar. 02/06/2026 09:05",
        ] {
            assert_eq!(
                read(text, true).as_deref(),
                Some("02 Jun 09:05 +0100"),
                "{text}"
            );
        }
        for text in [
            "mar. 3 mars 2026 09:05",
            "Tue, Mar 3, 2026 9:05 AM",
            "3 mrt 2026 09:05",
        ] {
            assert_eq!(
                read(text, true).as_deref(),
                Some("03 Mar 09:05 +0100"),
                "{text}"
            );
        }
        // No month of ours, two of them, or a day that could be another one.
        for text in [
            "wtorek, 2 czerwca 2026 09:05",
            "2 marraskuuta 2026 09:05",
            "2 maja 2026 09:05",
            "2 Junius 2026 09:05",
            "2 May June 2026 09:05",
            "mardi 2026 09:05",
        ] {
            assert_eq!(read(text, true), None, "{text}");
        }
        for text in ["02/03/2026 09:05", "3/2/2026 9:05 AM", "02-03-2026 09:05"] {
            assert_eq!(read(text, false), None, "{text}");
        }
        for (text, wanted) in [
            ("6/13/2026 9:05 AM", "13 Jun 09:05 +0100"),
            ("13/06/2026 09:05", "13 Jun 09:05 +0100"),
            ("6/6/2026 9:05 AM", "06 Jun 09:05 +0100"),
        ] {
            assert_eq!(read(text, false).as_deref(), Some(wanted), "{text}");
        }
    }

    #[test]
    fn a_time_keeps_its_own_zone() {
        let sent = DateTime::parse_from_rfc3339("2026-07-20T10:00:00+02:00").unwrap();
        let read = |text: &str| {
            day(text, true, sent).map(|at| at.to_utc().format("%d %b %H:%M").to_string())
        };
        for (text, wanted) in [
            ("2. Juni 2026 00:30 +0200", "01 Jun 22:30"),
            ("2. Juni 2026 00:30 -0500", "02 Jun 05:30"),
            ("2 June 2026 00:30 UTC+05:30", "01 Jun 19:00"),
            ("2 June 2026 00:30 (GMT-3)", "02 Jun 03:30"),
            ("2 June 2026 00:30 GMT", "02 Jun 00:30"),
            ("2 June 2026 00:30 \u{2212}0400", "02 Jun 04:30"),
            ("2 June 2026 00:30 (UTC\u{2212}04:00)", "02 Jun 04:30"),
            ("2026-06-02T00:30:00\u{2212}04:00", "02 Jun 04:30"),
            ("June 2, 2026 at 12:30:00 am edt", "02 Jun 04:30"),
            ("2 June 2026 00:30 cest", "01 Jun 22:30"),
            ("2 June 2026 00:30 Utc", "02 Jun 00:30"),
            ("2026-06-02T00:30:00Z", "02 Jun 00:30"),
            ("2026-06-02T00:30:00+09:00", "01 Jun 15:30"),
            ("June 2, 2026 at 12:30:00 AM PDT", "02 Jun 07:30"),
            ("2. Juni 2026 um 00:30:00 MESZ", "01 Jun 22:30"),
            // On the clock of whoever forwards it, when it says none.
            ("2. Juni 2026 00:30", "01 Jun 22:30"),
            ("2. Juni 2026 um 00:30 Uhr", "01 Jun 22:30"),
            ("2 juni 2026 om 00:30 uur", "01 Jun 22:30"),
        ] {
            assert_eq!(read(text).as_deref(), Some(wanted), "{text}");
        }
        // One that we do not know could be another day.
        assert_eq!(read("June 2, 2026 at 12:30:00 AM IST"), None);
        assert_eq!(read("June 2, 2026 at 12:30:00 am ist"), None);
        assert_eq!(read("2 June 2026 00:30 +9900"), None);
    }

    #[test]
    fn a_day_is_read_as_each_program_writes_it() {
        let read =
            |text: &str| day(text, true, sent()).map(|at| at.format("%d %b %H:%M %z").to_string());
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
