//! What somebody types beside a field: a number, a span of numbers, or days in words, in either
//! language.
use chrono::NaiveDate;
use zack_proto::Is;
use zack_proto::rules::fold;
use zack_proto::when;

/// "10.000,50", "10,000.50", "1 000" and "80 %". Three digits behind the only mark are thousands.
pub fn number(text: &str) -> Option<f64> {
    let mut text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    for sign in ["€", "$", "£", "%", "EUR", "USD", "GBP", "CHF"] {
        text = text.replace(sign, "");
    }
    let marks: Vec<(usize, char)> = text
        .char_indices()
        .filter(|(_, c)| matches!(c, '.' | ','))
        .collect();
    let point = marks.last().and_then(|(at, mark)| {
        let same = marks.iter().filter(|m| m.1 == *mark).count();
        let behind = text.len() - at - 1;
        let whole = text[..*at].trim_start_matches('-');
        let short = (1..=3).contains(&whole.len()) && whole != "0";
        let thousands = same > 1 || marks.len() == 1 && behind == 3 && short;
        (!thousands).then_some(*at)
    });
    let digits: String = text
        .char_indices()
        .filter_map(|(at, c)| match c {
            '.' | ',' if Some(at) == point => Some('.'),
            '.' | ',' => None,
            c => Some(c),
        })
        .collect();
    let plain = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-');
    let n: f64 = digits.chars().all(plain).then(|| digits.parse().ok())??;
    n.is_finite().then_some(n)
}
/// Both sides of "10 to 50", "10 bis 50" and "10 - 50".
fn sides(text: &str) -> Option<(&str, &str)> {
    let marks = [" bis ", " to ", " und ", " and ", " - ", "–", "…", ".."];
    let found = marks.iter().find_map(|m| text.split_once(m));
    // "10-50", and never the sign of "-50".
    let found = found.or_else(|| {
        let at = text.char_indices().skip(1).find(|(_, c)| *c == '-')?.0;
        Some((&text[..at], &text[at + 1..]))
    });
    found.map(|(a, b)| (a.trim(), b.trim()))
}
/// One number, or two for everything between them.
pub fn numbers(text: &str) -> Vec<f64> {
    let text = fold(text);
    let text = ["zwischen ", "between ", "von ", "from "]
        .iter()
        .find_map(|w| text.strip_prefix(w))
        .unwrap_or(&text);
    if let Some(one) = number(text) {
        return vec![one];
    }
    let both = sides(text).and_then(|(a, b)| Some(vec![number(a)?, number(b)?]));
    both.unwrap_or_default()
}
/// The words of a list: "DE, AT, CH".
pub fn words(text: &str) -> Vec<String> {
    let all = text.split([',', ';', '\n']).map(str::trim);
    all.filter(|w| !w.is_empty()).map(String::from).collect()
}

/// A question about days, with what it needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Days {
    Count(Is, u32),
    On(Is, NaiveDate),
    Between(NaiveDate, NaiveDate),
}
fn starts<'a>(text: &'a str, words: &[&str]) -> Option<&'a str> {
    let rest = words.iter().find_map(|w| text.strip_prefix(w))?;
    let free = rest.chars().next().is_none_or(|c| !c.is_alphabetic());
    free.then_some(rest.trim())
}
const LAST: [&str; 11] = [
    "in den letzten",
    "in the last",
    "letzten",
    "letzter",
    "letztes",
    "letzte",
    "vergangene",
    "last",
    "past",
    "seit",
    "since",
];
const NEXT: [&str; 11] = [
    "in den nachsten",
    "in the next",
    "nachsten",
    "nachster",
    "nachstes",
    "nachste",
    "kommenden",
    "kommende",
    "next",
    "coming",
    "in",
];
const AGO: [&str; 4] = ["vor mehr als", "more than", "alter als", "older than"];
const BEFORE: [&str; 3] = ["vor dem", "before", "vor"];
const AFTER: [&str; 3] = ["nach dem", "after", "nach"];
const NOT: [&str; 3] = ["nicht am", "not on", "nicht"];

/// "14", "14 days", "3 Wochen". A month counts 30 days, and a year 365.
fn count(text: &str) -> Option<u32> {
    let end = text.find(|c: char| !c.is_ascii_digit());
    let (n, unit) = text.split_at(end.unwrap_or(text.len()));
    let n: u32 = n.parse().ok()?;
    let unit = unit.trim();
    let unit = unit.strip_suffix(" ago").unwrap_or(unit);
    let unit = unit.strip_suffix(" her").unwrap_or(unit);
    let days = match unit {
        "" | "d" | "t" => 1,
        u if "days".starts_with(u) || "tagen".starts_with(u) => 1,
        u if "weeks".starts_with(u) || "wochen".starts_with(u) => 7,
        u if "months".starts_with(u) || "monaten".starts_with(u) => 30,
        u if "years".starts_with(u) || "jahren".starts_with(u) => 365,
        _ => return None,
    };
    n.checked_mul(days).filter(|n| (1..=36500).contains(n))
}
/// "1. bis 15. März": the first side takes the month of the second.
fn span(text: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let (a, b) = sides(text)?;
    let to = when::day(b, today)?;
    let alone = |c: char| c.is_ascii_digit() || c == '.';
    let from = when::day(a, today).filter(|_| !a.chars().all(alone));
    let from = from.or_else(|| {
        let day: u32 = a.trim_end_matches('.').parse().ok()?;
        chrono::Datelike::with_day(&to, day)
    });
    let from = from.or_else(|| when::day(a, today))?;
    Some((from, to))
}
/// What the words can mean, the likeliest first. Nothing for words that name no days: then the usual
/// questions are searched for them.
pub fn days(typed: &str, today: NaiveDate) -> Vec<Days> {
    let text = fold(typed);
    let text = text.trim();
    if let Some(n) = count(text) {
        if text.ends_with(" ago") || text.ends_with(" her") {
            return vec![Days::Count(Is::Before, n)];
        }
        return vec![
            Days::Count(Is::LastDays, n),
            Days::Count(Is::NextDays, n),
            Days::Count(Is::Before, n),
            Days::Count(Is::After, n),
        ];
    }
    for (words, is) in [
        (&AGO[..], Is::Before),
        (&LAST, Is::LastDays),
        (&NEXT, Is::NextDays),
    ] {
        if let Some(n) = starts(text, words).and_then(count) {
            return vec![Days::Count(is, n)];
        }
    }
    // The day itself is read as it was typed: a folded "März" is no month.
    let plain = typed.trim().to_lowercase();
    if let Some((a, b)) = span(&plain, today) {
        return vec![Days::Between(a, b)];
    }
    for (words, is) in [
        (&NOT[..], Is::IsNot),
        (&BEFORE, Is::Before),
        (&AFTER, Is::After),
    ] {
        if let Some(day) = starts(&plain, words).and_then(|t| when::day(t, today)) {
            return vec![Days::On(is, day)];
        }
    }
    let on = |day| [Is::Is, Is::Before, Is::After, Is::IsNot].map(|is| Days::On(is, day));
    when::day(&plain, today).map_or(vec![], |day| on(day).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_in_both_languages() {
        for (text, n) in [
            ("1000", 1000.0),
            ("10.000", 10_000.0),
            ("10,000", 10_000.0),
            ("10.000,50", 10_000.5),
            ("10,000.50", 10_000.5),
            ("1.000.000", 1_000_000.0),
            ("90,5", 90.5),
            ("90.50 €", 90.5),
            ("0,125", 0.125),
            ("1 000 EUR", 1000.0),
            ("80 %", 80.0),
            ("-5", -5.0),
        ] {
            assert_eq!(number(text), Some(n), "{text}");
        }
        for text in ["", "abc", "1x", "-", "inf", "nan"] {
            assert_eq!(number(text), None, "{text}");
        }
        for text in [
            "10 bis 50",
            "10-50",
            "10 – 50",
            "zwischen 10 und 50",
            "10 to 50",
        ] {
            assert_eq!(numbers(text), [10.0, 50.0], "{text}");
        }
        assert_eq!(numbers("-5"), [-5.0]);
        assert_eq!(numbers("10 bis"), [] as [f64; 0]);
    }

    #[test]
    fn days_are_read_in_words() {
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        let today = day("2026-12-27");
        let first = |text: &str| days(text, today).into_iter().next();
        for (text, n) in [
            ("last 14 days", 14),
            ("letzte 14 Tage", 14),
            ("in den letzten 2 Wochen", 14),
            ("14", 14),
        ] {
            assert_eq!(first(text), Some(Days::Count(Is::LastDays, n)), "{text}");
        }
        for text in ["nächste 14 Tage", "next 2 weeks", "in 14 Tagen"] {
            assert_eq!(first(text), Some(Days::Count(Is::NextDays, 14)), "{text}");
        }
        for text in [
            "vor mehr als 30 Tagen",
            "more than 30 days ago",
            "30 days ago",
        ] {
            assert_eq!(first(text), Some(Days::Count(Is::Before, 30)), "{text}");
        }
        let march = day("2027-03-01");
        for (text, is) in [
            ("1. März", Is::Is),
            ("vor dem 1. März", Is::Before),
            ("before 1 March", Is::Before),
            ("nach 1. März", Is::After),
            ("not on 1 March", Is::IsNot),
        ] {
            assert_eq!(first(text), Some(Days::On(is, march)), "{text}");
        }
        for text in [
            "1. bis 15. März",
            "1. März bis 15. März",
            "1 March to 15 March",
        ] {
            let both = Days::Between(march, day("2027-03-15"));
            assert_eq!(first(text), Some(both), "{text}");
        }
        for text in ["", "month", "nächster Monat", "xyz"] {
            assert_eq!(first(text), None, "{text}");
        }
    }
}
