//! The contacts of a project, which are the list of contacts with only its own, and what one typed
//! line says about somebody.
use super::*;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Utc, Weekday};

#[derive(Clone, Debug)]
pub enum ContactAct {
    /// The project's own menu.
    ProjectMenu,
    /// Go to the contacts of the open project and start typing.
    Start,
    Tab(bool),
}

/// View state. Lives as long as the window.
#[derive(Clone, Debug, Default)]
pub struct Contacts {
    /// The project shows its contacts instead of its issues.
    pub on: bool,
}

/// What one typed or pasted line says about a contact.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    pub name: String,
    pub company: String,
    pub email: String,
    pub phone: String,
    /// What is not clearly one of the above. Nothing that was typed gets lost.
    pub rest: Vec<String>,
}

pub(super) fn is_email(w: &str) -> bool {
    w.split_once('@').is_some_and(|(a, b)| {
        !a.is_empty() && !b.contains('@') && b.contains('.') && !b.starts_with('.')
    })
}
/// "2026-12-27", "27.12.2026" or "12/27/26".
fn is_date(p: &str) -> bool {
    ['-', '.', '/'].iter().any(|sep| {
        let l: Vec<&str> = p.trim_end_matches('.').split(*sep).map(str::trim).collect();
        let digits = l.iter().all(|x| x.chars().all(|c| c.is_ascii_digit()));
        let sizes: Vec<usize> = l.iter().map(|x| x.len()).collect();
        digits && matches!(sizes[..], [4, 1..=2, 1..=2] | [1..=2, 1..=2, 2 | 4])
    })
}
/// A phone number that cannot be read as anything else, without the word in front of it. A bare
/// number could be an order or a postcode, so it takes a "+", a "0" or gaps.
fn phone(p: &str) -> Option<&str> {
    const LABELS: [&str; 9] = [
        "tel", "phone", "telefon", "fon", "mobile", "mobil", "cell", "handy", "t",
    ];
    let at = p.find(|c: char| !c.is_alphabetic()).unwrap_or(p.len());
    let (word, after) = p.split_at(at);
    let sign = after.starts_with(['.', ':']);
    let labelled = LABELS.contains(&word.to_lowercase().as_str()) && (sign || word.len() > 1);
    let p = if labelled {
        after.trim_start_matches(['.', ':', ' '])
    } else {
        p
    };
    // An extension is part of the number: "ext 9", "x42".
    let low = p.to_ascii_lowercase();
    let end = low.find(|c: char| c.is_ascii_alphabetic());
    let (number, ext) = low.split_at(end.unwrap_or(low.len()));
    let digits = ["ext", "x"].iter().find_map(|w| ext.strip_prefix(w));
    let digits = digits.map(|d| d.trim_start_matches(['.', ':']).trim());
    let whole = digits.map_or(ext.is_empty(), |d| {
        !d.is_empty() && d.len() < 7 && d.chars().all(|c| c.is_ascii_digit())
    });
    let count = number.chars().filter(char::is_ascii_digit).count();
    let shape = number
        .chars()
        .all(|c| c.is_ascii_digit() || " +-/().".contains(c));
    let number = number.trim();
    let clear = labelled
        || number.starts_with(['+', '0', '('])
        || (count >= 7 && number.contains([' ', '-', '/', '.']));
    (whole && shape && clear && (6..=15).contains(&count) && !is_date(number)).then_some(p.trim())
}
/// Whether a legal form stands behind the first word. The short ones are ordinary letters in some
/// language, so they count only as a company writes them: "Example AG", "Example e.V.".
fn is_company(p: &str) -> bool {
    const FORMS: [&str; 11] = [
        "gmbh", "mbh", "ohg", "gbr", "kgaa", "inc", "llc", "ltd", "corp", "plc", "srl",
    ];
    const SHORT: [&str; 12] = [
        "AG", "KG", "UG", "SE", "SA", "BV", "NV", "OY", "AB", "eG", "eV", "eK",
    ];
    let words: Vec<&str> = p
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    (1..words.len()).any(|n| {
        let bare = words[n].replace('.', "");
        FORMS.contains(&bare.to_lowercase().as_str())
            || SHORT.contains(&bare.as_str())
            || (n > 1 && words[n - 1] == "&" && bare.eq_ignore_ascii_case("co"))
    })
}
fn letters(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Reads "Anna Berg, anna@example.com, Example GmbH" by rules alone. What they do not settle is
/// left for a note instead of being guessed into a field.
pub fn read_line(text: &str) -> Line {
    let mut out = Line::default();
    let mut words: Vec<String> = vec![];
    for part in text.split([',', ';', '|', '\t', '<', '>', '\n']) {
        // An address may stand among other words, a number behind them.
        let mut left = vec![];
        for w in part.split_whitespace() {
            let mail = w
                .trim_start_matches("mailto:")
                .trim_matches(['(', ')', '"', '.', ':']);
            if out.email.is_empty() && is_email(mail) {
                out.email = mail.into();
            } else {
                left.push(w);
            }
        }
        if out.phone.is_empty() {
            for n in 0..left.len() {
                let tail = left[n..].join(" ");
                // Behind other words only what could be nothing else: not "Order 1234-5678".
                let odd = n > 0 && tail.starts_with(|c: char| ('1'..='9').contains(&c));
                let fax = n > 0 && letters(left[n - 1]) == "fax";
                if let Some(p) = phone(&tail).filter(|_| !odd && !fax) {
                    out.phone = p.into();
                    left.truncate(n);
                    break;
                }
            }
        }
        if !left.is_empty() {
            words.push(left.join(" "));
        }
    }
    // "Example, Inc." is one name.
    if let Some(n) = (1..words.len())
        .find(|n| is_company(&format!("x {}", words[*n])) && !words[*n].contains(' '))
    {
        let form = words.remove(n);
        words[n - 1] = format!("{}, {form}", words[n - 1]);
    }

    let named = |w: &String| w.chars().any(char::is_alphabetic) && !w.contains('@');
    // The address says which company it is, as long as somebody else is named beside it.
    let (user, host) = out.email.split_once('@').unwrap_or_default();
    let host = letters(host.rsplit('.').nth(1).unwrap_or_default());
    let user = user.to_lowercase();
    let theirs = |n: usize| {
        !host.is_empty()
            && letters(&words[n]) == host
            && (n > 0
                || words[1..].iter().any(|w| {
                    let mut l = w.split_whitespace().map(letters);
                    l.any(|x| x.chars().count() > 1 && user.contains(&x))
                }))
    };
    let firm = words
        .iter()
        .position(|w| is_company(w))
        .or_else(|| (0..words.len()).find(|n| theirs(*n)));
    if let Some(n) = firm {
        out.company = words.remove(n);
    }
    if let Some(n) = words.iter().position(named) {
        out.name = words.remove(n);
    }
    out.rest = words;
    if out.name.is_empty() {
        out.name = match out.email.split_once('@') {
            // A company alone is the contact itself.
            _ if !out.company.is_empty() => std::mem::take(&mut out.company),
            Some((a, _)) => a
                .split(['.', '_', '-', '+'])
                .filter(|x| !x.is_empty())
                .map(|x| {
                    let mut c = x.chars();
                    c.next()
                        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" "),
            None if !out.phone.is_empty() => std::mem::take(&mut out.phone),
            None if !out.rest.is_empty() => out.rest.remove(0),
            None => String::new(),
        };
    }
    out
}
/// Every line is a contact of its own.
pub fn read_lines(text: &str) -> Vec<Line> {
    text.lines()
        .map(read_line)
        .filter(|l| !l.name.is_empty())
        .collect()
}

fn weekday(w: &str) -> Option<Weekday> {
    use Weekday::*;
    const NAMES: [(Weekday, &str, &str); 7] = [
        (Mon, "monday", "montag"),
        (Tue, "tuesday", "dienstag"),
        (Wed, "wednesday", "mittwoch"),
        (Thu, "thursday", "donnerstag"),
        (Fri, "friday", "freitag"),
        (Sat, "saturday", "samstag"),
        (Sun, "sunday", "sonntag"),
    ];
    NAMES.iter().find(|n| n.1 == w || n.2 == w).map(|n| n.0)
}
fn month(w: &str) -> Option<u32> {
    const NAMES: [(&str, &str); 12] = [
        ("january", "januar"),
        ("february", "februar"),
        ("march", "märz"),
        ("april", "april"),
        ("may", "mai"),
        ("june", "juni"),
        ("july", "juli"),
        ("august", "august"),
        ("september", "september"),
        ("october", "oktober"),
        ("november", "november"),
        ("december", "dezember"),
    ];
    let w = w.trim_end_matches('.');
    let hit = |n: &str| n == w || (w.chars().count() == 3 && n.starts_with(w));
    NAMES
        .iter()
        .position(|n| hit(n.0) || hit(n.1))
        .map(|n| n as u32 + 1)
}
/// A day in words. Without a year it is the next one.
fn day_of(words: &[String], today: NaiveDate) -> Option<NaiveDate> {
    let ahead = |n: u32| today.checked_add_days(Days::new(n.into()));
    let coming = |m: u32, d: u32| {
        NaiveDate::from_ymd_opt(today.year(), m, d)
            .filter(|x| *x >= today)
            .or_else(|| NaiveDate::from_ymd_opt(today.year() + 1, m, d))
    };
    let until = |w: Weekday| {
        let n = (7 + w.num_days_from_monday() - today.weekday().num_days_from_monday()) % 7;
        if n == 0 { 7 } else { n }
    };
    let number = |w: &str| w.trim_end_matches('.').parse::<u32>().ok();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["today" | "heute"] => Some(today),
        ["tomorrow" | "morgen"] => ahead(1),
        ["next", "week"] | ["nächste", "woche"] => ahead(until(Weekday::Mon)),
        ["in", n, "days" | "day" | "tagen" | "tag"] => ahead(number(n).filter(|n| *n < 1000)?),
        ["in", n, "weeks" | "week" | "wochen" | "woche"] => {
            ahead(number(n).filter(|n| *n < 150)? * 7)
        }
        [one] => {
            if let Some(w) = weekday(one) {
                return ahead(until(w));
            }
            if let Ok(d) = one.parse() {
                return Some(d);
            }
            // "8.1." or "8.1.2027". Without the last dot it could be a version.
            let p: Vec<&str> = one.split('.').collect();
            match p[..] {
                [d, m, ""] => coming(m.parse().ok()?, d.parse().ok()?),
                [d, m, y] if y.len() == 4 => {
                    NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
                }
                _ => None,
            }
        }
        [a, b] => match (month(a), number(b), number(a), month(b)) {
            (Some(m), Some(d), ..) | (_, _, Some(d), Some(m)) => coming(m, d),
            _ => None,
        },
        _ => None,
    }
}
/// The same from one line.
pub fn day(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    let words = text.to_lowercase();
    let words: Vec<String> = words.split_whitespace().map(Into::into).collect();
    day_of(&words, today)
}
/// "Send the offer on Friday" is what to do and when.
pub fn read_step(text: &str, today: NaiveDate) -> (String, Option<NaiveDate>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    for n in (1..=3).rev().filter(|n| *n < words.len()) {
        let (head, tail) = words.split_at(words.len() - n);
        let tail: Vec<String> = tail
            .iter()
            .map(|w| w.trim_end_matches([',', '!']).to_lowercase())
            .collect();
        let Some(day) = day_of(&tail, today) else {
            continue;
        };
        let mut head = head.to_vec();
        if head.len() > 1
            && let Some("on" | "by" | "until" | "am" | "bis") =
                head.last().map(|w| w.to_lowercase()).as_deref()
        {
            head.pop();
        }
        return (head.join(" ").trim_end_matches(',').to_string(), Some(day));
    }
    (words.join(" "), None)
}

/// The first characters, at most `n`.
fn first(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
/// The name in a message. It leaves room for what happened.
pub(super) fn brief(name: &str) -> String {
    match first(name, 32) {
        s if s == name => s,
        s => format!("{}…", s.trim_end()),
    }
}
impl State {
    /// The contacts of a project are on screen.
    pub fn on_contacts(&self) -> bool {
        self.screen == Screen::Projects && self.proj.is_some() && self.contacts.on
    }
    /// How long ago that was, as short as "4m" or "3d". Empty for something that never was.
    pub fn since(&self, at: Option<DateTime<Utc>>) -> String {
        at.map_or_else(String::new, |at| sync::ago_from(at, self.now()))
    }
    /// The day of that, "Dec 22", with the year if it is another one.
    pub fn day_of(&self, at: DateTime<Utc>) -> String {
        let (day, today) = (at.with_timezone(&Local).date_naive(), self.today());
        let words = if day.year() == today.year() {
            "%b %-d"
        } else {
            "%b %-d, %Y"
        };
        day.format(words).to_string()
    }
    /// The demo stands still on its own day.
    pub fn today(&self) -> NaiveDate {
        if self.live.is_some() {
            return Local::now().date_naive();
        }
        NaiveDate::from_ymd_opt(2026, 12, 27).unwrap_or_default()
    }
    /// Contacts that match, the ones called `q` first.
    pub(super) fn contact_results(&self, q: &str, hit: &dyn Fn(&str) -> bool) -> Vec<PalItem> {
        let mut found: Vec<&Contact> = self
            .db
            .contacts
            .iter()
            .map(|c| &**c)
            .filter(|c| {
                hit(&format!(
                    "{} {} {} {} {} {}",
                    c.name, c.company, c.email, c.role, c.website, c.next_step
                ))
            })
            .collect();
        found.sort_by_key(|c| !c.name.to_lowercase().starts_with(q));
        found
            .into_iter()
            .take(6)
            .map(|c| PalItem {
                glyph: Glyph::Icon(&icons::USER),
                text: if c.company.is_empty() {
                    c.name.clone()
                } else {
                    format!("{}, {}", c.name, c.company)
                },
                number: String::new(),
                draft: false,
                keys: "",
                act: Act::Crm(crm::CrmAct::Open(RecordId::new(CrmKind::Contact, &*c.id))),
            })
            .collect()
    }

    pub(super) fn contact(&mut self, act: ContactAct) {
        match act {
            ContactAct::ProjectMenu => {
                let mut items = vec![MenuItem {
                    glyph: Glyph::Icon(&icons::USERS),
                    text: t!("actions.add_contact").into(),
                    on: false,
                    act: Act::Contact(ContactAct::Start),
                }];
                if !self.has_crm() {
                    items.clear();
                }
                if let Some(id) = &self.proj {
                    let on = actions::On::Project(self.db.lasting_project(id));
                    items.extend(self.action_items(&on, 2));
                }
                self.menu(About::Nothing, "", "project-menu", items);
            }
            ContactAct::Start => {
                self.contact(ContactAct::Tab(true));
                self.crm(crm::CrmAct::New(CrmKind::Contact));
            }
            ContactAct::Tab(on) => {
                self.commit_inspector();
                self.contacts.on = on;
                self.open = None;
                self.crm_went();
                if !on {
                    self.cur = self.first();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> [String; 4] {
        let l = read_line(text);
        assert_eq!(l.rest, Vec::<String>::new(), "{text}");
        [l.name, l.company, l.email, l.phone]
    }

    #[test]
    fn one_line_fills_the_fields() {
        let anna = ["Anna Berg", "Example GmbH", "anna@example.com", ""].map(String::from);
        for text in [
            "Anna Berg, anna@example.com, Example GmbH",
            "Example GmbH; Anna Berg; anna@example.com",
            "Anna Berg <anna@example.com>, Example GmbH",
            "Anna Berg anna@example.com, Example GmbH",
            "  Anna Berg\tExample GmbH\tmailto:anna@example.com ",
        ] {
            assert_eq!(line(text), anna, "{text}");
        }
        for (text, want) in [
            ("Anna", ["Anna", "", "", ""]),
            (
                "Anna Berg, Example, anna@example.com",
                ["Anna Berg", "Example", "anna@example.com", ""],
            ),
            (
                "Example, Anna Berg, anna@example.com",
                ["Anna Berg", "Example", "anna@example.com", ""],
            ),
            (
                "Anna Berg 030 123456, Example & Co",
                ["Anna Berg", "Example & Co", "", "030 123456"],
            ),
            (
                "Anna, +49 30 123456 ext 9",
                ["Anna", "", "", "+49 30 123456 ext 9"],
            ),
            (
                "Anna, Acme GmbH, Tel. 555-0100 x42",
                ["Anna", "Acme GmbH", "", "555-0100 x42"],
            ),
            (
                "Anna, +49 (0)30 123456-78",
                ["Anna", "", "", "+49 (0)30 123456-78"],
            ),
            ("Example GmbH", ["Example GmbH", "", "", ""]),
            ("Jo Ray, Example, Inc.", ["Jo Ray", "Example, Inc.", "", ""]),
            (
                "Anna Berg, +49 30 123456, Example AG",
                ["Anna Berg", "Example AG", "", "+49 30 123456"],
            ),
            (
                "anna.berg@example.com",
                ["Anna Berg", "", "anna.berg@example.com", ""],
            ),
            ("+49 30 123456", ["+49 30 123456", "", "", ""]),
            (" , ;", ["", "", "", ""]),
        ] {
            assert_eq!(line(text), want.map(String::from), "{text}");
        }
        let l = read_line("Anna Berg, Head of Sales, Example GmbH, met at the fair");
        assert_eq!(
            (l.name.as_str(), l.company.as_str()),
            ("Anna Berg", "Example GmbH")
        );
        assert_eq!(
            l.rest,
            ["Head of Sales", "met at the fair"],
            "nothing gets lost"
        );
    }

    #[test]
    fn what_is_not_clear_goes_into_the_note() {
        for (text, rest) in [
            ("Anna, Example", "Example"),
            ("Anna, Head of Sales", "Head of Sales"),
            ("Anna, one@example.com, two@example.org", "two@example.org"),
            ("Anna, +49 30 123456, +49 170 1234567", "+49 170 1234567"),
            ("Anna, 2026-12-27", "2026-12-27"),
            ("Anna, 27.12.2026", "27.12.2026"),
            ("Anna, 101150", "101150"),
            ("Anna, Order 1234-5678", "Order 1234-5678"),
            ("Anna, Fax +49 30 123456", "Fax +49 30 123456"),
            ("Anna, name@localhost", "name@localhost"),
            ("Anna, sat se down", "sat se down"),
        ] {
            let l = read_line(text);
            assert_eq!((&*l.name, &*l.company), ("Anna", ""), "{text}");
            assert_eq!(l.rest, [rest], "{text}");
        }
    }

    #[test]
    fn every_line_is_a_contact() {
        let l = read_lines("Anna\ta@example.com\r\n\n  \nBen Ray\tb@example.com\n");
        let all: Vec<_> = l.iter().map(|l| (&*l.name, &*l.email)).collect();
        assert_eq!(
            all,
            [("Anna", "a@example.com"), ("Ben Ray", "b@example.com")]
        );
    }

    #[test]
    fn a_step_ends_with_its_day() {
        // A Sunday.
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        for (text, what, day) in [
            ("Send the offer", "Send the offer", None),
            (
                "Send the offer on Friday",
                "Send the offer",
                Some("2027-01-01"),
            ),
            (
                "Send the offer tomorrow",
                "Send the offer",
                Some("2026-12-28"),
            ),
            ("Call back in 3 days", "Call back", Some("2026-12-30")),
            ("Call back in 2 weeks", "Call back", Some("2027-01-10")),
            ("Call back next week", "Call back", Some("2026-12-28")),
            ("Call back by Jan 8", "Call back", Some("2027-01-08")),
            ("Call back 8 January", "Call back", Some("2027-01-08")),
            (
                "Angebot schicken bis 8.1.",
                "Angebot schicken",
                Some("2027-01-08"),
            ),
            ("Anrufen am Montag", "Anrufen", Some("2026-12-28")),
            ("Demo, 2027-02-01", "Demo", Some("2027-02-01")),
            ("Call Sunday", "Call", Some("2027-01-03")),
            // Not days.
            ("Friday", "Friday", None),
            ("Ship version 2.1", "Ship version 2.1", None),
            ("Meet in room 12", "Meet in room 12", None),
            ("Call back Feb 31", "Call back Feb 31", None),
        ] {
            let (w, d) = read_step(text, today);
            assert_eq!(
                (w.as_str(), d.map(|d| d.to_string()).as_deref()),
                (what, day),
                "{text}"
            );
        }
    }
}
