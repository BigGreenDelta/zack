//! The contacts of a project, which are the list of customers with only its own, and what a typed
//! line says about somebody.
use super::*;
use chrono::{DateTime, Local, NaiveDate, Utc};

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
                let mut items = vec![MenuItem::new(
                    &icons::USERS,
                    t!("actions.add_contact"),
                    Act::Contact(ContactAct::Start),
                )];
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
