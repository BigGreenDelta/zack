//! What has to be done with customers, and working through it. A task is an issue about a customer or
//! with a kind like "call". The next step that stands in a contact is listed among them.
use super::crm::Field;
use super::*;
use crate::sync::No;
use chrono::{Datelike, NaiveDate};
use rune::KeyEvent;
use zack_proto::when;

#[derive(Clone, Debug)]
pub enum Do {
    /// The tasks of everybody, or only the own ones.
    Everybody(bool),
    By(By),
    /// Closes a block, or opens it, by its key.
    Fold(String),
    /// Reads the line that is being typed.
    Typed,
    /// Makes a task of that line.
    Add,
    /// The menu of customers that a name in the line can mean, and what is picked there.
    Whom,
    Pick(Option<RecordId>),
    /// Finishes a row, or opens it again.
    Finish(String),
    /// Moves a row by so many days.
    Later(String, i64),
    KindMenu(String),
    Kind(String, TaskKind),
    /// The row under the cursor.
    Open(String),
    /// The customer of that row, beside the list where there is room.
    Show(String),
    /// One task after the other.
    Work,
    /// Goes on to the next one: finished, or skipped.
    Next(bool),
    /// How a call ended. The same one again takes it back.
    Outcome(&'static str),
    /// Back to the list.
    Stop,
}
/// The dialogs of this module.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {}

/// The groups of the list, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum When {
    Overdue,
    Today,
    Tomorrow,
    /// The rest of this week, which ends on Sunday.
    Week,
    /// After that, and whatever has no day.
    Later,
    Done,
}
impl When {
    pub const ALL: [When; 6] = [
        When::Overdue,
        When::Today,
        When::Tomorrow,
        When::Week,
        When::Later,
        When::Done,
    ];
    pub fn name(self) -> &'static str {
        match self {
            When::Overdue => t!("lists.overdue"),
            When::Today => t!("contacts.today"),
            When::Tomorrow => t!("lists.tomorrow"),
            When::Week => t!("crm_day.this_week"),
            When::Later => t!("lists.later"),
            When::Done => t!("crm_day.done"),
        }
    }
    /// Where something open stands that is due on this day.
    pub fn of(day: Option<NaiveDate>, today: NaiveDate) -> Self {
        let Some(day) = day else {
            return When::Later;
        };
        let left = 6 - i64::from(today.weekday().num_days_from_monday());
        match (day - today).num_days() {
            ..0 => When::Overdue,
            0 => When::Today,
            1 => When::Tomorrow,
            n if n <= left => When::Week,
            _ => When::Later,
        }
    }
}

/// How the list is put together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Day,
    /// One block for each company.
    Customer,
    /// What has a day, by month, and then the open deals that nothing is planned for.
    Month,
}
/// What a block of the list is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    When(When),
    /// A company, or a person without one. `None`: tasks without a customer.
    Customer(Option<RecordId>),
    /// By its first day.
    Month(NaiveDate),
    /// The open deals that nothing is planned for.
    Deals,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub of: Of,
    pub lines: Vec<Line>,
}
impl Block {
    pub fn key(&self) -> String {
        match &self.of {
            Of::When(when) => format!("{when:?}"),
            Of::Customer(Some(r)) => format!("of-{}", r.id),
            Of::Customer(None) => "of-nobody".into(),
            Of::Month(day) => day.format("%Y-%m").to_string(),
            Of::Deals => "deals".into(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Task,
    /// The next step that stands in a contact.
    Step,
    /// A deal that nothing is planned for.
    Deal,
}
/// One line of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The key on screen. It outlives the number that an issue gets later.
    pub key: String,
    /// The lasting ID of the issue, or the ID of the contact or the deal.
    pub id: String,
    pub what: What,
    pub when: When,
    pub day: Option<NaiveDate>,
}

/// Which customer the line names.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Whom {
    #[default]
    Nobody,
    One(RecordId),
    /// Several have that name.
    Which(Vec<RecordId>),
}
/// What a typed line says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    /// The words without the day and the time.
    pub title: String,
    pub kind: Option<TaskKind>,
    pub day: Option<NaiveDate>,
    /// `14:30`, or empty.
    pub time: String,
}

/// Going through the tasks one by one.
#[derive(Clone, Debug, Default)]
pub struct Walk {
    /// The keys of all of them as they stood when it began.
    pub all: Vec<String>,
    pub at: usize,
    pub finished: usize,
    /// How the call ended, by its key.
    pub outcome: Option<&'static str>,
    /// What was said, and what comes next.
    pub said: TextEdit,
    pub next: TextEdit,
}
impl Walk {
    pub fn on(&self) -> Option<&String> {
        self.all.get(self.at)
    }
}
/// How a call can end, as the protocol calls it.
pub const OUTCOMES: [&str; 5] = [
    "connected",
    "no_answer",
    "voicemail",
    "busy",
    "wrong_number",
];
pub fn outcome_name(key: &str) -> &'static str {
    match key {
        "connected" => t!("crm_day.outcome_connected"),
        "no_answer" => t!("crm_day.outcome_no_answer"),
        "voicemail" => t!("crm_day.outcome_voicemail"),
        "busy" => t!("crm_day.outcome_busy"),
        _ => t!("crm_day.outcome_wrong_number"),
    }
}

/// What this module remembers.
#[derive(Default)]
pub struct Local {
    pub everybody: bool,
    pub by: By,
    /// The key of the line under the cursor, and where it stood last.
    pub cur: String,
    place: usize,
    /// The blocks that are not as they are at first: finished ones are closed, all others open.
    turned: HashSet<String>,
    pub add: TextEdit,
    pub typed: Typed,
    pub whom: Whom,
    /// Somebody chose a customer for this line, or said that it is about none.
    picked: Option<Option<RecordId>>,
    pub walk: Option<Walk>,
    /// There is room for a record beside the list. The view measures it.
    pub wide: bool,
}
impl Local {
    pub fn folded(&self, block: &str) -> bool {
        self.turned.contains(block) != (block == "Done")
    }
}

/// An issue that belongs into this list.
fn is_task(i: &Issue) -> bool {
    !i.draft && i.stored != Stored::Canceled && (i.task.is_some() || !i.about.is_empty())
}
fn finished(i: &Issue) -> bool {
    i.stored.plain() == St::Done
}

impl State {
    /// Every line of the list, in the order of the screen and without regard to closed groups.
    pub fn task_lines(&self) -> Vec<Line> {
        let (today, x) = (self.today(), &self.crm.tasks);
        let own = |who: &str| x.everybody || self.db.is_mine(who);
        let mut all: Vec<(_, Line)> = vec![];
        // An issue can be the next step of a contact without saying so itself.
        let steps = self.db.contacts.iter().filter_map(|c| self.db.next_step(c));
        let steps: HashSet<&str> = steps.map(|i| &*i.id).collect();
        let here = |i: &Issue| {
            is_task(i) || steps.contains(&*i.id) && !i.draft && i.stored != Stored::Canceled
        };
        for i in self.db.issues.iter().filter(|i| here(i) && own(&i.who)) {
            let (id, done) = (i.lasting().to_string(), finished(i));
            let ahead =
                |d: &Due| today + chrono::TimeDelta::days((d.day - self.db.timeline.today).into());
            let day = i.due.as_ref().map(ahead);
            let when = match done {
                true => When::Done,
                false => When::of(day, today),
            };
            let line = Line {
                key: format!("task-{id}"),
                id,
                what: What::Task,
                when,
                day,
            };
            // Finished ones by when that was. Without a time of day it is done whenever there is time.
            let (quiet, time) = match done {
                true => (i.quiet().0, String::new()),
                false => (0, i.due_time.clone()),
            };
            let late = time.is_empty();
            all.push(((when, quiet, day.is_none(), day, late, time), line));
        }
        for c in self.db.contacts.iter() {
            if c.next_step.is_empty() || !own(&c.owner) || self.db.next_step(c).is_some() {
                continue;
            }
            let when = When::of(c.next_on, today);
            let line = Line {
                key: format!("step-{}", c.id),
                id: c.id.clone(),
                what: What::Step,
                when,
                day: c.next_on,
            };
            let order = (when, 0, c.next_on.is_none(), c.next_on, true, String::new());
            all.push((order, line));
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.into_iter().map(|(_, line)| line).collect()
    }
    /// The list as it stands on screen, closed blocks too.
    pub fn task_blocks(&self) -> Vec<Block> {
        let lines = self.task_lines();
        let mut all: Vec<Block> = vec![];
        let by = self.crm.tasks.by;
        let month = |l: &Line| l.day.and_then(|d| d.with_day(1));
        // The lines come by their day, so the block with the next one begins first.
        let mut places: HashMap<String, usize> = HashMap::new();
        for line in lines {
            let of = match by {
                By::Day => Of::When(line.when),
                _ if line.when == When::Done => continue,
                By::Customer => Of::Customer(self.task_customer(&line)),
                By::Month if line.when == When::Overdue => Of::When(When::Overdue),
                By::Month => match month(&line) {
                    Some(day) => Of::Month(day),
                    None => continue,
                },
            };
            let mut block = Block { of, lines: vec![] };
            let at = *places.entry(block.key()).or_insert(all.len());
            if at == all.len() {
                block.lines.push(line);
                all.push(block);
            } else {
                all[at].lines.push(line);
            }
        }
        match by {
            By::Day => {}
            // What belongs to no customer stands below them.
            By::Customer => all.sort_by_key(|b| b.of == Of::Customer(None)),
            By::Month => {
                let lines = self.idle_deals();
                if !lines.is_empty() {
                    all.push(Block {
                        of: Of::Deals,
                        lines,
                    });
                }
            }
        }
        all
    }
    /// The company that a line belongs to, or the person when there is none.
    fn task_customer(&self, line: &Line) -> Option<RecordId> {
        let all = self.task_about(line);
        let firm = |id: &str| {
            let there = self.db.company(id)?;
            Some(RecordId::new(CrmKind::Company, &*there.id))
        };
        let company = |r: &RecordId| match r.kind {
            CrmKind::Company => firm(&r.id),
            CrmKind::Contact => firm(self.db.contact(&r.id)?.companies.first()?),
            CrmKind::Deal => {
                let of = self.db.deal(&r.id)?.companies.as_ref()?.first()?;
                firm(&of.to_string())
            }
            CrmKind::Task => None,
        };
        all.iter()
            .find_map(company)
            .or_else(|| all.first().cloned())
    }
    /// How far a customer is: the stage of the open deal that is furthest.
    pub fn task_stage(&self, customer: &RecordId) -> Option<String> {
        let db = &self.db;
        let deals = match customer.kind {
            CrmKind::Deal => db.deal(&customer.id).into_iter().collect(),
            _ => db.deals_of(&customer.id),
        };
        let open = |d: &&Rec<Deal>| self.deal_far(d).is_some();
        let far = deals
            .into_iter()
            .filter(open)
            .max_by_key(|d| self.deal_far(d))?;
        Some(db.deal_stage(far)?.name.to_string())
    }
    /// The place of its stage in the pipeline, for an open deal.
    fn deal_far(&self, deal: &Deal) -> Option<usize> {
        let stages = &self.db.pipeline(&deal.pipeline)?.stages;
        let at = stages.iter().position(|x| x.id == deal.stage)?;
        (stages[at].kind == zack_proto::StageKind::Open).then_some(at)
    }
    /// The open deals that nothing with a day is planned for, by anybody: neither for the deal nor
    /// for its people and companies. The furthest stage comes first.
    fn idle_deals(&self) -> Vec<Line> {
        let mut planned: HashSet<String> = HashSet::new();
        for i in self.db.issues.iter() {
            if is_task(i) && !finished(i) && i.due.is_some() {
                planned.extend(i.about.iter().map(|r| wire_id(&r.id).to_string()));
            }
        }
        for c in self.db.contacts.iter() {
            let step = self.db.next_step(c).is_some_and(|i| i.due.is_some());
            if step || !c.next_step.is_empty() && c.next_on.is_some() {
                planned.insert(wire_id(&c.id).to_string());
            }
        }
        let own = |who: &str| self.crm.tasks.everybody || self.db.is_mine(who);
        let idle = |d: &Deal| {
            let mut kin = d.contacts.iter().chain(&d.companies).flatten();
            own(&self.db.person_of(d.owner))
                && !planned.contains(&d.id.to_string())
                && !kin.any(|id| planned.contains(&id.to_string()))
        };
        let mut all: Vec<_> = self
            .db
            .deals
            .iter()
            .filter(|d| idle(d))
            .filter_map(|d| Some((self.deal_far(d)?, d)))
            .collect();
        all.sort_by_key(|(far, d)| (std::cmp::Reverse((*far, d.cents)), &d.name));
        let line = |(_, d): (_, &Arc<Rec<Deal>>)| Line {
            key: format!("idle-{}", d.id),
            id: d.id.to_string(),
            what: What::Deal,
            when: When::Later,
            day: None,
        };
        all.into_iter().map(line).collect()
    }
    /// The lines that are on screen.
    fn task_rows(&self) -> Vec<Line> {
        let mut all = self.task_blocks();
        all.retain(|b| !self.crm.tasks.folded(&b.key()));
        all.into_iter().flat_map(|b| b.lines).collect()
    }
    fn task_line(&self, key: &str) -> Option<Line> {
        let all = match key.starts_with("idle-") {
            true => self.idle_deals(),
            false => self.task_lines(),
        };
        all.into_iter().find(|l| l.key == key)
    }
    /// The customers of a line, people first.
    pub fn task_about(&self, line: &Line) -> Vec<RecordId> {
        match line.what {
            What::Task => {}
            What::Step => return vec![RecordId::new(CrmKind::Contact, &*line.id)],
            What::Deal => return vec![RecordId::new(CrmKind::Deal, &*line.id)],
        }
        let all = self.db.issue(&line.id).map(|i| i.about.clone());
        let mut all = all.unwrap_or_default();
        all.retain(|r| self.db.record_name(r).is_some());
        if all.is_empty() {
            let its =
                |c: &&Arc<Contact>| self.db.next_step(c).is_some_and(|i| i.lasting() == line.id);
            let of = self.db.contacts.iter().filter(its);
            all = of
                .map(|c| RecordId::new(CrmKind::Contact, &*c.id))
                .collect();
        }
        all.sort_by_key(|r| r.kind != CrmKind::Contact);
        all
    }
}

/// Which words say how something is done. Anything else is a to-do.
fn kind_of(text: &str) -> Option<TaskKind> {
    const CALL: [&str; 12] = [
        "call",
        "phone",
        "ring",
        "callback",
        "anrufen",
        "anruf",
        "ruf",
        "rufe",
        "zurückrufen",
        "rückruf",
        "telefonieren",
        "telefonat",
    ];
    const MAIL: [&str; 6] = ["mail", "email", "e-mail", "mailen", "write", "schreiben"];
    let words = text.to_lowercase();
    let mut words = words.split(|c: char| !c.is_alphanumeric() && c != '-');
    words.find_map(|w| {
        if CALL.contains(&w) {
            Some(TaskKind::Call)
        } else {
            MAIL.contains(&w).then_some(TaskKind::Email)
        }
    })
}
/// Takes a time of day out of a line: "14:30", "14 Uhr", "14.30 Uhr", "2pm", "9:15 am".
fn time_in(text: &str, today: NaiveDate) -> Option<(String, String)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let clock = |w: &str| -> Option<(u32, u32)> {
        let (h, m) = w.split_once([':', '.']).unwrap_or((w, "00"));
        let digits =
            |x: &str| x.len() <= 2 && !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
        let (h, m) = (digits(h) && digits(m) && m.len() == 2).then_some((h, m))?;
        Some((h.parse().ok()?, m.parse().ok()?))
    };
    for (n, word) in words.iter().enumerate() {
        let bare = word.trim_end_matches([',', ';', '!']).to_lowercase();
        let half = ["am", "pm"].into_iter().find(|h| bare.ends_with(h));
        let number = half.map_or(&*bare, |h| bare.trim_end_matches(h));
        let Some((mut h, m)) = clock(number) else {
            continue;
        };
        let after = words
            .get(n + 1)
            .map(|w| w.trim_end_matches([',', ';', '!']).to_lowercase());
        // "Um 10 am Freitag" is no morning.
        let day_next = words
            .get(n + 2)
            .is_some_and(|w| when::day(w, today).is_some());
        let unit = after.as_deref().filter(|a| match *a {
            "uhr" | "pm" => true,
            "am" => !day_next,
            _ => false,
        });
        let half = half.or(unit.filter(|_| half.is_none()).filter(|u| *u != "uhr"));
        // Without a unit only "14:30" is a time, and "um 10" where a day or nothing follows.
        let before = n.checked_sub(1).map(|n| words[n].to_lowercase());
        let to = matches!(before.as_deref(), Some("at" | "um" | "gegen"));
        let ends = match after.as_deref() {
            Some("am" | "on") => day_next,
            Some(next) => when::day(next, today).is_some(),
            None => true,
        };
        if half.is_none() && unit.is_none() && !number.contains(':') && !(to && ends) {
            continue;
        }
        match half {
            Some(_) if !(1..=12).contains(&h) => continue,
            Some("pm") if h < 12 => h += 12,
            Some("am") if h == 12 => h = 0,
            _ => {}
        }
        if h > 23 || m > 59 {
            continue;
        }
        let mut left = words[..n].to_vec();
        if let Some("at" | "um" | "gegen" | "@") = left.last().map(|w| w.to_lowercase()).as_deref()
        {
            left.pop();
        }
        left.extend(&words[n + 1 + usize::from(unit.is_some())..]);
        return Some((format!("{h:02}:{m:02}"), left.join(" ")));
    }
    None
}
/// Reads "Call Anna tomorrow 14:30". Words that are no day and no time stay in the title.
pub fn read(text: &str, today: NaiveDate) -> Typed {
    let (time, rest) = time_in(text, today).unwrap_or_else(|| (String::new(), text.into()));
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (title, day) = match when::day(&rest, today) {
        // Nothing but a day, as in "Friday 10:00" for what comes next.
        Some(day) => (String::new(), Some(day)),
        // A day beside a time is meant, wherever it stands: "Friday 10:00 call again".
        None => match when::find(&rest, today).filter(|f| f.taken || !time.is_empty()) {
            Some(f) => (words(&f.rest), Some(f.day)),
            None => contacts::read_step(&rest, today),
        },
    };
    let title = title.trim_end_matches([',', ';']).to_string();
    // A time alone means today.
    let day = day.or((!time.is_empty()).then_some(today));
    Typed {
        kind: kind_of(&title),
        title,
        day,
        time,
    }
}

/// The customer that a line names: by the whole name, else by a first or last name alone.
fn whom(db: &Db, title: &str) -> Whom {
    let text = format!(" {} ", title.to_lowercase());
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let named = |name: &str| {
        let name = name.trim().to_lowercase();
        name.chars().count() > 2
            && text.match_indices(&name).any(|(n, _)| {
                edge(text[..n].chars().next_back()) && edge(text[n + name.len()..].chars().next())
            })
    };
    let one = |mut all: Vec<(usize, RecordId)>| {
        // "Keller Coffee" and not "Keller".
        let most = all.iter().map(|a| a.0).max()?;
        all.retain(|a| a.0 == most);
        let mut all: Vec<RecordId> = all.into_iter().map(|a| a.1).collect();
        Some(match all.len() {
            1 => Whom::One(all.remove(0)),
            _ => Whom::Which(all),
        })
    };
    let found =
        |kind, id: &str, name: &str| named(name).then(|| (name.len(), RecordId::new(kind, id)));
    let people = || db.contacts.iter();
    let whole = people().filter_map(|c| found(CrmKind::Contact, &c.id, &c.name));
    let firms = db
        .companies
        .iter()
        .filter_map(|c| found(CrmKind::Company, &c.id, &c.name));
    let deals = db
        .deals
        .iter()
        .filter_map(|d| found(CrmKind::Deal, &d.id, &d.name));
    let part = people().filter_map(|c| {
        let some = c.name.split_whitespace().any(|part| named(part));
        some.then(|| (0, RecordId::new(CrmKind::Contact, &*c.id)))
    });
    one(deals.collect())
        .or_else(|| one(whole.collect()))
        .or_else(|| one(firms.collect()))
        .or_else(|| one(part.collect()))
        .unwrap_or_default()
}

/// Changes that belong together are one step to undo.
pub(super) fn together(s: &mut State, msg: String, f: impl FnOnce(&mut State)) {
    // Room for what follows, so that nothing of it pushes out the beginning.
    let over = s.undo.len().saturating_sub(90);
    s.undo.drain(..over);
    let was = s.undo.len();
    f(s);
    let steps = s.undo.split_off(was.min(s.undo.len()));
    let one = steps.into_iter().reduce(|a, b| {
        let before = match (a.0, b.0) {
            (Some(a), Some(b)) => Some(a.then(b)),
            (a, b) => a.or(b),
        };
        let keys = [a.2, b.2].concat();
        (before, a.1, keys, a.3.into_iter().chain(b.3).collect())
    });
    if one.is_some() && s.ov.is_none() {
        s.say(msg, ToastAct::Undo);
    }
    s.undo.extend(one);
}

pub(super) fn act(s: &mut State, act: Do) {
    match act {
        Do::Everybody(all) => {
            s.crm.tasks.everybody = all;
            follow(s);
        }
        Do::By(by) => {
            s.crm.tasks.by = by;
            follow(s);
        }
        Do::Fold(block) => {
            if !s.crm.tasks.turned.remove(&block) {
                s.crm.tasks.turned.insert(block);
            }
            follow(s);
        }
        Do::Typed => typed(s),
        Do::Whom => {
            let Whom::Which(all) = &s.crm.tasks.whom else {
                return;
            };
            let item = |r: &RecordId| MenuItem {
                glyph: Glyph::Icon(&icons::USER),
                text: s.db.record_name(r).unwrap_or_default().into(),
                on: false,
                act: Act::Crm(CrmAct::Tasks(Do::Pick(Some(r.clone())))),
            };
            let items = all.iter().take(12).map(item).collect();
            s.menu(About::Nothing, t!("crm_day.which_one"), "task-whom", items);
        }
        Do::Pick(who) => {
            s.crm.tasks.picked = Some(who);
            typed(s);
            s.crm.focus = Some("task-add".into());
        }
        Do::Add => add_typed(s),
        Do::Finish(key) => {
            if let Some(line) = s.task_line(&key) {
                finish(s, &line);
            }
        }
        Do::Later(key, by) => {
            if let Some(line) = s
                .task_line(&key)
                .filter(|l| l.when != When::Done && l.what != What::Deal)
            {
                later(s, &line, by);
            }
        }
        Do::KindMenu(key) => {
            let now = s
                .task_line(&key)
                .and_then(|l| Some(s.db.issue(&l.id)?.task));
            let Some(now) = now else { return };
            let item = |kind| MenuItem {
                glyph: Glyph::Icon(kind_icon(kind)),
                text: kind_name(kind).into(),
                on: now == Some(kind),
                act: Act::Crm(CrmAct::Tasks(Do::Kind(key.clone(), kind))),
            };
            let items = [TaskKind::Call, TaskKind::Email, TaskKind::Todo].map(item);
            s.menu(About::Nothing, "", &format!("kind-{key}"), items.into());
        }
        Do::Kind(key, kind) => {
            if let Some(line) = s.task_line(&key).filter(|l| l.what == What::Task) {
                let on = RecordId::new(CrmKind::Task, line.id);
                s.save_record(kind_name(kind), &on, json!({ "task": kind }), None);
            }
        }
        Do::Open(key) => {
            s.crm.tasks.cur.clone_from(&key);
            match s.task_line(&key) {
                Some(line) if line.what != What::Task => show(s, &line),
                Some(line) => {
                    s.crm.peek = None;
                    s.apply(Act::Open(line.id));
                }
                None => {}
            }
        }
        Do::Show(key) => {
            if let Some(line) = s.task_line(&key) {
                s.crm.tasks.cur = key;
                show(s, &line);
            }
        }
        Do::Work => {
            let mut all = s.task_lines();
            all.retain(|l| matches!(l.when, When::Overdue | When::Today));
            let all: Vec<_> = all.into_iter().map(|l| l.key).collect();
            if all.is_empty() {
                return;
            }
            s.commit_inspector();
            s.open = None;
            s.crm.tasks.walk = Some(Walk {
                all,
                ..Walk::default()
            });
            beside(s);
        }
        Do::Next(done) => next(s, done),
        Do::Outcome(key) => {
            if let Some(w) = &mut s.crm.tasks.walk {
                w.outcome = (w.outcome != Some(key)).then_some(key);
            }
        }
        Do::Stop => {
            s.crm.tasks.walk = None;
            s.crm.peek = None;
            follow(s);
        }
    }
}
pub fn kind_name(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Call => t!("crm_rules.task_call"),
        TaskKind::Email => t!("crm_rules.task_email"),
        TaskKind::Todo => t!("crm_rules.task_todo"),
    }
}
pub fn kind_icon(kind: TaskKind) -> &'static rune::Icon {
    match kind {
        TaskKind::Call => &icons::PHONE,
        TaskKind::Email => &icons::MAIL,
        TaskKind::Todo => &icons::TASK,
    }
}

fn typed(s: &mut State) {
    let today = s.today();
    let x = &mut s.crm.tasks;
    if x.add.text.trim().is_empty() {
        (x.typed, x.whom, x.picked) = Default::default();
        return;
    }
    x.typed = read(&x.add.text, today);
    x.whom = match &x.picked {
        Some(Some(one)) => Whom::One(one.clone()),
        Some(None) => Whom::Nobody,
        None => whom(&s.db, &x.typed.title),
    };
}
/// A task of its own: who does it, what it is about, and when.
fn new(s: &State, typed: &Typed, about: Vec<RecordId>) -> Issue {
    let mut task = Issue::new("", &typed.title, Stored::Todo);
    task.task = typed.kind.or(Some(TaskKind::Todo));
    task.who.clone_from(&s.db.me);
    task.due = typed.day.map(|d| s.due_on(d));
    task.due_time.clone_from(&typed.time);
    task.about = about;
    task
}
fn add_typed(s: &mut State) {
    typed(s);
    let x = &s.crm.tasks;
    if x.typed.title.is_empty() {
        return;
    }
    let about = match &x.whom {
        Whom::One(r) => vec![r.clone()],
        _ => vec![],
    };
    let task = new(s, &x.typed.clone(), about);
    let id = s.new_task(t!("crm_day.added"), task);
    let key = s.db.issue(&id).map(|i| format!("task-{}", i.lasting()));
    let x = &mut s.crm.tasks;
    x.add = TextEdit::default();
    x.cur = key.unwrap_or_default();
    typed(s);
}

fn finish(s: &mut State, line: &Line) {
    match line.what {
        What::Step => {
            let on = RecordId::new(CrmKind::Contact, &*line.id);
            let none = json!({"next_step": null, "next_on": null});
            s.save_record(t!("crm_day.step_done"), &on, none, None);
        }
        What::Task => {
            let to = match line.when {
                When::Done => St::Todo,
                _ => St::Done,
            };
            s.apply(Act::Status(vec![line.id.clone()], to));
        }
        What::Deal => {}
    }
}
/// From its day on, or from today when that has passed.
fn later(s: &mut State, line: &Line, by: i64) {
    let from = line.day.map_or(s.today(), |d| d.max(s.today()));
    let day = from + chrono::TimeDelta::days(by);
    let msg = t!("crm_day.moved_to", day = s.say_weekday(day));
    let (kind, field) = match line.what {
        What::Step => (CrmKind::Contact, "next_on"),
        _ => (CrmKind::Task, "due_on"),
    };
    s.save_record(
        msg,
        &RecordId::new(kind, &*line.id),
        json!({ field: day }),
        None,
    );
}
fn show(s: &mut State, line: &Line) {
    let Some(on) = s.task_about(line).into_iter().next() else {
        return;
    };
    match s.crm.tasks.wide {
        true => s.crm(CrmAct::Peek(on)),
        false => s.crm(CrmAct::Open(on)),
    }
}

/// Shows the customer of the current task beside it, where there is room for both.
fn beside(s: &mut State) {
    let on = s.crm.tasks.walk.as_ref().and_then(|w| w.on().cloned());
    let line = on.and_then(|key| s.task_line(&key));
    let about = line.map(|l| s.task_about(&l)).unwrap_or_default();
    match about.into_iter().next().filter(|_| s.crm.tasks.wide) {
        Some(on) if s.crm.peek.as_ref() != Some(&on) => s.crm(CrmAct::Peek(on)),
        Some(_) => {}
        None => s.crm.peek = None,
    }
}
/// The view says how much room there is.
pub fn measured(s: &mut State, wide: bool) {
    if s.crm.tasks.wide != wide {
        s.crm.tasks.wide = wide;
        if s.crm.tasks.walk.is_some() {
            beside(s);
        }
    }
}
fn next(s: &mut State, done: bool) {
    let Some(w) = &s.crm.tasks.walk else { return };
    let Some(line) = w.on().and_then(|key| s.task_line(key)) else {
        return;
    };
    if done {
        let (said, outcome) = (w.said.text.trim().to_string(), w.outcome);
        let mut then = read(&w.next.text, s.today());
        let title = s.db.issue(&line.id).map(|i| (i.title.clone(), i.task));
        let (title, kind) = match line.what == What::Step {
            true => (
                s.db.contact(&line.id)
                    .map_or(String::new(), |c| c.next_step.clone()),
                None,
            ),
            false => title.unwrap_or_default(),
        };
        // Only a day: the same once more.
        if then.title.is_empty() && then.day.is_some() {
            (then.title, then.kind) = (title.clone(), kind);
        }
        let about = s.task_about(&line);
        let msg = match then.title.is_empty() {
            true => t!("crm_day.finished", title = contacts::brief(&title)),
            false => t!(
                "crm_day.finished_and_next",
                title = contacts::brief(&then.title)
            ),
        };
        together(s, msg, |s| {
            let call = kind == Some(TaskKind::Call);
            if !about.is_empty() && (outcome.is_some() || !said.is_empty()) {
                let note = Note {
                    kind: if call { NoteKind::Call } else { NoteKind::Note },
                    text: said,
                    outcome: outcome.filter(|_| call).unwrap_or_default().into(),
                    direction: call.then_some(Direction::Out),
                    about: about.clone(),
                    ..Note::blank("", s.now())
                };
                s.new_activity("", note, None);
            }
            finish(s, &line);
            if !then.title.is_empty() {
                let task = new(s, &then, about);
                s.new_task("", task);
            }
        });
    }
    if let Some(w) = &mut s.crm.tasks.walk {
        *w = Walk {
            all: std::mem::take(&mut w.all),
            at: w.at + 1,
            finished: w.finished + usize::from(done),
            ..Walk::default()
        };
    }
    follow(s);
    beside(s);
}

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    s.crm.tasks.walk = None;
    s.crm.tasks.cur.clear();
    s.crm.tasks.place = 0;
    follow(s);
}
/// Starts a new task. The list of them is on screen.
pub(super) fn add(s: &mut State) {
    s.crm.tasks.walk = None;
    s.crm.focus = Some("task-add".into());
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if s.screen != Screen::Tasks {
        return;
    }
    let rows = s.task_rows();
    let x = &mut s.crm.tasks;
    match rows.iter().position(|r| r.key == x.cur) {
        Some(n) => x.place = n,
        // The cursor stays at its place when its row goes.
        None => {
            x.place = x.place.min(rows.len().saturating_sub(1));
            x.cur = rows.get(x.place).map_or(String::new(), |r| r.key.clone());
        }
    }
    // Somebody else finished what would have come next.
    let open: HashSet<String> = match &s.crm.tasks.walk {
        Some(_) => s
            .task_lines()
            .into_iter()
            .filter(|l| l.when != When::Done)
            .map(|l| l.key)
            .collect(),
        None => return,
    };
    if let Some(w) = &mut s.crm.tasks.walk {
        let was = w.at;
        while w.on().is_some_and(|key| !open.contains(key)) {
            w.at += 1;
        }
        if w.at != was {
            (w.outcome, w.said, w.next) = Default::default();
            beside(s);
        }
    }
}
fn letter(e: &KeyEvent) -> Option<char> {
    match &e.key {
        rune::Key::Text(c) => c.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    }
}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    use rune::Key;
    let enter = matches!(e.key, Key::Enter);
    let chord = e.mods.cmd || e.mods.ctrl;
    let run = |s: &mut State, act: Do, tx: &mut Tx| {
        s.pointer = false;
        tx.instant();
        s.run(Act::Crm(CrmAct::Tasks(act)), tx);
        true
    };
    if let Some(w) = &s.crm.tasks.walk {
        let over = w.on().is_none();
        if typing {
            return enter && chord && run(s, Do::Next(true), tx);
        }
        if matches!(e.key, Key::Escape) || over && enter {
            return run(s, Do::Stop, tx);
        }
        if chord || e.mods.alt {
            return enter && run(s, Do::Next(true), tx);
        }
        let c = letter(e);
        if enter || c == Some('e') {
            return run(s, Do::Next(true), tx);
        }
        let digit = c.and_then(|c| c.to_digit(10)).filter(|_| !over);
        return match (c, digit) {
            (Some('s'), _) => run(s, Do::Next(false), tx),
            (_, Some(n)) => {
                let key = OUTCOMES.get((n as usize).wrapping_sub(1));
                key.is_some_and(|key| run(s, Do::Outcome(key), tx))
            }
            // The list behind it takes no keys, only the ways to other places.
            (Some('g' | '?' | '/' | 'z' | 'c' | 'q'), _) => false,
            _ => true,
        };
    }
    if typing || chord || e.mods.alt {
        return false;
    }
    let c = letter(e);
    let by = match (&e.key, c) {
        (Key::Down, _) | (_, Some('j')) => 1,
        (Key::Up, _) | (_, Some('k')) => -1,
        _ => 0,
    };
    if by != 0 {
        let rows = s.task_rows();
        let at = rows.iter().position(|r| r.key == s.crm.tasks.cur);
        let last = rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        s.pointer = false;
        tx.instant();
        if let Some(row) = rows.get(to) {
            s.crm.tasks.cur.clone_from(&row.key);
            s.crm.tasks.place = to;
            tx.scroll_into_view(row.key.clone());
            // What is beside the list goes along.
            if s.crm.peek.is_some() {
                show(s, row);
            }
        }
        return true;
    }
    let cur = s.crm.tasks.cur.clone();
    let space = matches!(&e.key, Key::Text(t) if t == " ");
    let act = match c {
        Some('w') => Do::Work,
        Some('m') => Do::Everybody(!s.crm.tasks.everybody),
        _ if cur.is_empty() => return false,
        _ if enter => Do::Open(cur),
        _ if space => Do::Show(cur),
        Some('e' | 'x') => Do::Finish(cur),
        Some('1') => Do::Later(cur, 1),
        Some('7') => Do::Later(cur, 7),
        _ => return false,
    };
    match act {
        Do::Work | Do::Everybody(_) => run(s, act, tx),
        act => {
            s.row_key(tx, move |s, tx| s.run(Act::Crm(CrmAct::Tasks(act)), tx));
            true
        }
    }
}
/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(_: &mut State, sheet: &Sheet, _: &KeyEvent, _: &mut Tx) -> bool {
    match *sheet {}
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(_: &State, sheet: &Sheet) -> bool {
    match *sheet {}
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let x = &s.crm.tasks;
    match &x.walk {
        Some(w) => {
            let on = w.on().map_or("", |key| key);
            vec![
                ("task-said", on, w.said.focused),
                ("task-next", on, w.next.focused),
            ]
        }
        None => vec![("task-add", "", x.add.focused)],
    }
}
/// The key of the row under the cursor, so that it stays in sight.
pub(super) fn row(s: &State) -> Option<String> {
    let x = &s.crm.tasks;
    (x.walk.is_none() && !x.cur.is_empty()).then(|| x.cur.clone())
}
/// What a command is about: what is selected, else the row under the cursor.
pub(super) fn meant(s: &State) -> Option<On> {
    let x = &s.crm.tasks;
    let key = x.walk.as_ref().map_or(Some(&x.cur), Walk::on)?;
    Some(on(s, &s.task_line(key)?))
}
/// What the menu of a line is about.
pub fn on(_: &State, line: &Line) -> On {
    let record = |kind| On::Records(vec![RecordId::new(kind, &*line.id)]);
    match line.what {
        What::Task => On::Issues(vec![line.id.clone()]),
        What::Step => record(CrmKind::Contact),
        What::Deal => record(CrmKind::Deal),
    }
}
/// The scroll panes around that row, from the outside in.
pub(super) fn panes(_: &State) -> Vec<String> {
    vec!["crm-tasks".into()]
}
/// Somebody leaves a field that is edited in place: it saves what was typed.
pub(super) fn commit(_: &mut State) {}
/// Text that is typed and not saved. Null for none.
pub(super) fn draft(s: &State) -> Value {
    let text = &s.crm.tasks.add.text;
    match text.trim().is_empty() {
        true => Value::Null,
        false => json!({ "add": text }),
    }
}
/// The same text in the next window.
pub(super) fn bring_back(s: &mut State, was: Value) {
    if let Some(text) = was["add"].as_str() {
        s.crm.tasks.add = TextEdit::new(text);
        typed(s);
    }
}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(_: &mut State, _key: &str, _: Result<Value, No>) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, d).unwrap()
    }

    #[test]
    fn a_line_says_what_and_when() {
        // A Wednesday.
        let today = day(12, 16);
        let all = [
            (
                "Call Anna tomorrow 14:30",
                "Call Anna",
                Some(day(12, 17)),
                "14:30",
                "call",
            ),
            (
                "Anna morgen um 9 Uhr anrufen",
                "Anna anrufen",
                Some(day(12, 17)),
                "09:00",
                "call",
            ),
            (
                "Mail the offer on Friday at 2pm",
                "Mail the offer",
                Some(day(12, 18)),
                "14:00",
                "email",
            ),
            (
                "Vertrag prüfen um 10 am Freitag",
                "Vertrag prüfen",
                Some(day(12, 18)),
                "10:00",
                "todo",
            ),
            (
                "Um 10 am Freitag Vertrag prüfen",
                "Vertrag prüfen",
                Some(day(12, 18)),
                "10:00",
                "todo",
            ),
            (
                "Freitag 10:00 noch mal anrufen",
                "noch mal anrufen",
                Some(day(12, 18)),
                "10:00",
                "call",
            ),
            ("Order 3 terminals", "Order 3 terminals", None, "", "todo"),
            ("Send 14.30 back", "Send 14.30 back", None, "", "todo"),
            ("Friday 10:00", "", Some(day(12, 18)), "10:00", "todo"),
            (
                "Prepare the demo 16.45 Uhr",
                "Prepare the demo",
                Some(today),
                "16:45",
                "todo",
            ),
            ("Ring 12 am", "Ring", Some(today), "00:00", "call"),
        ];
        for (text, title, on, time, kind) in all {
            let is = read(text, today);
            assert_eq!((&*is.title, is.day, &*is.time), (title, on, time), "{text}");
            let is = json!(is.kind.unwrap_or(TaskKind::Todo));
            assert_eq!(is, kind, "{text}");
        }
    }
    #[test]
    fn the_week_ends_on_sunday() {
        let of = |d: u32, today: u32| When::of(Some(day(12, d)), day(12, today));
        assert_eq!(of(15, 16), When::Overdue);
        assert_eq!(of(16, 16), When::Today);
        assert_eq!(of(17, 16), When::Tomorrow);
        assert_eq!((of(18, 16), of(20, 16)), (When::Week, When::Week));
        assert_eq!(of(21, 16), When::Later);
        // On a Sunday nothing is left of it.
        assert_eq!((of(21, 20), of(22, 20)), (When::Tomorrow, When::Later));
        assert_eq!(When::of(None, day(12, 16)), When::Later);
    }
}
