//! One value of a record while somebody types or picks it, in a cell of a list and in a form. What it
//! says and how it is read stands in `crm_field`. No field is known by its name here.
use super::*;
pub use crate::state::crm_field::Choice;
use crate::state::crm_field::{Unfit, exact, points_at};
use zack_proto::Id;
use zack_proto::crm_fields::{Holds, Known, Points};
use zack_proto::rules::{self, Value as Is, fold};

/// The own fields and the pipelines in the shape that the rules of the protocol read.
pub struct Ground {
    pub fields: Vec<zack_proto::Field>,
    pub pipelines: Vec<Pipeline>,
}
impl Ground {
    pub fn find(&self, of: CrmKind, name: &str) -> Option<Known<'_>> {
        zack_proto::crm_fields::find(of, name, &self.fields)
    }
    pub fn stage(&self, id: Id) -> Option<&DealStage> {
        let all = self.pipelines.iter().flat_map(|p| &p.stages);
        all.into_iter().find(|s| s.id == id)
    }
}
/// What a rule has to know from other records.
pub struct Look<'a>(pub &'a Db);
impl rules::Others for Look<'_> {
    fn name(&self, what: Points, id: Id) -> Option<String> {
        points_at(self.0, what, id)
    }
    fn computed(&self, of: CrmKind, field: &str, id: Id) -> Is<'_> {
        let db = self.0;
        let id = id.to_string();
        // In the sample a person has a name instead of an ID.
        let here = match of {
            CrmKind::Contact => db.contact(&id).map_or(&*id, |c| &c.id),
            _ => &id,
        };
        match field {
            "next_task" => {
                let next = next_task(db, here);
                let day = next.and_then(|i| i.due.as_ref());
                day.map_or(Is::Nothing, |d| Is::Day(db.timeline.date(d.day)))
            }
            "contacts" => Is::Number(db.people_of(here).len() as f64),
            "open" | "won" => {
                let kind = if field == "won" {
                    StageKind::Won
                } else {
                    StageKind::Open
                };
                largest(db, here, kind).map_or(Is::Nothing, |(_, cents)| Is::Number(cents as f64))
            }
            _ => Is::Nothing,
        }
    }
}
/// The open task about a record that is due first.
pub fn next_task<'a>(db: &'a Db, id: &str) -> Option<&'a Issue> {
    let open = |i: &&Issue| !matches!(i.stored, Stored::Done | Stored::Canceled);
    db.tasks_of(id).into_iter().find(open)
}
/// How many tasks about a record are open.
pub fn open_tasks(db: &Db, id: &str) -> usize {
    let done = |i: &&Issue| matches!(i.stored, Stored::Done | Stored::Canceled);
    db.tasks_of(id).iter().filter(|i| !done(i)).count()
}
/// What comes next with a record: the first open task, or what somebody wrote down for a contact if
/// that is sooner.
pub struct Next<'a> {
    pub title: &'a str,
    pub day: Option<NaiveDate>,
    pub task: Option<&'a Issue>,
}
pub fn next<'a>(db: &'a Db, id: &str, record: Record<'a>) -> Option<Next<'a>> {
    let task = next_task(db, id).map(|i| Next {
        title: &i.title,
        day: i.due.as_ref().map(|d| db.timeline.date(d.day)),
        task: Some(i),
    });
    let step = match record {
        Record::Contact(c) => c.next_step.as_deref().map(|title| Next {
            title,
            day: c.next_on,
            task: None,
        }),
        _ => None,
    };
    let day = |n: &Next| n.day.unwrap_or(NaiveDate::MAX);
    task.into_iter().chain(step).min_by_key(day)
}
/// Nobody has planned anything with an open deal or a contact: no task with a day, and no step that
/// is still ahead. The tab "No next step" asks the same with rules.
pub fn unplanned(db: &Db, id: &str, record: Record, today: NaiveDate) -> bool {
    let ahead = match record {
        Record::Deal(d) if db.deal_stage(d).is_none_or(|x| x.kind != StageKind::Open) => true,
        Record::Contact(c) => c.next_on.is_some_and(|d| d >= today),
        Record::Company(_) | Record::Task(_) => true,
        Record::Deal(_) => false,
    };
    !ahead && next_task(db, id).is_none_or(|i| i.due.is_none())
}
/// The deals of a company that are open or won, in the currency that has the largest sum.
pub fn largest<'a>(db: &'a Db, company: &str, kind: StageKind) -> Option<(&'a str, i64)> {
    let mut sums: BTreeMap<&str, i64> = BTreeMap::new();
    for d in db.deals_of(company) {
        if let Some(cents) = d.is.cents
            && db.deal_stage(&d.is).is_some_and(|s| s.kind == kind)
        {
            *sums.entry(&d.is.currency).or_default() += cents;
        }
    }
    sums.into_iter().max_by_key(|s| s.1)
}
// ── A value in words ───────────────────────────────────────────────────────

impl State {
    /// A value as it stands in a cell, for a screen reader and in the cell itself.
    pub fn crm_words(&self, field: &Known, value: &Is, currency: &str) -> String {
        self.said_with(field, &wire(value), currency)
    }
}

// ── Typing and picking ─────────────────────────────────────────────────────

/// How many people, companies and deals are offered at once. Typing finds the rest.
const OFFERED: usize = 8;

/// A field with what is typed in it.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub field: String,
    pub text: TextEdit,
    /// The words that stood there when somebody came.
    pub was: String,
    /// What is chosen, as the protocol has it. Typed text counts only where nothing is picked from.
    pub value: Value,
    /// The offer that Enter takes.
    pub at: usize,
    /// Why what is typed cannot be saved.
    pub wrong: Option<Unfit>,
}
/// Whether the values of such a field are picked and not typed.
pub fn picks(holds: Holds) -> bool {
    use Holds::*;
    matches!(holds, Yesno | Choice | Choices | One(_) | Many(_))
}
pub fn several(holds: Holds) -> bool {
    matches!(holds, Holds::Choices | Holds::Many(_))
}
/// The value of the protocol as a save sends it.
pub fn wire(value: &Is) -> Value {
    match value {
        Is::Nothing => Value::Null,
        Is::Text(t) => json!(t),
        Is::Texts(all) => json!(all),
        Is::Number(n) => exact(*n),
        Is::Day(d) => json!(d),
        Is::Moment(at) => json!(at),
        Is::Yesno(yes) => json!(yes),
        Is::Key(k) => json!(k),
        Is::Keys(all) => json!(all),
        Is::Id(id) => json!(id),
        Is::Ids(all) => json!(all),
    }
}
impl State {
    /// A field to edit, with what the record has now.
    pub(super) fn entry(&self, field: &Known, value: Value, currency: &str) -> Entry {
        // What is picked shows its name beside the field, and the field is there to search.
        let text = match picks(field.holds()) {
            true => String::new(),
            false => self.field_typed(field, &value, &json!({ "currency": currency })),
        };
        Entry::new(&field.name(), text, value)
    }
    /// Everybody sees the record that gets the value, so the server lets it name nothing private.
    fn names_shared(&self) -> bool {
        let lists = &self.crm.lists;
        let deal = |id: &String| RecordId::new(CrmKind::Deal, &**id);
        match (
            &lists.cell,
            lists.form.as_ref().map(|f| (&f.what, &f.entries)),
        ) {
            (Some(cell), _) => !self.is_private(&cell.on),
            (_, Some((For::Stage(to), _))) => to.ids.iter().any(|id| !self.is_private(&deal(id))),
            (_, Some((For::New(_), all))) => {
                let hidden = |e: &Entry| e.field == "scope" && e.value == "private";
                !all.iter().any(hidden)
            }
            _ => false,
        }
    }
    /// What can be picked, the best first. Of a day only what the words mean.
    pub fn choices_for(&self, field: &Known, e: &Entry) -> Vec<Choice> {
        let q = fold(e.text.text.trim());
        match field.holds() {
            Holds::One(what @ (Points::Company | Points::Contact | Points::Deal))
            | Holds::Many(what @ (Points::Company | Points::Contact | Points::Deal)) => {
                self.record_choices(what, e)
            }
            Holds::Date | Holds::Moment => self.day_choices(field.holds(), e),
            _ => {
                let mut all = self.field_choices(field, &e.value, false);
                let fits = |c: &Choice| !c.value.is_null() && fold(&c.text).contains(&q);
                all.retain(|c| q.is_empty() || fits(c));
                all
            }
        }
    }
    fn record_choices(&self, what: Points, e: &Entry) -> Vec<Choice> {
        let db = &self.db;
        let asked = e.text.text.trim();
        let q = fold(asked);
        let fits = |name: &str| q.is_empty() || fold(name).contains(&q);
        let kind = match what {
            Points::Company => CrmKind::Company,
            Points::Deal => CrmKind::Deal,
            _ => CrmKind::Contact,
        };
        let choice = |text: &str, value: Value, on| Choice {
            glyph: Glyph::Icon(crm_field::kind_icon(kind)),
            text: text.into(),
            on,
            value,
            new: false,
        };
        // First what is there, to take it away again.
        let there = match &e.value {
            Value::Array(all) => &all[..],
            Value::Null => &[],
            one => std::slice::from_ref(one),
        };
        let name = |id: &Value| points_at(db, what, id.as_str()?.parse().ok()?);
        let mut out = vec![];
        for id in there {
            if let Some(name) = name(id).filter(|n| fits(n)) {
                out.push(choice(&name, id.clone(), true));
            }
        }
        let shared = self.names_shared();
        let hidden = |id: &str| shared && self.is_private(&RecordId::new(kind, id));
        let mut add = |id: &str, name: &str| {
            let seen = !hidden(id);
            let id = json!(wire_id(id));
            if seen && fits(name) && !there.contains(&id) {
                out.push(choice(name, id, false));
            }
            out.len() < OFFERED + there.len()
        };
        match what {
            Points::Company => db.companies.iter().all(|c| add(&c.id, &c.name)),
            Points::Deal => db.deals.iter().all(|d| add(&d.id, &d.name)),
            _ => db.contacts.iter().all(|c| add(&c.id, &c.name)),
        };
        let same = |c: &Choice| fold(&c.text) == q;
        if kind != CrmKind::Deal && !q.is_empty() && !out.iter().any(same) {
            let name = t!("crm_table.add_named", name = asked);
            out.push(Choice {
                glyph: Glyph::Icon(&icons::PLUS),
                new: true,
                ..choice(&name, json!(asked), false)
            });
        }
        out
    }
    fn day_choices(&self, holds: Holds, e: &Entry) -> Vec<Choice> {
        let today = self.today();
        let choice = |icon, text: String, value: Value| Choice {
            glyph: Glyph::Icon(icon),
            on: holds == Holds::Date && e.value == value && !value.is_null(),
            text,
            value,
            new: false,
        };
        let day = |name: &str, d: NaiveDate| {
            let text = format!("{name}, {}", self.say_day(d));
            choice(&icons::CALENDAR, text, json!(d))
        };
        if holds == Holds::Date && (e.untouched() || e.text.text.trim().is_empty()) {
            let ahead = |n| today.checked_add_days(chrono::Days::new(n));
            let monday = 7 - u64::from(today.weekday().num_days_from_monday());
            let days = [
                (t!("time.today"), Some(today)),
                (t!("lists.tomorrow"), ahead(1)),
                (t!("time.next_week"), ahead(monday)),
                (t!("crm_table.in_a_month"), ahead(30)),
            ];
            let days = days.into_iter().filter_map(|(name, d)| Some(day(name, d?)));
            let none = (!e.value.is_null())
                .then(|| choice(&icons::X, t!("linear-edit.no_day").into(), Value::Null));
            return days.chain(none).collect();
        }
        let read = crm_field::read_day(&e.text.text, today);
        let name = |d: NaiveDate| worded(&d.format("%A").to_string()).into_owned();
        read.map(|d| day(&name(d), d)).into_iter().collect()
    }
    /// The change that what stands in the field makes, or why it means nothing.
    pub fn typed(&self, field: &Known, e: &Entry) -> Result<Value, Unfit> {
        let holds = field.holds();
        // A day that nobody touched is still the same moment.
        let same = matches!(holds, Holds::Date | Holds::Moment) && e.untouched();
        match picks(holds) || same {
            true => Ok(crm_field::patch(&field.name(), e.value.clone())),
            false => self.field_read(field, &e.text.text),
        }
    }
}
impl Entry {
    /// All of the words are selected, so typing puts something else there.
    pub fn new(field: &str, text: String, value: Value) -> Self {
        let mut edit = TextEdit::new(text.clone());
        (edit.anchor, edit.focus) = (0, edit.text.len());
        Entry {
            field: field.into(),
            text: edit,
            was: text,
            value,
            ..Entry::default()
        }
    }
    /// It still says what was there when somebody came.
    fn untouched(&self) -> bool {
        self.text.text == self.was
    }
    /// Picks one: it takes the place of the last, or comes and goes where there can be several.
    pub fn pick(&mut self, holds: Holds, value: Value) {
        if several(holds) && !value.is_null() {
            let mut all = self.value.as_array().cloned().unwrap_or_default();
            match all.iter().position(|v| *v == value) {
                Some(at) => drop(all.remove(at)),
                None => all.push(value),
            }
            self.value = json!(all);
        } else {
            self.value = value;
        }
        (self.at, self.wrong) = (0, None);
    }
}
