//! What the rules of a view mean. [`Plan`] reads them once: every "this week", `me` and text becomes
//! a plain [`Test`] with its values. The app asks the plan about records in memory, and
//! `zack_core::crm::query` writes the same plan as SQL, so both mean the same.
//!
//! - One group has to fit, and in it every rule. A group without a rule says nothing.
//! - What is empty fits only `empty`, also when a rule is negative, unless it has `or_empty`.
//! - Texts are compared as [`fold`] writes them: "Müller" is "MULLER".
//! - A field with several values fits if one of them does. A negative rule wants none of them.
//! - Days are those of whoever looks, weeks begin on Monday, both ends belong to a range.
//! - Empty comes last, whichever way a list is sorted, and equal ones stand by their id.
use crate::crm_fields::{self, Holds, Known, Points};
use crate::*;
use chrono::{Datelike, Days, Months, TimeDelta, TimeZone};
use std::borrow::Cow;
use std::cmp::Ordering;
use unicode_normalization::UnicodeNormalization;

/// The clock of whoever looks. Every time zone of `chrono` is one, `chrono::Local` too.
pub trait Zone {
    fn day(&self, at: Time) -> Date;
    /// The moment at which a day begins.
    fn start(&self, day: Date) -> Time;
}
impl<Z: TimeZone> Zone for Z {
    fn day(&self, at: Time) -> Date {
        at.with_timezone(self).date_naive()
    }
    fn start(&self, day: Date) -> Time {
        // In a few places the clock jumps at midnight. Then the day begins when it goes on, and
        // where midnight comes twice, with the second one. Postgres sees it the same way.
        (0..4)
            .filter_map(|hour| day.and_hms_opt(hour, 0, 0))
            .find_map(|at| self.from_local_datetime(&at).latest())
            .map_or_else(
                || day.and_time(chrono::NaiveTime::MIN).and_utc(),
                |at| at.with_timezone(&chrono::Utc),
            )
    }
}

/// What a rule or an order has to know from other records.
pub trait Others {
    /// The name of what a field points at, to sort by it.
    fn name(&self, what: Points, id: Id) -> Option<String>;
    /// `next_task` of any kind: the first due day of the open tasks about it, as a `Day`. `contacts`
    /// of a company: how many there are. `open` and `won` of a company: the sum of its deals in cents,
    /// of the currency with the largest one, and nothing without a deal that has an amount.
    /// Archived records and those that the viewer cannot see never count.
    fn computed(&self, of: CrmKind, field: &str, id: Id) -> Value<'_>;
}
/// Knows nothing.
impl Others for () {
    fn name(&self, _: Points, _: Id) -> Option<String> {
        None
    }
    fn computed(&self, _: CrmKind, _: &str, _: Id) -> Value<'_> {
        Value::Nothing
    }
}

/// Whoever looks, when, and at what.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub me: Id,
    pub now: Time,
    pub zone: &'a dyn Zone,
    pub fields: &'a [Field],
    pub pipelines: &'a [Pipeline],
    pub others: &'a dyn Others,
}

#[derive(Debug, Clone, Copy)]
pub enum Record<'a> {
    Contact(&'a Contact),
    Company(&'a Company),
    Deal(&'a Deal),
    Task(&'a Issue),
}
macro_rules! records {
    ($($kind:ident $of:ty),+) => {$(
        impl<'a> From<&'a $of> for Record<'a> {
            fn from(record: &'a $of) -> Self {
                Self::$kind(record)
            }
        }
    )+};
}
records!(Contact Contact, Company Company, Deal Deal, Task Issue);

/// What a record has in a field.
#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Nothing,
    Text(Cow<'a, str>),
    Texts(&'a [String]),
    Number(f64),
    Day(Date),
    Moment(Time),
    Yesno(bool),
    /// The key of an option.
    Key(&'a str),
    Keys(Vec<&'a str>),
    Id(Id),
    Ids(&'a [Id]),
}
impl Value<'_> {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Nothing => true,
            Self::Text(t) => t.is_empty(),
            Self::Texts(all) => all.is_empty(),
            Self::Keys(all) => all.is_empty(),
            Self::Ids(all) => all.is_empty(),
            _ => false,
        }
    }
}
fn text(t: &Option<String>) -> Value<'_> {
    t.as_deref()
        .map_or(Value::Nothing, |t| Value::Text(t.into()))
}
fn texts(t: &Option<Vec<String>>) -> Value<'_> {
    Value::Texts(t.as_deref().unwrap_or_default())
}
fn id<'a>(id: Option<Id>) -> Value<'a> {
    id.map_or(Value::Nothing, Value::Id)
}
fn ids(all: &Option<Vec<Id>>) -> Value<'_> {
    Value::Ids(all.as_deref().unwrap_or_default())
}
fn day<'a>(day: Option<Date>) -> Value<'a> {
    day.map_or(Value::Nothing, Value::Day)
}
fn at<'a>(at: Option<Time>) -> Value<'a> {
    at.map_or(Value::Nothing, Value::Moment)
}

/// The stage a deal is in. `None` while its pipeline has not arrived.
pub fn stage<'a>(deal: &Deal, pipelines: &'a [Pipeline]) -> Option<&'a DealStage> {
    let pipeline = pipelines.iter().find(|p| p.id == deal.pipeline)?;
    pipeline.stages.iter().find(|s| s.id == deal.stage)
}
/// Percent: its own, or else the one of its stage.
pub fn probability(deal: &Deal, pipelines: &[Pipeline]) -> Option<u8> {
    let own = deal.probability;
    own.or_else(|| Some(stage(deal, pipelines)?.probability))
}
/// Whole cents of what it is worth, times how likely it is. Rounded once for each deal and exact, as
/// `deal_weighted` does it in SQL.
pub fn weighted(deal: &Deal, pipelines: &[Pipeline]) -> Option<i64> {
    let all = i128::from(deal.cents?) * i128::from(probability(deal, pipelines)?);
    let whole = (all.abs() + 50) / 100 * all.signum();
    i64::try_from(whole).ok()
}
/// Whole days since it came to its stage.
pub fn stage_days(deal: &Deal, now: Time) -> i64 {
    (now - deal.stage_since).num_days().max(0)
}
/// An open deal stands still when nothing happened with it for as many days as its stage allows:
/// neither a move nor anything on its timeline.
pub fn stale(deal: &Deal, pipelines: &[Pipeline], now: Time) -> bool {
    let since = deal
        .last
        .map_or(deal.stage_since, |l| l.max(deal.stage_since));
    stage(deal, pipelines).is_some_and(|s| {
        let most = s.stale_days.map(|days| chrono::Duration::days(days.into()));
        s.kind == StageKind::Open && most.is_some_and(|most| now - since >= most)
    })
}
/// The stages in the order of their pipelines.
pub fn stages(pipelines: &[Pipeline]) -> impl Iterator<Item = &DealStage> {
    let mut all: Vec<&Pipeline> = pipelines.iter().collect();
    all.sort_by(|a, b| {
        let first = a.archived.cmp(&b.archived);
        first
            .then(a.position.total_cmp(&b.position))
            .then(a.id.cmp(&b.id))
    });
    all.into_iter().flat_map(|p| &p.stages)
}

impl<'a> Record<'a> {
    pub fn kind(self) -> CrmKind {
        match self {
            Self::Contact(_) => CrmKind::Contact,
            Self::Company(_) => CrmKind::Company,
            Self::Deal(_) => CrmKind::Deal,
            Self::Task(_) => CrmKind::Task,
        }
    }
    pub fn id(self) -> Id {
        match self {
            Self::Contact(r) => r.id,
            Self::Company(r) => r.id,
            Self::Deal(r) => r.id,
            Self::Task(r) => r.id,
        }
    }
    /// What it has in a field of its own kind.
    pub fn value(self, field: Known<'_>, seen: &Seen<'a>) -> Value<'a> {
        match field {
            Known::Own(field) => {
                let all = match self {
                    Self::Contact(r) => &r.fields,
                    Self::Company(r) => &r.fields,
                    Self::Deal(r) => &r.fields,
                    Self::Task(_) => &None,
                };
                let value = all.as_ref().and_then(|all| all.get(&field.key));
                value.map_or(Value::Nothing, |v| own(field.r#type, v))
            }
            Known::Builtin(b) if b.computed && !matches!(self, Self::Deal(_)) => {
                seen.others.computed(self.kind(), b.name, self.id())
            }
            Known::Builtin(b) => {
                // The options of the list stand in the order of the enums, a test sees to that.
                let key = |n: Option<usize>| {
                    let key = n.and_then(|n| b.options.get(n));
                    key.map_or(Value::Nothing, |k| Value::Key(k))
                };
                match self {
                    Self::Contact(r) => contact(r, b.name, key),
                    Self::Company(r) => company(r, b.name, key),
                    Self::Deal(r) => deal(r, b.name, key, seen),
                    Self::Task(r) => task(r, b.name, key),
                }
            }
        }
    }
}
/// A value that does not fit the type is none. That happens when somebody changes the type.
fn own(of: FieldType, value: &FieldValue) -> Value<'_> {
    use FieldType as T;
    match (of, value) {
        (T::Yesno, FieldValue::Yesno(b)) => Value::Yesno(*b),
        (T::Number | T::Money | T::Percent, FieldValue::Number(n)) => Value::Number(*n),
        (T::Text | T::Long | T::Mail | T::Phone | T::Link, FieldValue::Text(t)) => {
            Value::Text((&**t).into())
        }
        (T::Date, FieldValue::Text(t)) => day(crm_fields::day(t)),
        (T::Moment, FieldValue::Text(t)) => at(crm_fields::moment(t)),
        (T::Choice, FieldValue::Text(t)) if !t.is_empty() => Value::Key(t),
        (T::Choices, FieldValue::Many(all)) => Value::Keys(all.iter().map(|k| &**k).collect()),
        (T::Person, FieldValue::Text(t)) => {
            let one: Option<Id> = t.parse().ok();
            id(one.filter(|id| id.to_string() == **t))
        }
        _ => Value::Nothing,
    }
}
fn contact<'a>(r: &'a Contact, name: &str, key: impl Fn(Option<usize>) -> Value<'a>) -> Value<'a> {
    match name {
        "name" => Value::Text((&*r.name).into()),
        "role" => text(&r.role),
        "companies" => ids(&r.companies),
        "company" => text(&r.company),
        "email" => text(&r.email),
        "emails" => texts(&r.emails),
        "phone" => text(&r.phone),
        "mobile" => text(&r.mobile),
        "owner" => id(r.owner),
        "lifecycle" => key(r.lifecycle.map(|l| l as usize)),
        "lead" => key(r.lead.map(|l| l as usize)),
        "last" => at(r.last),
        "contacted" => at(r.contacted),
        "next_step" => text(&r.next_step),
        "next_on" => day(r.next_on),
        "labels" => ids(&r.labels),
        "project" => id(r.project),
        "website" => text(&r.website),
        "linkedin" => text(&r.linkedin),
        "address" => text(&r.address),
        "zip" => text(&r.zip),
        "city" => text(&r.city),
        "country" => text(&r.country),
        "no_mail" => Value::Yesno(r.no_mail == Some(true)),
        "source" => text(&r.source),
        "created" => at(r.created),
        "creator" => Value::Id(r.creator),
        "scope" => key(Some(r.scope as usize)),
        _ => Value::Nothing,
    }
}
fn company<'a>(r: &'a Company, name: &str, key: impl Fn(Option<usize>) -> Value<'a>) -> Value<'a> {
    match name {
        "name" => Value::Text((&*r.name).into()),
        "domain" => text(&r.domain),
        "domains" => texts(&r.domains),
        "phone" => text(&r.phone),
        "owner" => id(r.owner),
        "lifecycle" => key(r.lifecycle.map(|l| l as usize)),
        "lead" => key(r.lead.map(|l| l as usize)),
        "industry" => text(&r.industry),
        "size" => r.size.map_or(Value::Nothing, |n| Value::Number(n.into())),
        "last" => at(r.last),
        "contacted" => at(r.contacted),
        "labels" => ids(&r.labels),
        "parent" => id(r.parent),
        "website" => text(&r.website),
        "linkedin" => text(&r.linkedin),
        "address" => text(&r.address),
        "zip" => text(&r.zip),
        "city" => text(&r.city),
        "country" => text(&r.country),
        "about" => text(&r.about),
        "source" => text(&r.source),
        "created" => Value::Moment(r.created),
        "creator" => Value::Id(r.creator),
        "scope" => key(Some(r.scope as usize)),
        _ => Value::Nothing,
    }
}
/// `None` is the priority of what has none.
fn urgency(priority: Option<Priority>) -> Option<usize> {
    priority
        .filter(|p| *p != Priority::None)
        .map(|p| p as usize)
}
fn deal<'a>(
    r: &'a Deal,
    name: &str,
    key: impl Fn(Option<usize>) -> Value<'a>,
    seen: &Seen<'a>,
) -> Value<'a> {
    let number = |n: Option<f64>| n.map_or(Value::Nothing, Value::Number);
    let cents = r.cents.map(|c| c as f64);
    match name {
        "name" => Value::Text((&*r.name).into()),
        "stage" => Value::Id(r.stage),
        "cents" => number(cents),
        "currency" => Value::Text((&*r.currency).into()),
        "close_on" => day(r.close_on),
        "owner" => id(r.owner),
        "companies" => ids(&r.companies),
        "contacts" => ids(&r.contacts),
        "pipeline" => Value::Id(r.pipeline),
        "state" => key(stage(r, seen.pipelines).map(|s| s.kind as usize)),
        "priority" => key(urgency(r.priority)),
        "kind" => key(r.kind.map(|k| k as usize)),
        "probability" => number(probability(r, seen.pipelines).map(f64::from)),
        "weighted" => number(weighted(r, seen.pipelines).map(|c| c as f64)),
        "stage_since" => Value::Moment(r.stage_since),
        "stage_days" => Value::Number(stage_days(r, seen.now) as f64),
        "stale" => Value::Yesno(stale(r, seen.pipelines, seen.now)),
        "closed" => at(r.closed),
        "last" => at(r.last),
        "contacted" => at(r.contacted),
        "next" => text(&r.next),
        "about" => text(&r.about),
        "reason" => text(&r.reason),
        "labels" => ids(&r.labels),
        "project" => id(r.project),
        "source" => text(&r.source),
        "created" => Value::Moment(r.created),
        "creator" => Value::Id(r.creator),
        "scope" => key(Some(r.scope as usize)),
        "position" => Value::Number(r.position),
        _ => seen.others.computed(CrmKind::Deal, name, r.id),
    }
}
fn task<'a>(r: &'a Issue, name: &str, key: impl Fn(Option<usize>) -> Value<'a>) -> Value<'a> {
    let about = |of: fn(&About) -> &[Id]| Value::Ids(r.about.as_ref().map_or(&[], of));
    match name {
        "title" => Value::Text((&*r.title).into()),
        "status" => key(Some(r.status as usize)),
        "task" => key(r.task.map(|t| t as usize)),
        "priority" => key(urgency(r.priority)),
        "due_on" => day(r.due_on),
        "due_time" => text(&r.due_time),
        "planned_on" => day(r.planned_on),
        "assignee" => id(r.assignee),
        "about.contacts" => about(About::contacts),
        "about.companies" => about(About::companies),
        "about.deals" => about(About::deals),
        "project" => id(r.project),
        "labels" => ids(&r.labels),
        "number" => Value::Number(r.number.into()),
        "body" => text(&r.body),
        "updated_at" => Value::Moment(r.updated_at),
        "creator" => Value::Id(r.creator),
        "scope" => key(r.scope.map(|s| s as usize)),
        _ => Value::Nothing,
    }
}
/// Those of the fields that are still empty: what somebody has to fill in before a deal can go to a
/// stage. A field that was removed or switched off stops nobody.
pub fn missing<'n>(
    needs: impl IntoIterator<Item = &'n str>,
    record: Record<'_>,
    seen: &Seen<'_>,
) -> Vec<&'n str> {
    let open = |name: &&str| {
        crm_fields::find(record.kind(), name, seen.fields)
            .filter(|f| !matches!(f, Known::Own(f) if f.archived))
            .is_some_and(|f| record.value(f, seen).is_empty())
    };
    needs.into_iter().filter(open).collect()
}

/// Letters that no accent makes, with what they are read as. `query` hands them to Postgres.
pub const LETTERS: (&str, &str) = ("łøđħŧıς", "lodhtiσ");
/// A text as it is compared and sorted: small letters without the marks on them. It does not matter
/// either whether an umlaut is one sign or two, as in the names of files on a Mac.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let small = text.chars().flat_map(char::to_lowercase);
    let mut out = String::with_capacity(text.len());
    for c in small.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)) {
        match LETTERS.0.chars().position(|l| l == c) {
            _ if c == 'ß' => out.push_str("ss"),
            Some(n) => out.extend(LETTERS.1.chars().nth(n)),
            None => out.push(c),
        }
    }
    out
}

/// Why a rule or an order cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub field: String,
    pub what: What,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// There is no such field, or nobody can filter or sort by it.
    Field,
    /// Nobody can ask that of this field.
    Is,
    Value,
}

/// One rule with everything in it worked out.
#[derive(Debug, Clone, PartialEq)]
pub struct Test<'a> {
    pub field: Known<'a>,
    /// What is empty fits.
    pub or_empty: bool,
    pub asks: Asks,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Asks {
    Empty,
    Filled,
    /// The whole text is one of these. Texts are folded.
    Same {
        not: bool,
        any: Vec<String>,
    },
    Contains {
        not: bool,
        any: Vec<String>,
    },
    Starts(Vec<String>),
    Number {
        not: bool,
        any: Vec<f64>,
    },
    More(f64),
    Less(f64),
    Between(f64, f64),
    Days {
        not: bool,
        days: Range,
    },
    Yesno(bool),
    /// The keys of options.
    Keys {
        not: bool,
        any: Vec<String>,
    },
    Ids {
        not: bool,
        any: Vec<Id>,
    },
}
/// Days, with the first one that is over it. The moments are where those two begin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub from: Option<Date>,
    pub to: Option<Date>,
    from_at: Option<Time>,
    to_at: Option<Time>,
}

/// The rules of a view and the words of a search, ready for any number of records.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan<'a> {
    pub of: CrmKind,
    /// One of these groups has to fit. Without a group everything does.
    pub any: Vec<Vec<Test<'a>>>,
    /// Each one, folded, stands in one of `searched`.
    pub words: Vec<String>,
    pub searched: Vec<Known<'a>>,
}
impl<'a> Plan<'a> {
    pub fn new(
        of: CrmKind,
        rules: Option<&Rules>,
        search: Option<&str>,
        seen: &Seen<'a>,
    ) -> Result<Self, Wrong> {
        let groups = rules
            .iter()
            .flat_map(|r| &r.any)
            .filter(|g| !g.all.is_empty());
        let any: Result<Vec<Vec<Test>>, Wrong> = groups
            .map(|g| g.all.iter().map(|r| test(of, r, seen)).collect())
            .collect();
        let words: Vec<String> = search
            .unwrap_or_default()
            .split_whitespace()
            .map(fold)
            .filter(|w| !w.is_empty())
            .collect();
        let searched = match words.is_empty() {
            true => vec![],
            false => {
                let mut all = crm_fields::all(of, seen.fields);
                all.retain(Known::searched);
                all
            }
        };
        Ok(Self {
            of,
            any: any?,
            words,
            searched,
        })
    }
    /// `record` is of the kind that the plan was made for.
    pub fn fits<'r>(&self, record: impl Into<Record<'r>>, seen: &Seen<'r>) -> bool {
        let record = record.into();
        let group = |all: &Vec<Test>| all.iter().all(|t| t.fits(&record.value(t.field, seen)));
        if !self.any.is_empty() && !self.any.iter().any(group) {
            return false;
        }
        if self.words.is_empty() {
            return true;
        }
        let mut said = String::new();
        for field in &self.searched {
            match record.value(*field, seen) {
                Value::Text(t) => said += &fold(&t),
                Value::Texts(all) => all.iter().for_each(|t| said += &(fold(t) + "\n")),
                _ => {}
            }
            said.push('\n');
        }
        self.words.iter().all(|w| said.contains(w.as_str()))
    }
}
/// Whether a record belongs to a view. For many records make one [`Plan`]. Rules that cannot be read
/// fit nothing: a list that shows too much would hide that.
pub fn fits<'r>(rules: &Rules, record: impl Into<Record<'r>>, seen: &Seen<'r>) -> bool {
    let record = record.into();
    Plan::new(record.kind(), Some(rules), None, seen).is_ok_and(|p| p.fits(record, seen))
}
/// Whether rules, an order and columns can be read, before a view with them is stored.
pub fn check(
    of: CrmKind,
    rules: Option<&Rules>,
    sort: Option<&[Sort]>,
    columns: Option<&[String]>,
    fields: &[Field],
) -> Result<(), Wrong> {
    let seen = Seen {
        me: Id::nil(),
        now: Time::UNIX_EPOCH,
        zone: &chrono::Utc,
        fields,
        pipelines: &[],
        others: &(),
    };
    Plan::new(of, rules, None, &seen)?;
    Order::new(of, sort, fields)?;
    let there = |name: &str| crm_fields::find(of, name, fields).is_some_and(|f| f.column());
    let wrong = columns.iter().copied().flatten().find(|name| !there(name));
    wrong.map_or(Ok(()), |name| {
        Err(Wrong {
            field: name.clone(),
            what: What::Field,
        })
    })
}

fn listed(value: &RuleValue) -> &[RuleValue] {
    match value {
        RuleValue::Many(all) => all,
        one => std::slice::from_ref(one),
    }
}
fn test<'a>(of: CrmKind, rule: &Rule, seen: &Seen<'a>) -> Result<Test<'a>, Wrong> {
    let wrong = |what| Wrong {
        field: rule.field.to_string(),
        what,
    };
    let field = crm_fields::find(of, &rule.field, seen.fields).filter(Known::filters);
    let field = field.ok_or(wrong(What::Field))?;
    if !field.holds().asks().contains(&rule.is) {
        return Err(wrong(What::Is));
    }
    let asks = match rule.is {
        Is::Empty => Some(Asks::Empty),
        Is::Filled => Some(Asks::Filled),
        is => asks(field, is, rule.value.as_ref(), seen),
    };
    Ok(Test {
        field,
        or_empty: rule.or_empty == Some(true),
        asks: asks.ok_or(wrong(What::Value))?,
    })
}
/// A rule with this question says everything without a value.
pub fn takes_nothing(is: Is) -> bool {
    use crate::Is::*;
    matches!(
        is,
        Empty
            | Filled
            | Today
            | ThisWeek
            | LastWeek
            | NextWeek
            | ThisMonth
            | LastMonth
            | NextMonth
            | ThisQuarter
            | LastQuarter
            | NextQuarter
            | ThisYear
    )
}
/// `None` if the value is not one for this field.
fn asks(field: Known<'_>, is: Is, value: Option<&RuleValue>, seen: &Seen<'_>) -> Option<Asks> {
    let given = value.map(listed).unwrap_or_default();
    let many = matches!(
        is,
        Is::AnyOf | Is::NoneOf | Is::Contains | Is::NotContains | Is::Starts
    );
    let count = match is {
        is if takes_nothing(is) => 0,
        Is::Between => 2,
        _ => 1,
    };
    if given.len() != count && !(many && !given.is_empty()) {
        return None;
    }
    let not = matches!(is, Is::IsNot | Is::NoneOf | Is::NotContains);
    let number = |v: &RuleValue| match v {
        RuleValue::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    };
    let word = |v: &RuleValue| match v {
        RuleValue::Text(t) => Some(t.to_string()).filter(|t| !t.is_empty()),
        _ => None,
    };
    match field.holds() {
        Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link | Holds::Texts => {
            let folded = |v| word(v).map(|t| fold(&t)).filter(|t| !t.is_empty());
            let any = given.iter().map(folded).collect::<Option<Vec<_>>>()?;
            Some(match is {
                Is::Contains | Is::NotContains => Asks::Contains { not, any },
                Is::Starts => Asks::Starts(any),
                _ => Asks::Same { not, any },
            })
        }
        Holds::Number | Holds::Money | Holds::Percent => {
            let any = given.iter().map(number).collect::<Option<Vec<_>>>()?;
            Some(match is {
                Is::More => Asks::More(any[0]),
                Is::Less => Asks::Less(any[0]),
                Is::Between => Asks::Between(any[0].min(any[1]), any[0].max(any[1])),
                _ => Asks::Number { not, any },
            })
        }
        Holds::Yesno => match given {
            [RuleValue::Yesno(b)] => Some(Asks::Yesno(*b != not)),
            _ => None,
        },
        Holds::Choice | Holds::Choices => {
            let any = given.iter().map(word).collect::<Option<Vec<_>>>()?;
            // An option of the team can be gone while a view still asks for it.
            let known = |k: &String| field.options().contains(&k.as_str());
            let fixed = matches!(field, Known::Builtin(_));
            (!fixed || any.iter().all(known)).then_some(Asks::Keys { not, any })
        }
        Holds::One(what) | Holds::Many(what) => {
            let one = |v| match word(v)?.as_str() {
                "me" if what == Points::Person => Some(seen.me),
                id => id.parse().ok(),
            };
            let any = given.iter().map(one).collect::<Option<Vec<_>>>()?;
            Some(Asks::Ids { not, any })
        }
        Holds::Date | Holds::Moment => {
            let days = days(is, given, seen)?;
            Some(Asks::Days { not, days })
        }
    }
}
fn days(is: Is, given: &[RuleValue], seen: &Seen<'_>) -> Option<Range> {
    let today = seen.zone.day(seen.now);
    let day = |n: usize| match given.get(n)? {
        RuleValue::Text(t) if **t == *"today" => Some(today),
        RuleValue::Text(t) => crm_fields::day(t),
        _ => None,
    };
    let count = || match given.first()? {
        RuleValue::Number(n) if n.fract() == 0.0 && (0.0..=36500.0).contains(n) => {
            Some(Days::new(*n as u64))
        }
        _ => None,
    };
    let next = |d: Date| d.checked_add_days(Days::new(1));
    // So many months from the first of this one, and `long` of them.
    let months = |first: u32, by: i32, long: u32| {
        let first = Date::from_ymd_opt(today.year(), first, 1)?;
        let first = match by {
            by if by < 0 => first.checked_sub_months(Months::new(by.unsigned_abs()))?,
            by => first.checked_add_months(Months::new(by.unsigned_abs()))?,
        };
        let end = first.checked_add_months(Months::new(long))?;
        Some((Some(first), Some(end)))
    };
    let week = |by: i64| {
        let monday = today - TimeDelta::days(today.weekday().num_days_from_monday().into());
        let monday = monday.checked_add_signed(TimeDelta::days(7 * by))?;
        Some((Some(monday), Some(monday.checked_add_days(Days::new(7))?)))
    };
    let quarter = today.month0() / 3 * 3 + 1;
    let number = matches!(given.first(), Some(RuleValue::Number(_)));
    let (from, to) = match is {
        Is::Is | Is::IsNot => (Some(day(0)?), Some(next(day(0)?)?)),
        // A number counts from today: more than so many days ago, or ahead.
        Is::Before if number => (None, Some(today.checked_sub_days(count()?)?)),
        Is::After if number => (Some(next(today.checked_add_days(count()?)?)?), None),
        Is::Before => (None, Some(day(0)?)),
        Is::After => (Some(next(day(0)?)?), None),
        Is::Between => {
            let (a, b) = (day(0)?, day(1)?);
            (Some(a.min(b)), Some(next(a.max(b))?))
        }
        // Today counts too: seven days ago is in the last seven days, in seven days in the next.
        Is::LastDays => (Some(today.checked_sub_days(count()?)?), Some(next(today)?)),
        Is::NextDays => (Some(today), Some(next(today.checked_add_days(count()?)?)?)),
        Is::Today => (Some(today), Some(next(today)?)),
        Is::ThisWeek => week(0)?,
        Is::LastWeek => week(-1)?,
        Is::NextWeek => week(1)?,
        Is::ThisMonth => months(today.month(), 0, 1)?,
        Is::LastMonth => months(today.month(), -1, 1)?,
        Is::NextMonth => months(today.month(), 1, 1)?,
        Is::ThisQuarter => months(quarter, 0, 3)?,
        Is::LastQuarter => months(quarter, -3, 3)?,
        Is::NextQuarter => months(quarter, 3, 3)?,
        Is::ThisYear => months(1, 0, 12)?,
        _ => return None,
    };
    let start = |d: Option<Date>| d.map(|d| seen.zone.start(d));
    Some(Range {
        from,
        to,
        from_at: start(from),
        to_at: start(to),
    })
}
fn within<T: PartialOrd>(value: T, from: Option<T>, to: Option<T>) -> bool {
    from.is_none_or(|f| value >= f) && to.is_none_or(|t| value < t)
}
impl Test<'_> {
    pub fn fits(&self, value: &Value<'_>) -> bool {
        if value.is_empty() {
            return self.or_empty || self.asks == Asks::Empty;
        }
        let texts = |found: &dyn Fn(&str) -> bool| match value {
            Value::Text(t) => found(&fold(t)),
            Value::Texts(all) => all.iter().any(|t| found(&fold(t))),
            _ => false,
        };
        match (&self.asks, value) {
            (Asks::Empty, _) => false,
            (Asks::Filled, _) => true,
            (Asks::Same { not, any }, _) => texts(&|t| any.iter().any(|a| a == t)) != *not,
            (Asks::Contains { not, any }, _) => {
                texts(&|t| any.iter().any(|a| t.contains(a.as_str()))) != *not
            }
            (Asks::Starts(any), _) => texts(&|t| any.iter().any(|a| t.starts_with(a.as_str()))),
            (Asks::Number { not, any }, Value::Number(n)) => any.contains(n) != *not,
            (Asks::More(than), Value::Number(n)) => n > than,
            (Asks::Less(than), Value::Number(n)) => n < than,
            (Asks::Between(a, b), Value::Number(n)) => a <= n && n <= b,
            (Asks::Days { not, days }, Value::Day(d)) => within(*d, days.from, days.to) != *not,
            (Asks::Days { not, days }, Value::Moment(t)) => {
                within(*t, days.from_at, days.to_at) != *not
            }
            (Asks::Yesno(b), Value::Yesno(v)) => b == v,
            (Asks::Keys { not, any }, Value::Key(k)) => any.iter().any(|a| a == k) != *not,
            (Asks::Keys { not, any }, Value::Keys(all)) => {
                any.iter().any(|a| all.contains(&a.as_str())) != *not
            }
            (Asks::Ids { not, any }, Value::Id(id)) => any.contains(id) != *not,
            (Asks::Ids { not, any }, Value::Ids(all)) => {
                any.iter().any(|a| all.contains(a)) != *not
            }
            _ => false,
        }
    }
}

/// How a list is sorted: by each field in turn, then by id.
#[derive(Debug, Clone, PartialEq)]
pub struct Order<'a> {
    pub by: Vec<(Known<'a>, bool)>,
}
#[derive(Debug, Clone, PartialEq, PartialOrd)]
enum Key {
    Yesno(bool),
    Number(f64),
    Day(Date),
    Moment(Time),
    Text(String),
}
impl<'a> Order<'a> {
    /// Without a field it is the usual order of the kind.
    pub fn new(of: CrmKind, sort: Option<&[Sort]>, fields: &'a [Field]) -> Result<Self, Wrong> {
        let one = |name: &str, down| {
            let field = crm_fields::find(of, name, fields).filter(Known::sorts);
            field.map(|f| (f, down)).ok_or_else(|| Wrong {
                field: name.into(),
                what: What::Field,
            })
        };
        let by = match sort.unwrap_or_default() {
            [] => vec![one(crm_fields::order(of), false)?],
            all => {
                let all = all.iter().map(|s| one(&s.field, s.down == Some(true)));
                all.collect::<Result<_, _>>()?
            }
        };
        Ok(Self { by })
    }
    /// Each name and place is looked up once for each record.
    pub fn sort<'r, T: Copy + Into<Record<'r>>>(&self, records: &mut [T], seen: &Seen<'r>) {
        let keys = |r: T| -> Vec<Option<Key>> {
            let record = r.into();
            self.by.iter().map(|(f, _)| key(record, *f, seen)).collect()
        };
        let mut all: Vec<_> = records.iter().map(|r| (keys(*r), *r)).collect();
        all.sort_by(|(a, ra), (b, rb)| {
            let by = self.by.iter().zip(a.iter().zip(b));
            by.map(|((_, down), (a, b))| match (a, b) {
                (None, None) => Ordering::Equal,
                (None, _) => Ordering::Greater,
                (_, None) => Ordering::Less,
                (Some(a), Some(b)) => {
                    let order = a.partial_cmp(b).unwrap_or(Ordering::Equal);
                    if *down { order.reverse() } else { order }
                }
            })
            .find(|o| o.is_ne())
            .unwrap_or_else(|| (*ra).into().id().cmp(&(*rb).into().id()))
        });
        for (place, (_, record)) in records.iter_mut().zip(all) {
            *place = record;
        }
    }
}
/// Choices and stages stand in their own order, people and companies by name.
fn key(record: Record<'_>, field: Known<'_>, seen: &Seen<'_>) -> Option<Key> {
    let name = |id: Id| {
        let what = match field.holds() {
            Holds::One(Points::Stage) => {
                let place = stages(seen.pipelines).position(|s| s.id == id);
                return place.map(|n| Key::Number(n as f64));
            }
            Holds::One(what) | Holds::Many(what) => what,
            _ => return None,
        };
        let name = seen.others.name(what, id).filter(|n| !n.is_empty());
        name.map(|n| Key::Text(fold(&n)))
    };
    match record.value(field, seen) {
        Value::Text(t) => (!t.is_empty()).then(|| Key::Text(fold(&t))),
        Value::Number(n) => Some(Key::Number(n)),
        Value::Day(d) => Some(Key::Day(d)),
        Value::Moment(t) => Some(Key::Moment(t)),
        Value::Yesno(b) => Some(Key::Yesno(b)),
        Value::Key(k) => {
            let place = field.options().iter().position(|o| *o == k);
            place.map(|n| Key::Number(n as f64))
        }
        Value::Id(id) => name(id),
        Value::Ids(all) => {
            let first = all.first().and_then(|id| name(*id));
            // Contacts from before there were companies only have what somebody wrote.
            let written = |company: &String| Some(fold(company)).filter(|c| !c.is_empty());
            first.or_else(|| match (record, field.holds()) {
                (Record::Contact(c), Holds::Many(Points::Company)) => {
                    c.company.as_ref().and_then(written).map(Key::Text)
                }
                _ => None,
            })
        }
        Value::Nothing | Value::Texts(_) | Value::Keys(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use serde_json::{Value as Json, json};

    const ME: &str = "00000000-0000-4000-8000-000000000001";
    const YOU: &str = "00000000-0000-4000-8000-000000000002";
    const LOST: &str = "00000000-0000-4000-8000-00000000000f";

    fn deal(more: Json) -> Deal {
        let mut all = json!({"id":LOST,"rev":"1","name":"Müller & Söhne","currency":"EUR","pipeline":ME,
            "stage":ME,"position":0.0,"stage_since":"2026-12-19T12:00:00Z","scope":"workspace","creator":ME,
            "created":"2026-12-01T00:00:00Z","archived":false});
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        serde_json::from_value(all).unwrap()
    }
    fn pipeline() -> Pipeline {
        serde_json::from_value(
            json!({"id":ME,"rev":"1","name":"Sales","position":0.0,"archived":false,"stages":[
            {"id":ME,"name":"Open","kind":"open","probability":20,"stale_days":10},
            {"id":YOU,"name":"Won","kind":"won","probability":100,"stale_days":1},
            {"id":LOST,"name":"Lost","kind":"lost","probability":0}]}),
        )
        .unwrap()
    }
    /// A Tuesday, late in the evening in London and already Wednesday in Berlin.
    fn seen<'a>(zone: &'a dyn Zone, pipelines: &'a [Pipeline]) -> Seen<'a> {
        Seen {
            me: ME.parse().unwrap(),
            now: "2026-12-29T23:30:00Z".parse().unwrap(),
            zone,
            fields: &[],
            pipelines,
            others: &(),
        }
    }
    fn rules(all: Json) -> Rules {
        serde_json::from_value(json!({"any":[{"all":[all]}]})).unwrap()
    }
    #[track_caller]
    fn asks(record: &Deal, rule: Json, fit: bool) {
        let all = [pipeline()];
        let seen = seen(&chrono::Utc, &all);
        assert_eq!(fits(&rules(rule.clone()), record, &seen), fit, "{rule}");
    }

    #[test]
    fn days_are_those_of_whoever_looks() {
        let berlin = FixedOffset::east_opt(3600).unwrap();
        let range = |zone: &dyn Zone, is: Is, value: Json| {
            let given: Option<RuleValue> = serde_json::from_value(value).unwrap();
            let given = given.as_ref().map(listed).unwrap_or_default();
            let days = days(is, given, &seen(zone, &[])).unwrap();
            let text = |d: Option<Date>| d.map_or("-".into(), |d| d.to_string());
            (text(days.from), text(days.to))
        };
        for (is, value, from, to) in [
            (Is::Today, json!(null), "2026-12-30", "2026-12-31"),
            (Is::ThisWeek, json!(null), "2026-12-28", "2027-01-04"),
            (Is::ThisMonth, json!(null), "2026-12-01", "2027-01-01"),
            (Is::ThisQuarter, json!(null), "2026-10-01", "2027-01-01"),
            (Is::ThisYear, json!(null), "2026-01-01", "2027-01-01"),
            (Is::LastWeek, json!(null), "2026-12-21", "2026-12-28"),
            (Is::NextWeek, json!(null), "2027-01-04", "2027-01-11"),
            (Is::LastMonth, json!(null), "2026-11-01", "2026-12-01"),
            (Is::NextMonth, json!(null), "2027-01-01", "2027-02-01"),
            (Is::LastQuarter, json!(null), "2026-07-01", "2026-10-01"),
            (Is::NextQuarter, json!(null), "2027-01-01", "2027-04-01"),
            (Is::Before, json!(30), "-", "2026-11-30"),
            (Is::After, json!(30), "2027-01-30", "-"),
            (Is::LastDays, json!(7), "2026-12-23", "2026-12-31"),
            (Is::NextDays, json!(7), "2026-12-30", "2027-01-07"),
            (Is::Before, json!("today"), "-", "2026-12-30"),
            (Is::After, json!("today"), "2026-12-31", "-"),
            (
                Is::Between,
                json!(["2026-12-05", "2026-12-01"]),
                "2026-12-01",
                "2026-12-06",
            ),
            (Is::Is, json!("2028-02-29"), "2028-02-29", "2028-03-01"),
        ] {
            assert_eq!(
                range(&berlin, is, value),
                (from.into(), to.into()),
                "{is:?}"
            );
        }
        assert_eq!(range(&chrono::Utc, Is::Today, json!(null)).0, "2026-12-29");
        // The day in Berlin begins an hour before the one in London.
        let today = rules(json!({"field":"last","is":"today"}));
        let open = deal(json!({"last":"2026-12-29T23:00:00Z"}));
        assert!(fits(&today, &open, &seen(&berlin, &[])));
        let past = deal(json!({"last":"2026-12-29T22:59:59Z"}));
        assert!(!fits(&today, &past, &seen(&berlin, &[])));
        assert!(fits(&today, &past, &seen(&chrono::Utc, &[])));
    }

    #[test]
    fn a_negative_rule_leaves_out_the_empty_ones() {
        let (none, mine) = (deal(json!({})), deal(json!({"owner":ME})));
        for (is, value) in [("is_not", json!(YOU)), ("none_of", json!([YOU, LOST]))] {
            asks(&mine, json!({"field":"owner","is":is,"value":value}), true);
            asks(&none, json!({"field":"owner","is":is,"value":value}), false);
            asks(
                &none,
                json!({"field":"owner","is":is,"value":value,"or_empty":true}),
                true,
            );
        }
        asks(
            &mine,
            json!({"field":"owner","is":"is_not","value":"me"}),
            false,
        );
        asks(
            &mine,
            json!({"field":"owner","is":"any_of","value":["me"]}),
            true,
        );
        asks(&none, json!({"field":"owner","is":"empty"}), true);
        asks(&none, json!({"field":"cents","is":"less","value":5}), false);
        // Several values: none of them.
        let both = deal(json!({"labels":[ME, YOU]}));
        asks(
            &both,
            json!({"field":"labels","is":"is_not","value":YOU}),
            false,
        );
        asks(
            &both,
            json!({"field":"labels","is":"is_not","value":LOST}),
            true,
        );
    }

    #[test]
    fn texts_are_read_without_accents_and_capitals() {
        let one = deal(json!({}));
        for (is, value, fit) in [
            ("contains", json!("MULLER"), true),
            ("contains", json!(["huber", "sohne"]), true),
            ("starts", json!("Mu\u{308}ller"), true),
            ("starts", json!("Söhne"), false),
            ("is", json!("müller & söhne"), true),
            ("not_contains", json!("%"), true),
            ("contains", json!("_"), false),
        ] {
            asks(&one, json!({"field":"name","is":is,"value":value}), fit);
        }
        assert_eq!(fold("ẞtraße İstanbul ΟΔΟΣ"), "sstrasse istanbul οδοσ");
        assert_eq!(fold("Łódź, ẾÊ, ёй, Tromsø"), "lodz, ee, еи, tromso");
        let (from, to) = LETTERS;
        assert_eq!(from.chars().count(), to.chars().count());
    }

    #[test]
    fn a_deal_knows_what_its_stage_says() {
        let all = [pipeline()];
        let is = |record: Deal, field: &str| {
            let field = crm_fields::find(CrmKind::Deal, field, &[]).unwrap();
            format!(
                "{:?}",
                Record::from(&record).value(field, &seen(&chrono::Utc, &all))
            )
        };
        let open = || deal(json!({"cents":1050}));
        assert_eq!(is(open(), "probability"), "Number(20.0)");
        assert_eq!(is(open(), "weighted"), "Number(210.0)");
        // Halves go away from zero, and no product is too large to be exact.
        for (cents, percent, weighed) in [
            (1001_i64, 50, 501_i64),
            (-1001, 50, -501),
            (99_999_999_999_951, 99, 98_999_999_999_951),
        ] {
            let one = deal(json!({"cents":cents,"probability":percent}));
            assert_eq!(weighted(&one, &[]), Some(weighed));
        }
        assert_eq!(is(open(), "state"), "Key(\"open\")");
        assert_eq!(is(open(), "stage_days"), "Number(10.0)");
        assert_eq!(is(open(), "stale"), "Yesno(true)");
        let touched = || deal(json!({"last":"2026-12-20T12:00:00Z","probability":0}));
        assert_eq!(is(touched(), "stale"), "Yesno(false)");
        assert_eq!(is(touched(), "probability"), "Number(0.0)");
        assert_eq!(is(deal(json!({"stage":YOU})), "stale"), "Yesno(false)");
        // Its pipeline has not arrived.
        assert_eq!(is(deal(json!({"pipeline":YOU})), "state"), "Nothing");
        let needs = ["cents", "close_on", "gone", "fields.gone", "name"];
        let open = missing(needs, (&open()).into(), &seen(&chrono::Utc, &all));
        assert_eq!(open, ["close_on"]);
    }

    #[test]
    fn empty_comes_last_both_ways() {
        let one = |id: &str, cents: Option<i64>| Deal {
            cents,
            ..deal(json!({"id":id}))
        };
        let all = [
            one(LOST, Some(1)),
            one(YOU, None),
            one(ME, Some(2)),
            one(ME, Some(1)),
        ];
        let sorted = |down: bool| {
            let by: Vec<Sort> =
                serde_json::from_value(json!([{"field":"cents","down":down}])).unwrap();
            let mut all: Vec<&Deal> = all.iter().collect();
            let order = Order::new(CrmKind::Deal, Some(&by), &[]).unwrap();
            order.sort(&mut all, &seen(&chrono::Utc, &[]));
            let last = |d: &&Deal| (d.cents, d.id.as_bytes()[15]);
            all.iter().map(last).collect::<Vec<_>>()
        };
        assert_eq!(
            sorted(false),
            [(Some(1), 1), (Some(1), 15), (Some(2), 1), (None, 2)]
        );
        assert_eq!(
            sorted(true),
            [(Some(2), 1), (Some(1), 1), (Some(1), 15), (None, 2)]
        );
    }

    #[test]
    fn what_cannot_be_read_is_named_and_fits_nothing() {
        for (rule, what) in [
            (json!({"field":"nothing","is":"filled"}), What::Field),
            (json!({"field":"fields.gone","is":"filled"}), What::Field),
            (json!({"field":"position","is":"filled"}), What::Field),
            (json!({"field":"name","is":"more","value":1}), What::Is),
            (json!({"field":"cents","is":"more"}), What::Value),
            (
                json!({"field":"cents","is":"more","value":"1"}),
                What::Value,
            ),
            (
                json!({"field":"cents","is":"between","value":[1]}),
                What::Value,
            ),
            (
                json!({"field":"owner","is":"is","value":"Ada"}),
                What::Value,
            ),
            (
                json!({"field":"priority","is":"is","value":"huge"}),
                What::Value,
            ),
            (
                json!({"field":"close_on","is":"is","value":"2026-2-1"}),
                What::Value,
            ),
            (
                json!({"field":"close_on","is":"last_days","value":-1}),
                What::Value,
            ),
            (
                json!({"field":"name","is":"contains","value":""}),
                What::Value,
            ),
        ] {
            let wrong = check(CrmKind::Deal, Some(&rules(rule.clone())), None, None, &[]);
            assert_eq!(wrong.map_err(|w| w.what), Err(what), "{rule}");
            asks(&deal(json!({})), rule, false);
        }
        let empty: Rules = serde_json::from_value(json!({"any":[{"all":[]}]})).unwrap();
        assert!(fits(&empty, &deal(json!({})), &seen(&chrono::Utc, &[])));
        let columns = ["name".to_owned(), "position".to_owned()];
        assert!(check(CrmKind::Deal, None, None, Some(&columns), &[]).is_err());
    }

    #[test]
    fn a_search_finds_every_word_somewhere() {
        let one = deal(json!({"reason":"Zu teuer","source":"hubspot"}));
        let finds = |text: &str| {
            let seen = seen(&chrono::Utc, &[]);
            let plan = Plan::new(CrmKind::Deal, None, Some(text), &seen).unwrap();
            plan.fits(&one, &seen)
        };
        assert!(finds("") && finds("sohne  TEUER") && finds("mull"));
        assert!(!finds("müller huber") && !finds("hubspot") && !finds("eur"));
    }
}
