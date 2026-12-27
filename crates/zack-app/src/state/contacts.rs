//! Contacts of the open project: what is typed there, and every action on them.
use super::*;
use chrono::{Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone, Weekday};

#[derive(Clone, Debug)]
pub enum ContactAct {
    /// The project's own menu, as long as it has no contact.
    ProjectMenu,
    /// Go to the contacts of the open project and start typing.
    Start,
    Tab(bool),
    Board(bool),
    Fold(Stage),
    Add,
    Open(String),
    Close,
    StageMenu(String),
    ToStage(String, Stage),
    OwnerMenu(String),
    ToOwner(String, String),
    MoreMenu(String),
    Private(String, bool),
    Archive(String),
    /// The typed next step becomes an issue.
    SaveStep,
    Meeting(bool),
    DayMenu,
    Day(u32),
    SaveNote,
}

/// View state and typed text. Lives as long as the window.
#[derive(Clone, Debug)]
pub struct Contacts {
    /// The project shows its contacts instead of its issues.
    pub on: bool,
    pub board: bool,
    pub fold: HashSet<Stage>,
    pub open: Option<String>,
    pub cur: String,
    pub drop_on: Option<Stage>,
    pub add: TextEdit,
    pub name: TextEdit,
    pub company: TextEdit,
    pub email: TextEdit,
    pub phone: TextEdit,
    pub step: TextEdit,
    pub note: TextEdit,
    pub meeting: bool,
    pub with: TextEdit,
    /// Days since the meeting.
    pub day: u32,
    /// The field to put the caret in after the current action.
    pub focus: Option<&'static str>,
}
impl Default for Contacts {
    fn default() -> Self {
        Self {
            on: false,
            board: false,
            fold: HashSet::from([Stage::Lost]),
            open: None,
            cur: String::new(),
            drop_on: None,
            add: TextEdit::default(),
            name: TextEdit::default(),
            company: TextEdit::default(),
            email: TextEdit::default(),
            phone: TextEdit::default(),
            step: TextEdit::default(),
            note: TextEdit::default(),
            meeting: false,
            with: TextEdit::default(),
            day: 0,
            focus: None,
        }
    }
}
impl Contacts {
    pub fn leave(&mut self) {
        self.on = false;
        self.open = None;
    }
    fn typed(&self) -> [String; 4] {
        [&self.name, &self.company, &self.email, &self.phone].map(|e| e.text.trim().to_string())
    }
    fn load(&mut self, c: &Contact) {
        self.name = TextEdit::new(c.name.clone());
        self.company = TextEdit::new(c.company.clone());
        self.email = TextEdit::new(c.email.clone());
        self.phone = TextEdit::new(c.phone.clone());
    }
}

fn fields(c: &Contact) -> [&str; 4] {
    [&c.name, &c.company, &c.email, &c.phone]
}
const WIRE: [&str; 4] = ["name", "company", "email", "phone"];
/// What the server takes, in characters.
const MOST: [usize; 4] = [180, 160, 254, 60];

/// What one typed or pasted line says about a contact.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    pub name: String,
    pub company: String,
    pub email: String,
    pub phone: String,
    /// What fits no field. Nothing that was typed gets lost.
    pub rest: Vec<String>,
}

fn is_email(w: &str) -> bool {
    w.split_once('@')
        .is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.ends_with('.'))
}
fn is_phone(p: &str) -> bool {
    p.chars().filter(char::is_ascii_digit).count() >= 6
        && p.chars()
            .all(|c| c.is_ascii_digit() || " +-/().".contains(c))
}
fn is_company(p: &str) -> bool {
    const FORMS: [&str; 22] = [
        "gmbh", "mbh", "ag", "kg", "ug", "ohg", "gbr", "ev", "eg", "kgaa", "se", "inc", "llc",
        "ltd", "corp", "co", "plc", "sa", "srl", "bv", "oy", "ab",
    ];
    p.split(|c: char| c.is_whitespace() || c == ',')
        .skip(1)
        .map(|w| w.to_lowercase().replace('.', ""))
        .any(|w| FORMS.contains(&w.as_str()))
}

/// Reads "Anna Berg, anna@example.com, Example GmbH" by rules alone.
pub fn read_line(text: &str) -> Line {
    let mut out = Line::default();
    let mut words: Vec<String> = vec![];
    for part in text.split([',', ';', '|', '\t', '\n', '<', '>']) {
        // An address may stand among other words.
        let mut left = vec![];
        for w in part.split_whitespace() {
            let mail = w
                .trim_start_matches("mailto:")
                .trim_matches(['(', ')', '"']);
            if out.email.is_empty() && is_email(mail) {
                out.email = mail.into();
            } else {
                left.push(w);
            }
        }
        let part = left.join(" ");
        let bare = part
            .trim_start_matches("Tel.")
            .trim_start_matches("Tel:")
            .trim_start_matches("Phone:")
            .trim();
        if out.phone.is_empty() && is_phone(bare) {
            out.phone = bare.into();
        } else if !part.is_empty() {
            words.push(part);
        }
    }
    // "Example, Inc." is one name.
    if let Some(n) = (1..words.len())
        .find(|n| is_company(&format!("x {}", words[*n])) && !words[*n].contains(' '))
    {
        let form = words.remove(n);
        words[n - 1] = format!("{}, {form}", words[n - 1]);
    }
    let firm = words.iter().position(|w| is_company(w));
    match firm {
        // A company alone is the contact itself.
        Some(n) if words.len() > 1 => out.company = words.remove(n),
        _ if words.len() > 1 => out.company = words.remove(1),
        _ => {}
    }
    if !words.is_empty() {
        out.name = words.remove(0);
    }
    out.rest = words;
    if out.name.is_empty() {
        out.name = match out.email.split_once('@') {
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
            None => std::mem::take(&mut out.phone),
        };
    }
    out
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
fn brief(name: &str) -> String {
    match first(name, 32) {
        s if s == name => s,
        s => format!("{}…", s.trim_end()),
    }
}
/// What stands in front of a next step in every list of issues.
fn prefix(c: &Contact) -> String {
    format!("{}: ", first(&c.name, 60).trim_end())
}
/// The step without the name, which stands beside it already.
pub fn step_title<'a>(c: &Contact, title: &'a str) -> &'a str {
    title.strip_prefix(&prefix(c)).unwrap_or(title)
}

impl State {
    pub fn on_contacts(&self) -> bool {
        self.screen == Screen::Projects && self.proj.is_some() && self.contacts.on
    }
    /// The demo stands still on its own day.
    pub fn today(&self) -> NaiveDate {
        if self.live.is_some() {
            return Local::now().date_naive();
        }
        NaiveDate::from_ymd_opt(2026, 12, 27).unwrap_or_default()
    }
    /// Contacts of the open project by stage, the nearest next step first: where each one stands in
    /// the workspace, and where the issue of its next step does, unless that is done.
    pub fn stage_rows(&self) -> [Vec<(usize, Option<usize>)>; 5] {
        let project = self.proj.as_deref().unwrap_or_default();
        let ahead: HashMap<&str, usize> = self
            .db
            .issues
            .iter()
            .enumerate()
            .filter(|(_, i)| i.st != St::Done)
            .map(|(n, i)| (i.id.as_str(), n))
            .collect();
        let mut lists: [Vec<_>; 5] = Default::default();
        let all = self.db.contacts.iter().enumerate();
        for (n, c) in all.filter(|(_, c)| c.project == project) {
            let next = ahead.get(c.next.as_str()).copied();
            let due = next.and_then(|i| self.db.issues[i].due.as_ref());
            let day = due.map_or(i32::MAX, |d| d.day);
            lists[c.stage as usize].push(((day, c.name.to_lowercase(), &c.id), (n, next)));
        }
        lists.map(|mut l| {
            l.sort();
            l.into_iter().map(|x| x.1).collect()
        })
    }
    pub fn stage_lists(&self) -> [Vec<&Contact>; 5] {
        let of = |l: Vec<(usize, _)>| l.into_iter().map(|(n, _)| &self.db.contacts[n]).collect();
        self.stage_rows().map(of)
    }
    /// Contact IDs in the order they are drawn, folded groups left out.
    pub fn contact_order(&self) -> Vec<String> {
        let c = &self.contacts;
        let lists = self.stage_lists();
        Stage::ALL
            .into_iter()
            .zip(lists)
            .filter(|(s, _)| !c.fold.contains(s) || (c.board && *s != Stage::Lost))
            .flat_map(|(_, l)| l.into_iter().map(|c| c.id.clone()))
            .collect()
    }
    /// Contacts that match, the ones called `q` first.
    pub(super) fn contact_results(&self, q: &str, hit: &dyn Fn(&str) -> bool) -> Vec<PalItem> {
        let mut found: Vec<&Contact> = self
            .db
            .contacts
            .iter()
            .filter(|c| hit(&format!("{} {} {}", c.name, c.company, c.email)))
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
                act: Act::Contact(ContactAct::Open(c.id.clone())),
            })
            .collect()
    }

    // ── Typed text ─────────────────────────────────────────────────────────

    /// Write the fields of the open contact back once the person leaves them.
    pub(super) fn commit_contact(&mut self) {
        let open = self.contacts.open.clone();
        let Some(c) = open.and_then(|id| self.db.contact(&id)).cloned() else {
            return;
        };
        let mut typed = self.contacts.typed();
        // A contact without a name cannot be found again.
        if typed[0].is_empty() {
            typed[0] = c.name.clone();
        }
        for (t, most) in typed.iter_mut().zip(MOST) {
            *t = first(t, most);
        }
        let mut patch = json!({});
        for ((key, old), new) in WIRE.iter().zip(fields(&c)).zip(&typed) {
            if old != new {
                patch[*key] = if new.is_empty() {
                    Value::Null
                } else {
                    json!(new)
                };
            }
        }
        if patch.as_object().is_none_or(|p| p.is_empty()) {
            return;
        }
        let [name, company, email, phone] = typed;
        self.save_contact(&c, format!("{} edited", brief(&name)), patch, move |c| {
            (c.name, c.company, c.email, c.phone) = (name, company, email, phone);
        });
    }
    /// The open contact and its fields, if somebody is in the middle of typing.
    pub(super) fn typed_contact(&self) -> Option<(String, Contacts)> {
        let c = self.db.contact(self.contacts.open.as_ref()?)?;
        (self.contacts.typed() != fields(c).map(str::trim))
            .then(|| (c.id.clone(), self.contacts.clone()))
    }
    pub(super) fn keep_contact(&mut self, typed: Option<(String, Contacts)>) {
        if let Some((id, typed)) = typed
            && self.contacts.open == Some(id)
        {
            self.contacts = typed;
        }
    }
    /// Drop references to contacts that no longer exist.
    pub(super) fn repair_contacts(&mut self) {
        match self.contacts.open.as_ref().map(|id| self.db.contact(id)) {
            Some(Some(c)) => {
                let c = c.clone();
                self.contacts.load(&c);
            }
            _ => self.contacts.open = None,
        }
        if self.on_contacts() && self.db.contact(&self.contacts.cur).is_none() {
            self.contacts.cur = self.contact_order().into_iter().next().unwrap_or_default();
        }
    }

    // ── Writing ────────────────────────────────────────────────────────────

    /// One change to one contact. Only the touched fields travel.
    fn save_contact(
        &mut self,
        c: &Contact,
        msg: String,
        patch: Value,
        f: impl FnOnce(&mut Contact),
    ) {
        self.change(msg, |db| {
            if let Some(c) = db.contact_mut(&c.id) {
                f(c);
            }
        });
        self.send_contact(c, patch);
    }
    fn send_contact(&mut self, c: &Contact, patch: Value) {
        // The ID is ours from the start, so a contact can be edited before the server has it.
        let known = c.remote.clone().unwrap_or(Remote {
            id: c.id.clone(),
            rev: "0".into(),
        });
        self.send("contact.save", Some(known), patch);
    }
    fn send_note(&mut self, contact: &str, n: &Note, at: Option<String>) {
        let mut input = json!({"id": uuid::Uuid::new_v4(), "expected": "0", "contact": contact, "text": n.text,
            "kind": if n.meeting { "meeting" } else { "note" }, "attendees": n.with, "archived": false});
        if let Some(at) = at {
            input["at"] = json!(at);
        }
        self.send("note.save", None, input);
    }

    fn add_contact(&mut self) {
        let Some(project) = self.proj.clone() else {
            return;
        };
        let line = read_line(&self.contacts.add.text);
        if line.name.is_empty() {
            return;
        }
        let parts = [&line.name, &line.company, &line.email, &line.phone];
        if let Some((_, what)) = parts
            .iter()
            .zip(["name", "company", "address", "phone number"])
            .zip(MOST)
            .find(|((text, _), most)| text.chars().count() > *most)
            .map(|(x, _)| x)
        {
            return self.say(format!("That {what} is too long"), ToastAct::None);
        }
        self.contacts.add.clear();
        self.contacts.focus = Some("contact-add");
        let mail = line.email.to_lowercase();
        let known =
            self.db.contacts.iter().find(|c| {
                c.project == project && !mail.is_empty() && c.email.to_lowercase() == mail
            });
        if let Some((id, name)) = known.map(|c| (c.id.clone(), c.name.clone())) {
            self.contact(ContactAct::Open(id));
            self.contacts.focus = None;
            return self.say(format!("{} is already here", brief(&name)), ToastAct::None);
        }
        let mut c = Contact {
            id: uuid::Uuid::new_v4().to_string(),
            project: project.clone(),
            name: line.name,
            company: line.company,
            email: line.email,
            phone: line.phone,
            stage: Stage::Lead,
            owner: self.db.me.clone(),
            next: String::new(),
            private: false,
            notes: vec![],
            up: String::new(),
            remote: None,
        };
        let note = (!line.rest.is_empty()).then(|| Note {
            meeting: false,
            at: self.day_label(self.today()),
            text: line.rest.join(", "),
            with: vec![],
            who: self.db.me.clone(),
        });
        if let Some(n) = &note {
            c.notes.push(n.clone());
            c.up = "now".into();
        }
        let mut input = json!({"project": self.project_id(&project), "stage": "lead", "scope": "workspace",
            "archived": false, "owner": self.person_id(&c.owner)});
        for (key, text) in WIRE.iter().zip(fields(&c)).filter(|x| !x.1.is_empty()) {
            input[*key] = json!(text);
        }
        self.contacts.cur = c.id.clone();
        let new = c.clone();
        self.change(format!("{} added", brief(&c.name)), |db| {
            db.contacts.push(new)
        });
        self.send_contact(&c, input);
        if let Some(n) = &note {
            self.send_note(&c.id, n, None);
        }
    }

    fn add_step(&mut self) {
        let open = self.contacts.open.clone();
        let Some(c) = open.and_then(|id| self.db.contact(&id)).cloned() else {
            return;
        };
        let (what, day) = read_step(&self.contacts.step.text, self.today());
        if what.is_empty() {
            return;
        }
        self.contacts.step.clear();
        let head = prefix(&c);
        let title = format!("{head}{what}");
        // A title holds 180 characters. The whole sentence is kept in the text.
        let body = (title.chars().count() > 180).then(|| what.clone());
        let title = first(&title, 180);
        let me = self.db.me.clone();
        let who = if c.private || c.owner.is_empty() {
            me
        } else {
            c.owner.clone()
        };
        self.seq += 1;
        let id = format!("Z-{}", self.seq);
        let issue = Issue {
            project: c.project.clone(),
            who: who.clone(),
            up: "now".into(),
            side: Side::Sales,
            desc: body.clone().unwrap_or_default(),
            due: day.map(|d| Due {
                label: self.day_label(d),
                day: self.db.timeline.today + (d - self.today()).num_days() as i32,
            }),
            ..Issue::new(&id, &title, Stored::Triage)
        };
        let remote = uuid::Uuid::new_v4();
        let mut input = json!({"title": title, "side": "sales", "project": self.project_id(&c.project),
            "assignee": self.person_id(&who), "scope": if c.private { "private" } else { "workspace" }});
        if let Some(b) = body {
            input["body"] = json!(b);
        }
        if let Some(d) = day {
            input["due_on"] = json!(d.to_string());
        }
        if let Some(o) = input.as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
        let on = c.id.clone();
        self.change(format!("{id} created"), |db| {
            db.issues.insert(0, issue);
            if let Some(c) = db.contact_mut(&on) {
                c.next = id;
            }
        });
        self.send(
            "issue.create",
            None,
            json!({"id": remote, "mode": "commit", "fields": input}),
        );
        self.send_contact(&c, json!({ "next": remote }));
    }

    fn add_note(&mut self) {
        let text = self.contacts.note.text.trim().to_string();
        let open = self.contacts.open.clone();
        let Some(c) = open.and_then(|id| self.db.contact(&id)).cloned() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if text.chars().count() > 20_000 {
            return self.say(
                "That is too long for one note. 20,000 characters fit.",
                ToastAct::None,
            );
        }
        let meeting = self.contacts.meeting;
        let ago = if meeting { self.contacts.day } else { 0 };
        let day = self.today() - Days::new(ago.into());
        let note = Note {
            meeting,
            at: self.day_label(day),
            text,
            with: self
                .contacts
                .with
                .text
                .split([',', ';'])
                .map(|p| first(p.trim(), 180))
                .filter(|p| meeting && !p.is_empty())
                .take(50)
                .collect(),
            who: self.db.me.clone(),
        };
        let at = (ago > 0).then(|| {
            let noon = day.and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_default());
            let at = Local.from_local_datetime(&noon).earliest();
            at.unwrap_or_else(Local::now).to_utc().to_rfc3339()
        });
        self.contacts.note.clear();
        self.contacts.with.clear();
        (self.contacts.meeting, self.contacts.day) = (false, 0);
        let (on, new) = (c.id.clone(), note.clone());
        self.change("", |db| {
            if let Some(c) = db.contact_mut(&on) {
                c.up = if ago == 0 {
                    "now".into()
                } else {
                    format!("{ago}d")
                };
                c.notes.insert(0, new);
            }
        });
        self.send_note(&c.id, &note, at);
    }
    fn day_label(&self, d: NaiveDate) -> String {
        d.format("%b %-d").to_string()
    }

    // ── Actions ────────────────────────────────────────────────────────────

    pub(super) fn contact(&mut self, act: ContactAct) {
        use ContactAct::*;
        let row = |glyph, text: &str, on, act| MenuItem {
            glyph,
            text: text.into(),
            on,
            act: Act::Contact(act),
        };
        match act {
            ProjectMenu => {
                let items = vec![row(Glyph::Icon(&icons::USERS), "Add contact", false, Start)];
                self.menu("", "project-menu", items);
            }
            Start => {
                self.contact(Tab(true));
                self.contacts.focus = Some("contact-add");
            }
            Tab(on) => {
                self.commit_inspector();
                self.contacts.on = on;
                self.contacts.open = None;
                self.open = None;
                self.sel.clear();
                self.repair_contacts();
                if !on {
                    self.cur = self.first();
                }
            }
            Board(b) => self.contacts.board = b,
            Fold(s) => {
                if !self.contacts.fold.remove(&s) {
                    self.contacts.fold.insert(s);
                }
            }
            Add => self.add_contact(),
            Open(id) => {
                let Some(c) = self.db.contact(&id).cloned() else {
                    return;
                };
                if self.proj.as_ref() != Some(&c.project) || self.screen != Screen::Projects {
                    self.apply(Act::OpenProject(c.project.clone()));
                }
                self.commit_inspector();
                // A half-typed note belongs to the contact it was typed for.
                if self.contacts.open.as_ref() != Some(&id) {
                    self.contacts.step.clear();
                    self.contacts.note.clear();
                    self.contacts.with.clear();
                    (self.contacts.meeting, self.contacts.day) = (false, 0);
                }
                let c = self.db.contact(&id).cloned().unwrap_or(c);
                self.contacts.load(&c);
                self.contacts.on = true;
                self.contacts.cur = id.clone();
                self.contacts.open = Some(id);
                self.open = None;
                self.ov = None;
                self.team = false;
            }
            Close => {
                self.commit_contact();
                self.contacts.open = None;
            }
            StageMenu(id) => {
                let Some(now) = self.db.contact(&id).map(|c| c.stage) else {
                    return;
                };
                let items = Stage::ALL
                    .map(|s| row(Glyph::Stage(s), s.name(), s == now, ToStage(id.clone(), s)))
                    .to_vec();
                self.menu("Stage", &self.contact_anchor(&id, "stage"), items);
            }
            ToStage(id, to) => {
                let Some(c) = self.db.contact(&id).filter(|c| c.stage != to).cloned() else {
                    return;
                };
                self.save_contact(
                    &c,
                    format!("{} moved to {}", brief(&c.name), to.name()),
                    json!({"stage": to.wire()}),
                    |c| c.stage = to,
                );
            }
            OwnerMenu(id) => {
                let Some(now) = self.db.contact(&id).map(|c| c.owner.clone()) else {
                    return;
                };
                let items = self
                    .db
                    .who
                    .iter()
                    .filter(|w| w.human)
                    .map(|w| {
                        let act = ToOwner(id.clone(), w.id.clone());
                        row(Glyph::Badge(w.id.clone()), &w.name, w.id == now, act)
                    })
                    .collect();
                self.menu("Owner", &self.contact_anchor(&id, "owner"), items);
            }
            ToOwner(id, who) => {
                let Some(c) = self.db.contact(&id).filter(|c| c.owner != who).cloned() else {
                    return;
                };
                let msg = format!("{} belongs to {}", brief(&c.name), self.db.name(&who));
                let patch = json!({"owner": self.person_id(&who)});
                self.save_contact(&c, msg, patch, |c| c.owner = who);
            }
            MoreMenu(id) => {
                let Some(private) = self.db.contact(&id).map(|c| c.private) else {
                    return;
                };
                let scope = if private {
                    "Share with everyone"
                } else {
                    "Make private"
                };
                let items = vec![
                    row(
                        Glyph::Icon(&icons::LOCK),
                        scope,
                        false,
                        Private(id.clone(), !private),
                    ),
                    row(
                        Glyph::Icon(&icons::X),
                        "Remove from project",
                        false,
                        Archive(id),
                    ),
                ];
                self.menu("", "contact-more", items);
            }
            Private(id, on) => {
                let Some(c) = self.db.contact(&id).cloned() else {
                    return;
                };
                let (msg, scope) = if on {
                    (format!("Only you see {}", brief(&c.name)), "private")
                } else {
                    (format!("Everyone sees {}", brief(&c.name)), "workspace")
                };
                self.save_contact(&c, msg, json!({ "scope": scope }), |c| c.private = on);
            }
            Archive(id) => {
                let Some(c) = self.db.contact(&id).cloned() else {
                    return;
                };
                self.commit_contact();
                self.contacts.open = None;
                self.change(format!("{} removed", brief(&c.name)), |db| {
                    db.contacts.retain(|x| x.id != id)
                });
                self.repair_contacts();
                self.send_contact(&c, json!({"archived": true}));
            }
            SaveStep => self.add_step(),
            Meeting(on) => {
                self.contacts.meeting = on;
                if on && self.contacts.with.text.is_empty() {
                    let them = self.contacts.open.as_ref().and_then(|c| self.db.contact(c));
                    let names = [
                        them.map(|c| c.name.replace(',', "")).unwrap_or_default(),
                        self.db.name(&self.db.me).to_string(),
                    ];
                    self.contacts.with = TextEdit::new(names.join(", "));
                }
                self.contacts.focus = Some("contact-note");
            }
            DayMenu => {
                let today = self.today();
                let items = (0..7)
                    .map(|n| {
                        let d = today - Days::new(n.into());
                        let name = match n {
                            0 => "Today".into(),
                            1 => "Yesterday".into(),
                            _ => d.format("%A").to_string(),
                        };
                        let act = Act::Contact(Day(n));
                        MenuItem {
                            glyph: Glyph::None,
                            text: name,
                            on: self.contacts.day == n,
                            act,
                        }
                    })
                    .collect();
                self.menu("When was it?", "contact-day", items);
            }
            Day(n) => self.contacts.day = n,
            SaveNote => self.add_note(),
        }
    }
    /// Where a menu for a contact hangs: on its chip in the drawer, otherwise on its row.
    fn contact_anchor(&self, id: &str, chip: &str) -> String {
        if self.contacts.open.is_some() {
            format!("contact-{chip}")
        } else {
            format!("contact-{id}")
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
            ("Anna Berg, Example", ["Anna Berg", "Example", "", ""]),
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
