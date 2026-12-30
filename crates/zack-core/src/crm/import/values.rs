//! What another program wrote into a cell, as a value of a record here.
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use zack_proto::{FieldOption, FieldType, FieldValue, Short, Time};

/// The clock of a place: since when it differs from UTC by how many seconds.
#[derive(Debug, Clone, Default)]
pub(super) struct Clock(pub Vec<(Time, i64)>);
impl Clock {
    fn apart(&self, at: Time) -> Duration {
        let after = self.0.partition_point(|(since, _)| *since <= at);
        Duration::seconds(after.checked_sub(1).map_or(0, |n| self.0[n].1))
    }
    pub fn shows(&self, at: Time) -> NaiveDateTime {
        (at + self.apart(at)).naive_utc()
    }
    /// When it showed this. An hour that comes twice is the first one.
    pub fn at(&self, shown: NaiveDateTime) -> Time {
        let as_if = shown.and_utc();
        let early = as_if - self.apart(as_if - Duration::hours(14));
        match self.shows(early) == shown {
            true => early,
            false => as_if - self.apart(as_if),
        }
    }
}

/// How the numbers and days of a column are written, for the cells that can be read in two ways. None
/// if the clear ones contradict each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Way {
    /// 1,234 is a little more than one.
    pub comma: Option<bool>,
    /// 03/04/2026 is the third of April.
    pub day_first: Option<bool>,
}
impl Default for Way {
    /// As programs write for each other.
    fn default() -> Self {
        Self {
            comma: Some(false),
            day_first: Some(false),
        }
    }
}
/// What a cell says about the way that numbers are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    Nothing,
    /// A comma parts the tenths, or a point does.
    Comma(bool),
    /// Three digits stand behind the only comma or point, so it can part thousands as well.
    Either(char),
}
fn says(cell: &str) -> Says {
    let marks: Vec<(usize, char)> = cell
        .char_indices()
        .filter(|(_, c)| matches!(c, ',' | '.'))
        .collect();
    let Some(&(at, last)) = marks.last() else {
        return Says::Nothing;
    };
    if marks.iter().any(|(_, c)| *c != last) {
        return Says::Comma(last == ',');
    }
    // What stands there more than once parts thousands, and the other one the tenths.
    if marks.len() > 1 {
        return Says::Comma(last == '.');
    }
    let whole: Vec<u8> = cell[..at].bytes().filter(u8::is_ascii_digit).collect();
    let after = cell[at + 1..].bytes().take_while(u8::is_ascii_digit);
    match after.count() == 3 && (1..=3).contains(&whole.len()) && whole[0] != b'0' {
        true => Says::Either(last),
        false => Says::Comma(last == ','),
    }
}

/// What all cells of a column say together.
#[derive(Default)]
pub(super) struct Signs {
    any: bool,
    comma: bool,
    point: bool,
    /// Something like 1,234 and something like 1.234.
    either: (bool, bool),
    day_first: bool,
    month_first: bool,
    either_day: bool,
    not: Not,
}
/// What not every cell can be.
#[derive(Default)]
struct Not {
    yesno: bool,
    number: bool,
    day: bool,
    moment: bool,
    mail: bool,
    link: bool,
    short: bool,
}
impl Signs {
    pub fn see(&mut self, cell: &str) {
        let cell = clean(cell);
        self.any = true;
        match says(cell) {
            Says::Nothing => {}
            Says::Comma(true) => self.comma = true,
            Says::Comma(false) => self.point = true,
            Says::Either(',') => self.either.0 = true,
            Says::Either(_) => self.either.1 = true,
        }
        let mut parts = cell
            .split('/')
            .map(|p| p.trim().parse::<u32>().unwrap_or(0));
        if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
            match first(a, b) {
                Some(true) => self.day_first |= a != b,
                Some(false) => self.month_first = true,
                None => self.either_day = true,
            }
        }
        // 007 and +49 are names made of digits, no numbers.
        let digits = cell.bytes().filter(u8::is_ascii_digit).count();
        let name = cell.starts_with('+')
            || digits >= 12
            || cell.len() > 1
                && cell.starts_with('0')
                && !matches!(cell.as_bytes()[1], b',' | b'.');
        let at = Some(cell).filter(|c| c.len() >= 8);
        let at = at.and_then(|c| read(c, Way::default()));
        self.not.yesno |= yes(cell).is_none() || cell.parse::<f64>().is_ok();
        self.not.number |= name || number(cell, Way::default()).is_none();
        self.not.day |= at.is_none_or(|(_, time, _)| time.is_some());
        self.not.moment |= at.is_none();
        self.not.mail |= mail(cell).is_none();
        self.not.link |= !cell.starts_with("https://") && !cell.starts_with("http://");
        self.not.short |= cell.contains('\n') || cell.chars().count() > 200;
    }
    /// `america` breaks the tie between days and months.
    pub fn way(&self, america: bool) -> Way {
        let one = |yes: bool, no: bool, tie: Option<bool>| match (yes, no) {
            (true, true) => None,
            (false, false) => tie,
            _ => Some(yes),
        };
        Way {
            // Where nothing else says it, 1.234 is more than a thousand, and so is 1,234.
            comma: one(
                self.comma,
                self.point,
                one(self.either.1, self.either.0, Some(false)),
            ),
            day_first: one(self.day_first, self.month_first, Some(!america)),
        }
    }
    /// What kind of field fits everything in the column.
    pub fn fits(&self, way: Way) -> FieldType {
        let either = self.either.0 || self.either.1;
        let days = way.day_first.is_some() || !self.either_day;
        match &self.not {
            _ if !self.any => FieldType::Text,
            not if !not.yesno => FieldType::Yesno,
            not if !not.number && (way.comma.is_some() || !either) => FieldType::Number,
            not if !not.day && days => FieldType::Date,
            not if !not.moment && days => FieldType::Moment,
            not if !not.mail => FieldType::Mail,
            not if !not.link => FieldType::Link,
            not if not.short => FieldType::Long,
            _ => FieldType::Text,
        }
    }
}
/// Whether the day stands first in 25/04, as far as the two numbers say it.
fn first(a: u32, b: u32) -> Option<bool> {
    match (a > 12, b > 12) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => (a == b).then_some(true),
    }
}

/// A cell without what a spreadsheet put around it.
pub(super) fn clean(cell: &str) -> &str {
    let cell = cell.trim();
    match cell.strip_prefix('\'') {
        // The mark of a cell that is no formula.
        Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
        _ => cell,
    }
}
/// At most so many characters, and whether something had to go.
pub(super) fn cut(text: &str, most: usize) -> (String, bool) {
    let text = text.trim().replace('\0', "");
    match text.char_indices().nth(most) {
        None => (text, false),
        Some(_) => (text.chars().take(most - 1).chain(['…']).collect(), true),
    }
}
pub(super) fn parts(cell: &str) -> impl Iterator<Item = &str> {
    cell.split(';').map(str::trim).filter(|p| !p.is_empty())
}

/// A number as digits with a point, whatever stands around it.
fn number_text(cell: &str, way: Way) -> Option<String> {
    let mut text = String::new();
    let comma = match says(cell) {
        Says::Nothing => false,
        Says::Comma(comma) => comma,
        Says::Either(_) => way.comma?,
    };
    let (thousand, tenth) = if comma { ('.', ',') } else { (',', '.') };
    let mut unit = String::new();
    for c in clean(cell).chars() {
        match c {
            '0'..='9' => text.push(c),
            '-' | '−' if text.is_empty() => text.push('-'),
            '+' if text.is_empty() => {}
            c if c == tenth && !text.contains('.') => text.push('.'),
            c if c == thousand || c.is_whitespace() || c == '\'' || c == '’' => {}
            c => unit.push(c),
        }
    }
    let known = ["", "€", "$", "£", "%", "chf", "eur", "usd", "gbp"];
    (text.bytes().any(|b| b.is_ascii_digit()) && known.contains(&unit.to_lowercase().as_str()))
        .then_some(text)
}
pub(super) fn number(cell: &str, way: Way) -> Option<f64> {
    number_text(cell, way)?
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
}
/// Whole cents, without the errors of a floating point.
pub(super) fn cents(cell: &str, way: Way) -> Option<i64> {
    let text = number_text(cell, way)?;
    let (minus, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, &*text),
    };
    let (whole, rest) = text.split_once('.').unwrap_or((text, ""));
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let mut tail = rest.bytes().map(|b| i64::from(b - b'0'));
    let (tens, ones, next) = (
        tail.next().unwrap_or(0),
        tail.next().unwrap_or(0),
        tail.next().unwrap_or(0),
    );
    let cents = whole
        .checked_mul(100)?
        .checked_add(tens * 10 + ones + i64::from(next >= 5))?;
    Some(if minus { -cents } else { cents })
}
pub(super) fn yes(cell: &str) -> Option<bool> {
    match clean(cell).to_lowercase().as_str() {
        "true" | "yes" | "ja" | "wahr" | "1" | "x" => Some(true),
        "false" | "no" | "nein" | "falsch" | "0" => Some(false),
        _ => None,
    }
}

fn day(text: &str, way: Way) -> Option<NaiveDate> {
    let part = text.chars().find(|c| matches!(c, '-' | '.' | '/'))?;
    let all: Vec<&str> = text.split(part).map(str::trim).collect();
    let [a, b, c] = all[..] else { return None };
    let n = |t: &str| t.parse::<u32>().ok();
    let (year, month, day) = match (part, a.len()) {
        (_, 4) => (n(a)?, n(b)?, n(c)?),
        ('/', _) if !first(n(a)?, n(b)?).or(way.day_first)? => (n(c)?, n(a)?, n(b)?),
        _ => (n(c)?, n(b)?, n(a)?),
    };
    let year = if year < 100 { year + 2000 } else { year };
    NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)
        .filter(|_| (1900..=2200).contains(&year))
}
fn clock(text: &str) -> Option<NaiveTime> {
    let low = text.trim().to_lowercase();
    let late = low.ends_with("pm");
    let half = late || low.ends_with("am");
    let bare = low.trim_end_matches(|c: char| c.is_alphabetic() || c == ' ' || c == '.');
    let mut all = bare
        .split(':')
        .map(|p| p.split('.').next()?.trim().parse::<u32>().ok());
    let (h, m, s) = (
        all.next()??,
        all.next()??,
        all.next().flatten().unwrap_or(0),
    );
    let h = match (half, late) {
        (false, _) => h,
        (_, true) => h % 12 + 12,
        _ => h % 12,
    };
    NaiveTime::from_hms_opt(h, m, s)
}
/// A day, and the time if there is one. True if it says its own zone, as everything from HubSpot does.
fn read(cell: &str, way: Way) -> Option<(NaiveDate, Option<NaiveTime>, bool)> {
    let cell = clean(cell);
    if let Ok(at) = DateTime::parse_from_rfc3339(cell) {
        let at = at.with_timezone(&Utc).naive_utc();
        return Some((at.date(), Some(at.time()), true));
    }
    if cell.len() >= 11 && cell.bytes().all(|b| b.is_ascii_digit()) {
        let at = DateTime::from_timestamp_millis(cell.parse().ok()?)?.naive_utc();
        return Some((at.date(), Some(at.time()), true));
    }
    let end = cell.find([' ', 'T', ',']).unwrap_or(cell.len());
    let time = cell[end..].trim_matches([' ', 'T', ',']);
    Some((day(&cell[..end], way)?, clock(time), false))
}
/// A moment. A day alone begins at its midnight there.
pub(super) fn moment(cell: &str, way: Way, clock: &Clock) -> Option<Time> {
    let (day, time, utc) = read(cell, way)?;
    let shown = day.and_time(time.unwrap_or(NaiveTime::MIN));
    Some(if utc {
        shown.and_utc()
    } else {
        clock.at(shown)
    })
}
/// A day. Midnight in UTC is how HubSpot writes a day, so it is never shifted.
pub(super) fn date(cell: &str, way: Way, clock: &Clock) -> Option<NaiveDate> {
    let (day, time, utc) = read(cell, way)?;
    match time {
        Some(time) if utc && time != NaiveTime::MIN => {
            Some(clock.shows(day.and_time(time).and_utc()).date())
        }
        _ => Some(day),
    }
}

/// The domain of a web address or of what somebody wrote for one.
pub(super) fn domain(cell: &str) -> Option<String> {
    zack_proto::same::domain(clean(cell))
}
pub(super) fn mail(cell: &str) -> Option<String> {
    let text = clean(cell);
    let text = text.strip_prefix("mailto:").unwrap_or(text);
    let (name, host) = text.rsplit_once('@')?;
    let fine = !name.is_empty() && host.contains('.') && !text.contains(char::is_whitespace);
    (fine && text.chars().count() <= 254).then(|| text.to_owned())
}

/// A name as it is compared: small, with single blanks.
pub(super) fn name_key(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}
/// Letters and digits only, small.
pub(super) fn squeezed(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// The value of an own field. Text goes into a choice by its key or by its name.
pub(super) fn own(
    kind: FieldType,
    options: &[FieldOption],
    cell: &str,
    way: Way,
    clock: &Clock,
) -> Option<FieldValue> {
    let cell = clean(cell);
    let text = |t: String| Short::new(&t).map(FieldValue::Text);
    let option = |t: &str| {
        let low = t.to_lowercase();
        let key = options.iter().find(|o| &*o.key == t);
        key.or_else(|| options.iter().find(|o| o.name.to_lowercase() == low))
            .map(|o| o.key.to_string())
    };
    match kind {
        FieldType::Text | FieldType::Long | FieldType::Phone | FieldType::Link => {
            text(cut(cell, 4000).0)
        }
        FieldType::Mail => text(mail(cell)?),
        FieldType::Number | FieldType::Percent => number(cell, way).map(FieldValue::Number),
        FieldType::Money => cents(cell, way).map(|c| FieldValue::Number(c as f64)),
        FieldType::Date => text(date(cell, way, clock)?.to_string()),
        FieldType::Moment => {
            let at = moment(cell, way, clock)?;
            text(at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        }
        FieldType::Yesno => yes(cell).map(FieldValue::Yesno),
        FieldType::Choice => text(option(cell)?),
        FieldType::Choices => {
            let all: Vec<_> = parts(cell)
                .filter_map(option)
                .filter_map(|t| Short::new(&t))
                .take(100)
                .collect();
            (!all.is_empty()).then_some(FieldValue::Many(all))
        }
        // Who that is here nobody can say.
        FieldType::Person => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const POINT: Way = Way {
        comma: Some(false),
        day_first: Some(false),
    };
    const COMMA: Way = Way {
        comma: Some(true),
        day_first: Some(true),
    };
    fn signs(cells: &[&str]) -> Signs {
        let mut signs = Signs::default();
        cells.iter().for_each(|c| signs.see(c));
        signs
    }
    fn berlin() -> Clock {
        let at = |t: &str| t.parse::<Time>().unwrap();
        Clock(vec![
            (at("2025-10-26T01:00:00Z"), 3600),
            (at("2026-03-29T01:00:00Z"), 7200),
            (at("2026-10-25T01:00:00Z"), 3600),
        ])
    }

    #[test]
    fn amounts_of_both_countries_are_whole_cents() {
        for (cell, way, is) in [
            ("4,321.25", POINT, 432_125),
            ("4.321,25", COMMA, 432_125),
            ("4321.25", POINT, 432_125),
            ("1.234.567,8 €", COMMA, 123_456_780),
            ("-0.29", POINT, -29),
            ("'-12", POINT, -1200),
            ("0.285", POINT, 29),
            ("EUR 19.99", POINT, 1999),
            (".5", POINT, 50),
        ] {
            assert_eq!(cents(cell, way), Some(is), "{cell}");
        }
        for cell in ["", "about 5 k", "-", "€", "99999999999999999999"] {
            assert_eq!(cents(cell, POINT), None, "{cell}");
        }
        for n in (-5_000..5_000).step_by(7) {
            let text = format!(
                "{}{}.{:02}",
                if n < 0 { "-" } else { "" },
                i64::abs(n) / 100,
                i64::abs(n) % 100
            );
            assert_eq!(cents(&text, POINT), Some(n), "{text}");
        }
    }
    #[test]
    fn a_cell_that_is_clear_needs_no_column() {
        for way in [POINT, COMMA] {
            for (cell, is) in [
                ("12,34", 1234),
                ("12.34", 1234),
                ("1.234,5", 123_450),
                ("1,234.5", 123_450),
                ("1.234.567", 123_456_700),
                ("0,285", 29),
                ("1234.567", 123_457),
                ("1 234,567", 123_457),
                ("1234", 123_400),
            ] {
                assert_eq!(cents(cell, way), Some(is), "{cell}");
            }
            let day = |cell| date(cell, way, &Clock::default()).map(|d| d.to_string());
            assert_eq!(day("25/04/2026").as_deref(), Some("2026-04-25"));
            assert_eq!(day("04/25/2026").as_deref(), Some("2026-04-25"));
        }
        assert_eq!(cents("1,234", POINT), Some(123_400));
        assert_eq!(cents("1,234", COMMA), Some(123));
        assert_eq!(
            date("03/04/2026", COMMA, &Clock::default())
                .unwrap()
                .to_string(),
            "2026-04-03"
        );
    }
    #[test]
    fn a_column_decides_how_its_other_cells_are_read() {
        let comma = |cells: &[&str]| signs(cells).way(false).comma;
        assert_eq!(comma(&["1.200", "35,50"]), Some(true));
        assert_eq!(comma(&["1,200", "35.50"]), Some(false));
        assert_eq!(comma(&["1,200", "3,400"]), Some(false), "thousands");
        assert_eq!(comma(&["1.200", "3.400"]), Some(true), "thousands");
        assert_eq!(comma(&["4321.25", "1000.0"]), Some(false));
        assert_eq!(comma(&["12", "7"]), Some(false));
        // Who contradicts themselves says nothing about the rest.
        assert_eq!(comma(&["1.234,50", "1,234.50"]), None);
        assert_eq!(comma(&["1.200", "1,200"]), None);
        let day = |cells: &[&str], america| signs(cells).way(america).day_first;
        assert_eq!(day(&["04/03/2026", "04/25/2026"], false), Some(false));
        assert_eq!(day(&["04/03/2026", "25/04/2026"], true), Some(true));
        assert_eq!(day(&["04/03/2026"], true), Some(false));
        assert_eq!(day(&["04/03/2026"], false), Some(true));
        assert_eq!(day(&["25/04/2026", "04/25/2026"], false), None);
        let none = Way {
            comma: None,
            day_first: None,
        };
        assert_eq!(cents("1.200", none), None);
        assert_eq!(cents("35,50", none), Some(3550));
        assert_eq!(date("04/03/2026", none, &Clock::default()), None);
    }
    #[test]
    fn days_are_never_shifted_and_moments_are() {
        let clock = berlin();
        let day = |cell, way| date(cell, way, &clock).map(|d| d.to_string());
        for (cell, way, is) in [
            ("2026-04-30T00:00:00Z", POINT, "2026-04-30"),
            // The end of the 30th of April is the 1st of May in Berlin.
            ("2026-04-30T22:00:00.000Z", POINT, "2026-05-01"),
            ("2026-11-01", POINT, "2026-11-01"),
            ("30.4.26", COMMA, "2026-04-30"),
            ("04/30/2026", POINT, "2026-04-30"),
            ("30/04/2026 23:30", COMMA, "2026-04-30"),
            ("1777507200000", POINT, "2026-04-30"),
        ] {
            assert_eq!(day(cell, way).as_deref(), Some(is), "{cell}");
        }
        for cell in ["", "soon", "2026-13-01", "31.02.2026", "12", "1.5"] {
            assert_eq!(day(cell, COMMA), None, "{cell}");
        }
        let at = |cell| moment(cell, COMMA, &clock).unwrap().to_rfc3339();
        assert_eq!(at("2026-02-14 15:22:31"), "2026-02-14T14:22:31+00:00");
        assert_eq!(at("14.07.2026 15:22"), "2026-07-14T13:22:00+00:00");
        assert_eq!(at("2026-07-14 03:22 PM"), "2026-07-14T13:22:00+00:00");
        assert_eq!(at("2026-07-14T15:22:00Z"), "2026-07-14T15:22:00+00:00");
        // Both sides of the hour that does not exist, and the hour that comes twice.
        assert_eq!(at("2026-03-29 01:59"), "2026-03-29T00:59:00+00:00");
        assert_eq!(at("2026-03-29 03:00"), "2026-03-29T01:00:00+00:00");
        assert_eq!(at("2026-10-25 02:30"), "2026-10-25T00:30:00+00:00");
        assert_eq!(at("2026-10-25 03:00"), "2026-10-25T02:00:00+00:00");
    }
    #[test]
    fn addresses_and_domains() {
        for (cell, is) in [
            ("https://www.Example.com/de?x=1", "example.com"),
            ("example.co.uk", "example.co.uk"),
            ("ada@example.com", "example.com"),
            ("http://my-shop.example.com:8080", "my-shop.example.com"),
        ] {
            assert_eq!(domain(cell).as_deref(), Some(is));
        }
        assert_eq!(domain("Example Ltd"), None);
        assert_eq!(domain("Example & Co. KG"), None);
        assert_eq!(
            mail("mailto:ada@example.com").as_deref(),
            Some("ada@example.com")
        );
        assert_eq!(mail("ada at example.com"), None);
    }
    #[test]
    fn a_column_says_what_kind_of_field_it_is() {
        let of = |cells: &[&str]| {
            let signs = signs(cells);
            signs.fits(signs.way(false))
        };
        assert_eq!(of(&["12", "3.5"]), FieldType::Number);
        assert_eq!(of(&["007", "12"]), FieldType::Text);
        assert_eq!(of(&["+49 30 1234", "12"]), FieldType::Text);
        assert_eq!(of(&["Yes", "no"]), FieldType::Yesno);
        assert_eq!(of(&["1", "0"]), FieldType::Number);
        assert_eq!(of(&["2026-01-02", "2026-02-03"]), FieldType::Date);
        assert_eq!(of(&["2026-01-02 10:00", "2026-02-03"]), FieldType::Moment);
        assert_eq!(
            of(&["https://a.example", "http://b.example"]),
            FieldType::Link
        );
        assert_eq!(of(&["one", "two\nlines"]), FieldType::Long);
        assert_eq!(of(&[]), FieldType::Text);
        assert_eq!(of(&["0,5", "1.200"]), FieldType::Number);
        assert_eq!(of(&["1.200", "1,200"]), FieldType::Text);
        assert_eq!(of(&["03/04/2026", "25/04/2026"]), FieldType::Date);
    }
    #[test]
    fn choices_are_found_by_key_and_by_name() {
        let all = [("a", "First"), ("b", "Second")];
        let all = all.map(|(k, n)| FieldOption {
            key: Short::new(k).unwrap(),
            name: Short::new(n).unwrap(),
        });
        let of = |kind, cell| own(kind, &all, cell, POINT, &Clock::default());
        assert_eq!(
            of(FieldType::Choice, "second"),
            Some(FieldValue::Text(Short::new("b").unwrap()))
        );
        assert_eq!(of(FieldType::Choice, "third"), None);
        let both = vec![Short::new("a").unwrap(), Short::new("b").unwrap()];
        assert_eq!(
            of(FieldType::Choices, "a;Second;x"),
            Some(FieldValue::Many(both))
        );
    }
    #[test]
    fn long_text_is_cut_between_characters() {
        assert_eq!(cut("  äöü ", 3), ("äöü".into(), false));
        assert_eq!(cut("äöüß", 3), ("äö…".into(), true));
    }
}
