//! One value of a record while somebody types or picks it, in a cell of a list and in a form. What a
//! field holds decides how it is read and what is offered. No field is known by its name here.
use super::*;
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
/// The name of what a field points at.
pub fn points_at(db: &Db, what: Points, id: Id) -> Option<String> {
    let text = id.to_string();
    Some(match what {
        Points::Person => {
            let who = db.person_of(Some(id));
            (!who.is_empty()).then(|| db.name(&who).to_owned())?
        }
        Points::Company => db.company(&text)?.name.clone(),
        Points::Contact => db.contact(&text)?.name.clone(),
        Points::Deal => db.deal(&text)?.name.clone(),
        Points::Project => {
            let name = db.project_called(&json!(text));
            db.project(&name)?.name.clone()
        }
        Points::Label => {
            let mut all = db.labels.iter();
            all.find(|l| wire_id(&l.id) == id)?.name.clone()
        }
        Points::Pipeline => db.pipeline(&id)?.name.clone(),
        Points::Stage => {
            let mut all = db.pipelines.iter().flat_map(|p| &p.is.stages);
            all.find(|s| s.id == id)?.name.to_string()
        }
    })
}

/// A word that is looked up by a name that only the program knows, like one of a field.
fn word(key: &str) -> &'static str {
    let key = zack_i18n::Key::named(zack_i18n::KEYS, key);
    zack_i18n::I18N.text_in(zack_i18n::now(), key)
}
pub fn field_name<'a>(field: &Known<'a>) -> &'a str {
    match field {
        Known::Builtin(b) => word(b.word),
        Known::Own(f) => &f.name,
    }
}
pub fn option_name(field: &Known, key: &str) -> String {
    match field {
        Known::Builtin(b) => word(&format!("{}_{key}", b.word)).into(),
        Known::Own(f) => {
            let mut all = f.options.iter().flatten();
            let found = all.find(|o| &*o.key == key);
            found.map_or(key, |o| &o.name).to_owned()
        }
    }
}
fn yesno(yes: bool) -> &'static str {
    if yes {
        t!("crm_table.yes")
    } else {
        t!("screens.no")
    }
}

// ── Money and days ─────────────────────────────────────────────────────────

fn sign(currency: &str) -> &str {
    match currency {
        "EUR" => "€",
        "USD" => "$",
        "GBP" => "£",
        other => other,
    }
}
fn with_sign(number: String, currency: &str) -> String {
    let sign = sign(currency);
    match zack_i18n::now() {
        0 if sign.chars().count() == 1 => match number.strip_prefix('-') {
            Some(number) => format!("-{sign}{number}"),
            None => format!("{sign}{number}"),
        },
        0 => format!("{sign} {number}"),
        _ => format!("{number} {sign}"),
    }
}
/// "€4,200" or "€4,200.50", in German "4.200 €".
pub fn cash(cents: i64, currency: &str) -> String {
    let (thousands, point) = match zack_i18n::now() {
        0 => (',', '.'),
        _ => ('.', ','),
    };
    let whole = (cents.unsigned_abs() / 100).to_string();
    let mut text = String::from(if cents < 0 { "-" } else { "" });
    for (n, c) in whole.chars().enumerate() {
        if n > 0 && (whole.len() - n).is_multiple_of(3) {
            text.push(thousands);
        }
        text.push(c);
    }
    let rest = cents.unsigned_abs() % 100;
    if rest > 0 {
        text += &format!("{point}{rest:02}");
    }
    with_sign(text, currency)
}
/// The same where there is little room: "€42k", "42k €".
pub fn brief_cash(cents: i64, currency: &str) -> String {
    let units = cents as f64 / 100.0;
    let (number, unit) = match units.abs() {
        n if n >= 999_500.0 => (units / 1e6, t!("crm_table.million")),
        n if n >= 1000.0 => (units / 1e3, "k"),
        _ => return cash(cents / 100 * 100, currency),
    };
    // One digit behind the point, as long as it says something.
    let mut text = if number.abs() < 9.95 {
        format!("{number:.1}")
    } else {
        format!("{number:.0}")
    };
    if let Some(whole) = text.strip_suffix(".0") {
        text = whole.into();
    }
    if zack_i18n::now() != 0 {
        text = text.replace('.', ",");
    }
    with_sign(text + unit, currency)
}
/// Reads "4200", "4.200,50", "4,200.50", "4.2k" and "€ 12 000". The currency if one stands there.
pub fn read_cash(text: &str) -> Option<(i64, Option<String>)> {
    let mut currency = None;
    let mut rest = text.trim().to_uppercase();
    for (sign, code) in [("€", "EUR"), ("$", "USD"), ("£", "GBP")] {
        if rest.contains(sign) {
            rest = rest.replace(sign, "");
            currency = Some(code.to_owned());
        }
    }
    let is_code = |w: &str| w.len() == 3 && w != "TSD" && w != "MIO" && zack_proto::is_currency(w);
    let code = rest.split_whitespace().find(|w| is_code(w));
    if let Some(code) = code.map(str::to_owned) {
        rest = rest.replacen(&code, "", 1);
        currency = Some(code);
    }
    let mut rest: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
    let mut times = 1.0;
    for (unit, by) in [("TSD.", 1e3), ("TSD", 1e3), ("K", 1e3)]
        .into_iter()
        .chain([("MIO.", 1e6), ("MIO", 1e6), ("M", 1e6)])
    {
        if let Some(number) = rest.strip_suffix(unit) {
            (rest, times) = (number.to_owned(), by);
            break;
        }
    }
    let cents = (read_number(&rest)? * times * 100.0).round();
    (cents.abs() < 9e15).then_some((cents as i64, currency))
}
/// Both ways to write a number are read, whatever the language: "1.234,5" and "1,234.5".
pub fn read_number(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let last = text.rfind(['.', ',']);
    let plain = match last {
        None => text.clone(),
        Some(at) => {
            let (head, tail) = (&text[..at], &text[at + 1..]);
            let sign = &text[at..=at];
            let both = head.contains(['.', ',']) && !head.contains(sign);
            // One sign before exactly three digits separates thousands, and so does one that repeats.
            let thousands = !both
                && (head.contains(sign) || tail.len() == 3 && !matches!(head, "" | "0" | "-0"));
            let head = head.replace(['.', ','], "");
            if !digits(tail) {
                return None;
            }
            match thousands {
                true => format!("{head}{tail}"),
                false => format!("{head}.{tail}"),
            }
        }
    };
    let number = plain.strip_prefix('-').unwrap_or(&plain);
    let shaped = number.chars().any(|c| c.is_ascii_digit())
        && number.chars().all(|c| c.is_ascii_digit() || c == '.');
    shaped.then(|| plain.parse().ok()).flatten()
}
fn write_number(n: f64) -> String {
    let text = n.to_string();
    match zack_i18n::now() {
        0 => text,
        _ => text.replace('.', ","),
    }
}
/// "Dec 22", with the year if it is another one.
pub fn day_words(day: NaiveDate, today: NaiveDate) -> String {
    let words = match day.year() == today.year() {
        true => "%b %-d",
        false => "%b %-d, %Y",
    };
    worded(&day.format(words).to_string()).into_owned()
}

// ── A value in words ───────────────────────────────────────────────────────

impl State {
    /// A value as it stands in a cell, for a screen reader and to start typing from.
    pub fn crm_words(&self, field: &Known, value: &Is, currency: &str) -> String {
        let db = &self.db;
        let points = match field.holds() {
            Holds::One(p) | Holds::Many(p) => Some(p),
            _ => None,
        };
        let name = |id: Id| points.and_then(|p| points_at(db, p, id));
        match value {
            Is::Nothing => String::new(),
            Is::Text(t) => t.to_string(),
            Is::Texts(all) => all.join(", "),
            Is::Number(n) => match field.holds() {
                Holds::Money => cash(*n as i64, currency),
                Holds::Percent => format!("{} %", write_number(*n)),
                _ => write_number(*n),
            },
            Is::Day(d) => day_words(*d, self.today()),
            Is::Moment(at) => worded(&self.day_of(*at)).into_owned(),
            Is::Yesno(yes) => yesno(*yes).into(),
            Is::Key(k) => option_name(field, k),
            Is::Keys(all) => {
                let all = all.iter().map(|k| option_name(field, k));
                all.collect::<Vec<_>>().join(", ")
            }
            Is::Id(id) => name(*id).unwrap_or_default(),
            Is::Ids(all) => {
                let all = all.iter().filter_map(|id| name(*id));
                all.collect::<Vec<_>>().join(", ")
            }
        }
    }
}

// ── Typing and picking ─────────────────────────────────────────────────────

/// Something that can be picked for a field.
#[derive(Clone, Debug)]
pub struct Choice {
    pub glyph: Glyph,
    pub text: String,
    /// Null takes away what is there.
    pub value: Value,
    pub on: bool,
    /// Does not exist yet and is made when it is picked.
    pub new: bool,
}
/// How many people, companies and deals are offered at once. Typing finds the rest.
const OFFERED: usize = 8;

/// A field with what is typed in it.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub field: String,
    pub text: TextEdit,
    /// What is chosen, as the protocol has it. Typed text counts only where nothing is picked from.
    pub value: Value,
    /// The offer that Enter takes.
    pub at: usize,
    /// Why what is typed cannot be saved.
    pub wrong: Option<&'static str>,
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
fn wire(value: &Is) -> Value {
    match value {
        Is::Nothing => Value::Null,
        Is::Text(t) => json!(t),
        Is::Texts(all) => json!(all),
        // A whole number is sent as one, or an amount in cents does not fit.
        Is::Number(n) if n.fract() == 0.0 => json!(*n as i64),
        Is::Number(n) => json!(n),
        Is::Day(d) => json!(d),
        Is::Moment(at) => json!(at),
        Is::Yesno(yes) => json!(yes),
        Is::Key(k) => json!(k),
        Is::Keys(all) => json!(all),
        Is::Id(id) => json!(id),
        Is::Ids(all) => json!(all),
    }
}
/// The fields of a save that set this one.
pub fn patch(field: &Known, value: Value) -> Value {
    match field {
        Known::Builtin(b) => json!({ b.name: value }),
        Known::Own(f) => json!({"fields": { &*f.key: value }}),
    }
}

impl State {
    /// A field to edit, with what the record has now.
    pub(super) fn entry(&self, field: &Known, value: &Is, currency: &str) -> Entry {
        let holds = field.holds();
        // What is picked shows its name beside the field, and the field is there to search.
        let text = match (holds, value) {
            _ if picks(holds) => String::new(),
            (Holds::Money, Is::Number(n)) => write_number(n / 100.0),
            (Holds::Percent, Is::Number(n)) => write_number(*n),
            _ => self.crm_words(field, value, currency),
        };
        let mut text = TextEdit::new(text);
        (text.anchor, text.focus) = (0, text.text.len());
        Entry {
            field: field.name().into_owned(),
            text,
            value: wire(value),
            ..Entry::default()
        }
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
        let db = &self.db;
        let asked = e.text.text.trim();
        let q = fold(asked);
        let holds = field.holds();
        let has = |v: &Value| match &e.value {
            Value::Array(all) => all.contains(v),
            one => one == v,
        };
        let choice = |glyph, text: &str, value: Value| Choice {
            on: has(&value),
            glyph,
            text: text.into(),
            value,
            new: false,
        };
        let fits = |name: &str| q.is_empty() || fold(name).contains(&q);
        let none = |out: &mut Vec<Choice>| {
            if q.is_empty() && !e.value.is_null() {
                out.push(choice(
                    Glyph::Icon(&icons::X),
                    t!("crm_table.none"),
                    Value::Null,
                ));
            }
        };
        let mut out = vec![];
        match holds {
            Holds::Yesno => {
                out.extend([true, false].map(|b| choice(Glyph::None, yesno(b), json!(b))));
                out.retain(|c| fits(&c.text));
            }
            Holds::Choice | Holds::Choices => {
                for key in field.options() {
                    let name = option_name(field, key);
                    if fits(&name) {
                        out.push(choice(Glyph::None, &name, json!(key)));
                    }
                }
                // Who sees a record is always one of the two.
                if holds == Holds::Choice && field.name() != "scope" {
                    none(&mut out);
                }
            }
            Holds::One(Points::Person) | Holds::Many(Points::Person) => {
                let people = db.who.iter().filter(|w| w.human && !w.gone);
                for w in people.filter(|w| fits(&w.name)) {
                    let id = json!(wire_id(&db.lasting_person(&w.id)));
                    out.push(choice(Glyph::Badge(w.id.clone()), &w.name, id));
                }
                none(&mut out);
            }
            Holds::One(Points::Stage) => {
                let all: Vec<_> = db.open_pipelines().collect();
                for p in &all {
                    for stage in p.stages.iter().filter(|s| fits(&s.name)) {
                        let name = match all.len() {
                            1 => stage.name.to_string(),
                            _ => format!("{}: {}", p.name, &*stage.name),
                        };
                        out.push(choice(stage_glyph(stage.kind), &name, json!(stage.id)));
                    }
                }
            }
            Holds::One(Points::Pipeline) | Holds::Many(Points::Pipeline | Points::Stage) => {
                for p in db.open_pipelines().filter(|p| fits(&p.name)) {
                    out.push(choice(Glyph::None, &p.name, json!(p.is.id)));
                }
            }
            Holds::One(Points::Project) | Holds::Many(Points::Project) => {
                for p in db.projects.iter().filter(|p| fits(&p.name)) {
                    let id = json!(wire_id(&db.lasting_project(&p.id)));
                    out.push(choice(Glyph::Bead(p.bead), &p.name, id));
                }
                none(&mut out);
            }
            Holds::One(Points::Label) | Holds::Many(Points::Label) => {
                for l in db.labels.iter().filter(|l| fits(&l.name)) {
                    out.push(choice(Glyph::None, &l.name, json!(wire_id(&l.id))));
                }
            }
            Holds::One(what) | Holds::Many(what) => {
                let name = |id: &Value| {
                    let id = id.as_str().and_then(|id| id.parse().ok())?;
                    points_at(db, what, id)
                };
                // First what is there, to take it away again.
                let there = match &e.value {
                    Value::Array(all) => &all[..],
                    Value::Null => &[],
                    one => std::slice::from_ref(one),
                };
                let icon = Glyph::Icon(match what {
                    Points::Company => &icons::COMPANY,
                    Points::Deal => &icons::DEAL,
                    _ => &icons::USER,
                });
                for id in there {
                    if let Some(name) = name(id).filter(|n| fits(n)) {
                        out.push(choice(icon.clone(), &name, id.clone()));
                    }
                }
                let of = match what {
                    Points::Company => CrmKind::Company,
                    Points::Deal => CrmKind::Deal,
                    _ => CrmKind::Contact,
                };
                let shared = self.names_shared();
                let hidden = |id: &str| shared && self.is_private(&RecordId::new(of, id));
                let mut add = |id: &str, name: &str| {
                    if fits(name) && !there.contains(&json!(wire_id(id))) && !hidden(id) {
                        out.push(choice(icon.clone(), name, json!(wire_id(id))));
                    }
                    out.len() < OFFERED + there.len()
                };
                match what {
                    Points::Company => db.companies.iter().all(|c| add(&c.id, &c.name)),
                    Points::Deal => db.deals.iter().all(|d| add(&d.id, &d.name)),
                    _ => db.contacts.iter().all(|c| add(&c.id, &c.name)),
                };
                let same = |c: &Choice| fold(&c.text) == q;
                let kind = match what {
                    Points::Company => Some(CrmKind::Company),
                    Points::Contact => Some(CrmKind::Contact),
                    _ => None,
                };
                if kind.is_some() && !q.is_empty() && !out.iter().any(same) {
                    out.push(Choice {
                        new: true,
                        ..choice(
                            Glyph::Icon(&icons::PLUS),
                            &t!("crm_table.add_named", name = asked),
                            json!(asked),
                        )
                    });
                }
            }
            Holds::Date | Holds::Moment => {
                let today = self.today();
                let day = |text: String, day: NaiveDate| {
                    let value = json!(day);
                    Choice {
                        on: holds == Holds::Date && e.value == value,
                        ..choice(Glyph::Icon(&icons::CALENDAR), &text, value)
                    }
                };
                if holds == Holds::Date && untouched(e) {
                    let ahead = |n| today.checked_add_days(chrono::Days::new(n));
                    let monday = 7 - u64::from(today.weekday().num_days_from_monday());
                    let days = [
                        (t!("time.today"), Some(today)),
                        (t!("lists.tomorrow"), ahead(1)),
                        (t!("time.next_week"), ahead(monday)),
                        (t!("crm_table.in_a_month"), ahead(30)),
                    ];
                    for (text, d) in days {
                        out.extend(d.map(|d| day(format!("{text}, {}", day_words(d, today)), d)));
                    }
                    if !e.value.is_null() {
                        let icon = Glyph::Icon(&icons::X);
                        out.push(choice(icon, t!("linear-edit.no_day"), Value::Null));
                    }
                } else if let Some(d) = contacts::day(asked, today) {
                    let words = worded(&d.format("%A").to_string()).into_owned();
                    out.push(day(format!("{words}, {}", day_words(d, today)), d));
                }
            }
            _ => {}
        }
        out
    }
    /// What the typed words mean for a field that is typed. `Err` says why they mean nothing.
    pub fn typed(&self, field: &Known, e: &Entry) -> Result<Value, &'static str> {
        let text = e.text.text.trim();
        let holds = field.holds();
        if picks(holds) {
            return Ok(e.value.clone());
        }
        if text.is_empty() {
            return match (field.name().as_ref(), holds) {
                ("name" | "title", _) => Err(t!("crm_table.needs_a_name")),
                ("currency", _) => Err(t!("crm_table.three_letters")),
                (_, Holds::Texts) => Ok(json!([])),
                _ => Ok(Value::Null),
            };
        }
        let whole = |n: Option<f64>| match n {
            Some(n) if n.fract() == 0.0 => Ok(json!(n as i64)),
            Some(n) if matches!(field, Known::Own(_)) => Ok(json!(n)),
            _ => Err(t!("crm_table.no_number")),
        };
        match holds {
            Holds::Money => match read_cash(text) {
                Some((cents, _)) => Ok(json!(cents)),
                None => Err(t!("crm_table.no_amount")),
            },
            Holds::Number => whole(read_number(text)),
            Holds::Percent => {
                let n = read_number(text.trim_end_matches('%'));
                whole(n.filter(|n| (0.0..=100.0).contains(n)))
            }
            Holds::Date => match contacts::day(text, self.today()) {
                Some(day) => Ok(json!(day)),
                // Nobody touched it, and it shows a day in a way that is only read by people.
                None if untouched(e) => Ok(e.value.clone()),
                None => Err(t!("crm_table.no_day_that")),
            },
            Holds::Moment => {
                if untouched(e) {
                    return Ok(e.value.clone());
                }
                let (day, time) = match text.rsplit_once(' ') {
                    Some((day, time)) if time.contains(':') => (day, time),
                    _ => (text, "0:00"),
                };
                let day = contacts::day(day, self.today());
                let time = chrono::NaiveTime::parse_from_str(time, "%H:%M").ok();
                let at = day.zip(time).map(|(d, t)| {
                    let at = zack_proto::phrase::local(&chrono::Local, d, t);
                    json!(at.format("%Y-%m-%dT%H:%M:%SZ").to_string())
                });
                at.ok_or(t!("crm_table.no_day_that"))
            }
            Holds::Mail if !is_mail(text) => Err(t!("crm_table.no_address")),
            Holds::Texts => {
                let all = text.split([',', ';', ' ']).map(str::trim);
                let all: Vec<_> = all.filter(|t| !t.is_empty()).collect();
                let mails = field.name() == "emails";
                match mails && !all.iter().all(|t| is_mail(t)) {
                    true => Err(t!("crm_table.no_address")),
                    false => Ok(json!(all)),
                }
            }
            _ if field.name() == "currency" => {
                let code = text.to_uppercase();
                match zack_proto::is_currency(&code) {
                    true => Ok(json!(code)),
                    false => Err(t!("crm_table.three_letters")),
                }
            }
            _ => Ok(json!(text)),
        }
    }
}
/// It still says what was there when somebody came, all of it selected.
fn untouched(e: &Entry) -> bool {
    let text = &e.text;
    text.text.trim().is_empty()
        || text.anchor == 0 && text.focus == text.text.len() && !e.value.is_null()
}
pub fn is_mail(text: &str) -> bool {
    let two = text.split_once('@');
    two.is_some_and(|(who, at)| !who.is_empty() && at.contains('.') && !at.contains(['@', ' ']))
}
pub fn stage_glyph(kind: StageKind) -> Glyph {
    match kind {
        StageKind::Open => Glyph::None,
        StageKind::Won => Glyph::Icon(&icons::CHECK),
        StageKind::Lost => Glyph::Icon(&icons::X),
    }
}
impl Entry {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_read_the_way_people_write_it() {
        let read = |t: &str| read_cash(t).map(|(cents, code)| (cents, code.unwrap_or_default()));
        for (text, cents, code) in [
            ("4200", 420_000, ""),
            ("4.200", 420_000, ""),
            ("4,200", 420_000, ""),
            ("4.200,50", 420_050, ""),
            ("4,200.50", 420_050, ""),
            ("1.234.567", 123_456_700, ""),
            ("12 000 €", 1_200_000, "EUR"),
            ("$99.90", 9990, "USD"),
            ("4.2k", 420_000, ""),
            ("1,5 Mio.", 150_000_000, ""),
            ("300 chf", 30_000, "CHF"),
            ("0,500", 50, ""),
            ("-20", -2000, ""),
        ] {
            assert_eq!(read(text), Some((cents, code.into())), "{text}");
        }
        for text in ["", "Website", "3 Terminals", "1.2.3x", "€", "12-13"] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn an_amount_is_short_where_there_is_little_room() {
        let brief = |units: i64| brief_cash(units * 100, "EUR");
        assert_eq!(
            [0, 950, 4200, 42_000, 999_400, 1_250_000].map(brief),
            ["€0", "€950", "€4.2k", "€42k", "€999k", "€1.2M"]
        );
        assert_eq!(cash(420_050, "EUR"), "€4,200.50");
        assert_eq!(cash(-1_234_500, "CHF"), "CHF -12,345");
    }
}
