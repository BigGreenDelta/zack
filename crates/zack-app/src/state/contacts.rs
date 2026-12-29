//! The contacts of a project, which are the list of customers with only its own, and what a typed
//! line says about a day.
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
pub(super) fn phone(p: &str) -> Option<&str> {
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
                self.crm(crm::CrmAct::Add);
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
