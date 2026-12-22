//! A project's contacts over `/api/v1/crm/*` (packages/core/src/crm.ts), as the web reads and
//! writes them (`apps/web/src/crm/api.ts`): who they are, their stage, what comes next and what
//! happened with them.

use crate::i18n::messages;
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    #[default]
    Lead,
    Contacted,
    Meeting,
    Proposal,
    Won,
    Lost,
    #[serde(other)]
    Unknown,
}

impl Stage {
    pub const ALL: [Self; 6] = [Self::Lead, Self::Contacted, Self::Meeting, Self::Proposal, Self::Won, Self::Lost];

    pub fn label(self) -> &'static str {
        match self {
            Self::Lead => messages::desktop_crm_stage_lead(),
            Self::Contacted => messages::desktop_crm_stage_contacted(),
            Self::Meeting => messages::desktop_crm_stage_meeting(),
            Self::Proposal => messages::desktop_crm_stage_proposal(),
            Self::Won => messages::desktop_crm_stage_won(),
            Self::Lost => messages::desktop_crm_stage_lost(),
            Self::Unknown => messages::desktop_api_unknown(),
        }
    }

    pub fn closed(self) -> bool {
        matches!(self, Self::Won | Self::Lost)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Meeting,
    Call,
    Email,
    #[serde(other)]
    Note,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Meeting, Self::Call, Self::Email, Self::Note];

    pub fn label(self) -> &'static str {
        match self {
            Self::Meeting => messages::desktop_crm_kind_meeting(),
            Self::Call => messages::desktop_crm_kind_call(),
            Self::Email => messages::desktop_crm_kind_email(),
            Self::Note => messages::desktop_crm_kind_note(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Person {
    pub handle: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub company: Option<String>,
    pub role: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    #[serde(default)]
    pub stage: Stage,
    pub value_cents: Option<i64>,
    pub next_step: Option<String>,
    /// `YYYY-MM-DD`.
    pub next_step_on: Option<String>,
    pub notes: Option<String>,
    pub archived_at: Option<String>,
    pub owner: Option<Person>,
    pub last_interaction_at: Option<String>,
    pub last_interaction_title: Option<String>,
    #[serde(default)]
    pub meeting_count: u32,
}

/// One meeting, call, mail or note in a contact's history.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Interaction {
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    pub title: String,
    pub summary: Option<String>,
    pub occurred_at: String,
    pub meeting_title: Option<String>,
    pub task_num: Option<u32>,
    pub author: Option<Person>,
}

/// A meeting of the project an entry can be linked to.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingRef {
    pub id: String,
    pub title: String,
    pub started_at: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Dossier {
    pub contact: Contact,
    #[serde(default)]
    pub interactions: Vec<Interaction>,
    #[serde(default)]
    pub meetings: Vec<MeetingRef>,
}

/// The changed fields of a contact; `Some(None)` clears one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_cents: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_step: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_step_on: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<Option<String>>,
}

impl ContactPatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Lays `newer` over this patch: one write instead of two.
    pub fn merge(&mut self, newer: Self) {
        macro_rules! take {
            ($($field:ident),*) => {$( if newer.$field.is_some() { self.$field = newer.$field; } )*};
        }
        take!(name, company, role, email, phone, stage, value_cents, next_step, next_step_on, notes);
    }

    /// The contact as it reads once the server took the patch.
    pub fn apply(&self, contact: &mut Contact) {
        macro_rules! set {
            ($($field:ident),*) => {$( if let Some(value) = &self.$field { contact.$field.clone_from(value); } )*};
        }
        set!(name, company, role, email, phone, stage, value_cents, next_step, next_step_on, notes);
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct NewContact {
    pub project: String,
    pub owner: String,
    #[serde(flatten)]
    pub fields: ContactPatch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowUp {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub contact_id: String,
    pub kind: Kind,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_follow_up_task: Option<FollowUp>,
}

/// The longest title the server takes for an entry and for a task made from it.
pub const TITLE_MAX: usize = 200;
/// A log entry's summary, as the server's schema caps it (`packages/core/src/crm.ts`).

impl LogEntry {
    /// The contact's next step as a task, due on its day. It is logged as a note, so the
    /// contact's history leads to the task; the stage stays. `None` without a next step.
    pub fn next_step(contact: &Contact) -> Option<Self> {
        let step = contact.next_step.as_deref().map(str::trim).filter(|step| !step.is_empty())?;
        let title = shorten(step, TITLE_MAX);
        Some(Self {
            contact_id: contact.id.clone(),
            kind: Kind::Note,
            // A next step may be longer than a title: the entry then keeps all of it.
            summary: (title != step).then(|| step.to_owned()),
            create_follow_up_task: Some(FollowUp { title: title.clone(), due_on: contact.next_step_on.clone() }),
            title,
            meeting_id: None,
        })
    }
}

/// `text` within `max` UTF-16 units (as the server counts), cut after a word.
fn shorten(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_owned();
    }
    let mut end = 0;
    let mut units = 1; // the ellipsis
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            break;
        }
        end = at + c.len_utf8();
    }
    let cut = text[..end].rfind(char::is_whitespace).filter(|at| *at > end / 2).unwrap_or(end);
    format!("{}…", text[..cut].trim_end())
}

#[derive(Clone, Debug)]
pub enum CrmEdit {
    Create(NewContact),
    Update { id: String, patch: ContactPatch },
    Archive { id: String, archived: bool },
    Log(LogEntry),
}

impl CrmEdit {
    /// The request's body. Kept apart from sending so tests see it exactly.
    pub fn body(&self) -> Value {
        match self {
            Self::Create(contact) => json!(contact),
            Self::Update { id, patch } => {
                let mut body = json!(patch);
                body["id"] = json!(id);
                body
            }
            Self::Archive { id, archived } => json!({ "id": id, "archived": archived }),
            Self::Log(entry) => json!(entry),
        }
    }
}

/// What the server holds after a write.
#[derive(Clone, Debug)]
pub enum Saved {
    Contact(Box<Contact>),
    Logged { task: Option<u32> },
}

/// Which typed day the server reads (`time.parse`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaySlot {
    New,
    Step,
    Due,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrmPage {
    Contacts { project: String, archived: bool },
    Contact(String),
    Day(DaySlot, String),
}

#[derive(Clone, Debug)]
pub enum CrmData {
    Contacts(Vec<Contact>),
    Contact(Box<Dossier>),
    Day(Option<String>),
}

#[derive(Deserialize)]
struct ContactList {
    contacts: Vec<Contact>,
}

#[derive(Deserialize)]
struct Logged {
    #[serde(default)]
    task: Option<LoggedTask>,
}

#[derive(Deserialize)]
struct LoggedTask {
    num: u32,
}

impl Http {
    pub(super) fn load_crm(&self, page: &CrmPage) -> Result<CrmData> {
        Ok(match page {
            CrmPage::Contacts { project, archived } => {
                let mut request = self.client.get(format!("{}/api/v1/crm/contacts", self.config.url)).query(&[("project", project)]);
                if *archived {
                    request = request.query(&[("includeArchived", "true")]);
                }
                CrmData::Contacts(self.reply::<ContactList>("crm.contacts", request)?.0.contacts)
            }
            CrmPage::Contact(id) => {
                let request = self.client.get(format!("{}/api/v1/crm/contact", self.config.url)).query(&[("id", id)]);
                CrmData::Contact(Box::new(self.reply("crm.contact", request)?.0))
            }
            CrmPage::Day(_, text) => {
                let parsed: DateWords = self.call("time.parse", json!({ "text": text, "locale": crate::i18n::lang().code() }))?;
                CrmData::Day(parsed.found.and_then(|found| found.date))
            }
        })
    }

    pub(super) fn edit_crm(&self, edit: CrmEdit) -> Result<Outcome> {
        let (name, request) = match &edit {
            CrmEdit::Create(_) => ("crm.contacts", self.client.post(format!("{}/api/v1/crm/contacts", self.config.url))),
            CrmEdit::Update { .. } => ("crm.contact-update", self.client.post(format!("{}/api/v1/crm/contact-update", self.config.url))),
            CrmEdit::Archive { .. } => ("crm.contact-archive", self.client.post(format!("{}/api/v1/crm/contact-archive", self.config.url))),
            CrmEdit::Log(_) => ("crm.interaction", self.client.post(format!("{}/api/v1/crm/interaction", self.config.url))),
        };
        let request = request.json(&edit.body());
        let saved = if matches!(edit, CrmEdit::Log(_)) {
            Saved::Logged { task: self.reply::<Logged>(name, request)?.0.task.map(|task| task.num) }
        } else {
            Saved::Contact(Box::new(self.reply(name, request)?.0))
        };
        Ok(Outcome { crm: Some(saved), ..Outcome::default() })
    }
}

/// Euros as typed ("24.500", "1.200,50", "1200.5", "3k") to cents, as the web's `parseEuros`:
/// empty is `Ok(None)`, anything unreadable is `Err`.
pub fn parse_euros(text: &str) -> std::result::Result<Option<i64>, ()> {
    let raw: String = text.chars().filter(|c| !c.is_whitespace() && *c != '€').collect::<String>().to_lowercase();
    if raw.is_empty() {
        return Ok(None);
    }
    let (digits, factor) = raw.strip_suffix('k').map_or((raw.as_str(), 100), |digits| (digits, 100_000));
    let digits = match (digits.rfind(','), digits.rfind('.')) {
        (Some(comma), Some(dot)) if comma > dot => digits.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => digits.replace(',', ""),
        (Some(comma), None) if digits.len() - comma == 4 && digits.matches(',').count() == 1 => digits.replace(',', ""),
        (Some(_), None) => digits.replace(',', "."),
        (None, Some(_)) => {
            let mut groups = digits.split('.');
            let first = groups.next().unwrap_or_default();
            if (1..=3).contains(&first.len()) && groups.all(|group| group.len() == 3) { digits.replace('.', "") } else { digits.to_owned() }
        }
        (None, None) => digits.to_owned(),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits.as_str(), "0"));
    let plain = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !plain(whole) || !plain(fraction) || fraction.len() > 2 {
        return Err(());
    }
    let hundredths = format!("{whole}{fraction:0<2}").parse::<i64>().map_err(|_| ())?;
    hundredths.checked_mul(factor / 100).filter(|cents| *cents <= i64::from(i32::MAX)).map(Some).ok_or(())
}

/// A day as people type it, for `today`: the common words and dates in both languages, read as
/// the web's `parseNaturalDate` reads them. The server knows many more (`time.parse`), but only
/// answers where the Zeit area is on, and contacts exist without it.
pub fn read_day(text: &str, today: chrono::NaiveDate) -> Option<chrono::NaiveDate> {
    use chrono::{Datelike, Days, Months, NaiveDate};
    // i18n-ignore: words a person may type, in either language
    const DAYS: [[&str; 4]; 7] = [
        ["montag", "mo", "monday", "mon"], ["dienstag", "di", "tuesday", "tue"], ["mittwoch", "mi", "wednesday", "wed"],
        ["donnerstag", "do", "thursday", "thu"], ["freitag", "fr", "friday", "fri"], ["samstag", "sa", "saturday", "sat"],
        ["sonntag", "so", "sunday", "sun"],
    ];
    const NUMBERS: [&[&str]; 6] = [&["einem", "einer", "a", "one"], &["zwei", "two"], &["drei", "three"], &["vier", "four"], &["fünf", "five"], &["sechs", "six"]]; // i18n-ignore: number words
    let text = text.trim().to_lowercase();
    if let Ok(day) = NaiveDate::parse_from_str(&text, "%Y-%m-%d") {
        return Some(day);
    }
    let weekday = u64::from(today.weekday().num_days_from_monday());
    let mut words: Vec<&str> = text.split_whitespace().collect();
    if words.len() > 1 && matches!(words[0], "am" | "on") {
        words.remove(0);
    }
    match words[..] {
        ["heute" | "today"] => return Some(today),
        ["morgen" | "tomorrow"] => return Some(today + Days::new(1)),
        ["übermorgen"] => return Some(today + Days::new(2)), // i18n-ignore: a word a person may type
        ["nächste" | "next", "woche" | "week"] => return Some(today + Days::new(7 - weekday)), // i18n-ignore: words a person may type
        ["in", count, unit] => {
            let count = count.parse::<u32>().ok().or_else(|| NUMBERS.iter().position(|names| names.contains(&count)).map(|n| n as u32 + 1))?;
            return match unit {
                "tag" | "tagen" | "day" | "days" => today.checked_add_days(Days::new(count.into())),
                "woche" | "wochen" | "week" | "weeks" => today.checked_add_days(Days::new(u64::from(count) * 7)),
                "monat" | "monaten" | "month" | "months" => today.checked_add_months(Months::new(count)),
                _ => None,
            };
        }
        _ => {}
    }
    if words.len() == 2 && matches!(words[0], "nächsten" | "nächster" | "kommenden" | "next") { // i18n-ignore: words a person may type
        words.remove(0);
    }
    let [word] = words[..] else { return None };
    if let Some(day) = DAYS.iter().position(|names| names.contains(&word.trim_end_matches('.'))) {
        // The next one, a week from today when today is that day.
        let ahead = (day as u64 + 7 - weekday) % 7;
        return Some(today + Days::new(if ahead == 0 { 7 } else { ahead }));
    }
    // "24.12." and "24.12.2026"; without a year the coming one, unless it is only just past.
    let mut parts = word.splitn(3, '.');
    let (day, month, year) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?);
    if year.is_empty() {
        let this = NaiveDate::from_ymd_opt(today.year(), month, day);
        return this.filter(|date| *date + Days::new(60) >= today).or_else(|| NaiveDate::from_ymd_opt(today.year() + 1, month, day));
    }
    let short = year.len() == 2;
    let year: i32 = year.parse().ok().filter(|_| short || year.len() == 4)?;
    NaiveDate::from_ymd_opt(if short { 2000 + year } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_servers_list_and_dossier() {
        let list: ContactList = serde_json::from_value(json!({
            "contacts": [{
                "id": "c1", "projectId": "p1", "name": "Marlene Voss", "company": "Bühne Flimmerhut", "role": null,
                "email": null, "phone": null, "stage": "proposal", "valueCents": 1850000, "nextStep": "Nachfassen",
                "nextStepOn": "2027-01-15", "ownerId": null, "notes": null, "createdAt": "2026-12-01T09:00:00.000Z",
                "updatedAt": "2026-12-02T09:00:00.000Z", "archivedAt": null, "owner": null,
                "project": { "slug": "farnquadrat", "name": "Farnquadrat", "color": null },
                "interactionCount": 2, "meetingCount": 1, "lastInteractionAt": null, "lastInteractionTitle": null,
            }, { "id": "c2", "name": "Paul", "stage": "a-later-stage", "owner": { "handle": "toni", "name": "Toni" } }],
            "pipeline": { "byStage": { "lead": 0 }, "totalValueCents": 1850000, "openCount": 1, "meetingCount": 1 },
        })).unwrap();
        let [first, second] = &list.contacts[..] else { panic!("two contacts") };
        assert_eq!((first.stage, first.value_cents, first.next_step_on.as_deref()), (Stage::Proposal, Some(1_850_000), Some("2027-01-15")));
        assert_eq!(second.stage, Stage::Unknown, "a stage this build does not know keeps the list readable");
        assert_eq!(second.owner.as_ref().and_then(|o| o.handle.as_deref()), Some("toni"));

        let dossier: Dossier = serde_json::from_value(json!({
            "contact": { "id": "c1", "name": "Marlene Voss", "stage": "won" },
            "interactions": [{
                "id": "i1", "contactId": "c1", "kind": "call", "title": "Rückruf", "summary": null,
                "occurredAt": "2026-12-02T09:00:00.000Z", "meetingId": null, "meetingTitle": null,
                "taskId": "t1", "taskNum": 61, "author": { "handle": "toni", "name": "Toni", "kind": "human" },
            }],
            "meetings": [{ "id": "m1", "title": "Weekly", "startedAt": null, "endedAt": null, "provider": "google" }],
        })).unwrap();
        assert_eq!((dossier.interactions[0].kind, dossier.interactions[0].task_num), (Kind::Call, Some(61)));
        assert_eq!(dossier.meetings[0].title, "Weekly");

        let logged: Logged = serde_json::from_value(json!({ "interaction": { "id": "i1" }, "task": { "id": "t", "num": 61, "title": "x" } })).unwrap();
        assert_eq!(logged.task.map(|t| t.num), Some(61));
        assert!(serde_json::from_value::<Logged>(json!({ "interaction": { "id": "i1" } })).unwrap().task.is_none());
    }

    #[test]
    fn a_change_sends_only_its_fields_and_null_for_a_cleared_one() {
        let mut patch = ContactPatch { stage: Some(Stage::Won), next_step: Some(None), ..ContactPatch::default() };
        patch.merge(ContactPatch { value_cents: Some(Some(420_000)), stage: Some(Stage::Lost), ..ContactPatch::default() });
        assert_eq!(
            CrmEdit::Update { id: "c1".into(), patch: patch.clone() }.body(),
            json!({ "id": "c1", "stage": "lost", "nextStep": null, "valueCents": 420_000 })
        );
        let mut contact = Contact { next_step: Some("alt".into()), company: Some("bleibt".into()), ..Contact::default() };
        patch.apply(&mut contact);
        assert_eq!((contact.stage, contact.next_step, contact.company.as_deref()), (Stage::Lost, None, Some("bleibt")));

        assert_eq!(
            CrmEdit::Create(NewContact {
                project: "farnquadrat".into(),
                owner: "toni".into(),
                fields: ContactPatch { name: Some("Paul".into()), stage: Some(Stage::Lead), ..ContactPatch::default() },
            }).body(),
            json!({ "project": "farnquadrat", "owner": "toni", "name": "Paul", "stage": "lead" })
        );
        assert_eq!(CrmEdit::Archive { id: "c1".into(), archived: true }.body(), json!({ "id": "c1", "archived": true }));
    }

    #[test]
    fn the_next_step_becomes_a_task_due_on_its_day() {
        let mut contact = Contact { id: "c1".into(), next_step: Some("Angebot schicken".into()), next_step_on: Some("2027-01-15".into()), ..Contact::default() };
        assert_eq!(
            CrmEdit::Log(LogEntry::next_step(&contact).unwrap()).body(),
            json!({
                "contactId": "c1", "kind": "note", "title": "Angebot schicken",
                "createFollowUpTask": { "title": "Angebot schicken", "dueOn": "2027-01-15" },
            })
        );
        // The server takes 300 units for a step but 200 for a title.
        let long = "Lange Schritte brauchen Platz 🎭 ".repeat(9);
        contact.next_step = Some(long.trim().to_owned());
        contact.next_step_on = None;
        let entry = LogEntry::next_step(&contact).unwrap();
        assert!(entry.title.encode_utf16().count() <= TITLE_MAX && entry.title.ends_with('…'), "{}", entry.title);
        assert_eq!(entry.summary.as_deref(), Some(long.trim()));
        contact.next_step = Some("  ".into());
        assert!(LogEntry::next_step(&contact).is_none());
    }

    #[test]
    fn euros_read_as_on_the_web() {
        for (text, cents) in [
            ("24.500", 2_450_000), ("24,500", 2_450_000), ("1.200,50", 120_050), ("1,200.50", 120_050), ("1200.5", 120_050),
            ("3k", 300_000), ("2,5k", 250_000), ("24.500 €", 2_450_000), ("0", 0), ("1.234.567", 123_456_700),
        ] {
            assert_eq!(parse_euros(text), Ok(Some(cents)), "{text}");
        }
        assert_eq!(parse_euros("  "), Ok(None));
        for text in ["viel", "1.2.3", "-5", "12,345,6", "99999999999", "1e5", "."] {
            assert_eq!(parse_euros(text), Err(()), "{text}");
        }
    }

    #[test]
    fn days_read_as_on_the_web() {
        // Each line is what `parseNaturalDate` answers on Tuesday, 22 December 2026.
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        for (text, day) in [
            ("heute", "2026-12-22"), ("Morgen", "2026-12-23"), ("übermorgen", "2026-12-24"), ("tomorrow", "2026-12-23"),
            ("Dienstag", "2026-12-29"), ("Di", "2026-12-29"), ("Mo.", "2026-12-28"), ("am Freitag", "2026-12-25"),
            ("nächsten Dienstag", "2026-12-29"), ("next Friday", "2026-12-25"), ("sun", "2026-12-27"),
            ("nächste Woche", "2026-12-28"), ("next week", "2026-12-28"), ("in einer Woche", "2026-12-29"), ("in a week", "2026-12-29"),
            ("in 3 Tagen", "2026-12-25"), ("in zwei Wochen", "2027-01-05"), ("in einem Monat", "2027-01-22"),
            ("24.12.", "2026-12-24"), ("21.12.", "2026-12-21"), ("1.11.", "2026-11-01"), ("1.10.", "2027-10-01"), ("1.3.", "2027-03-01"),
            ("1.3.2027", "2027-03-01"), ("24.12.26", "2026-12-24"), ("am 24.12.", "2026-12-24"), ("2030-01-15", "2030-01-15"),
        ] {
            assert_eq!(read_day(text, today).map(|d| d.to_string()).as_deref(), Some(day), "{text}");
        }
        for text in ["", "irgendwann", "31.2.", "24.12", "12/24", "in vielen Tagen", "1.3.999"] {
            assert_eq!(read_day(text, today), None, "{text}");
        }
    }
}
