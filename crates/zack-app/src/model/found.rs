//! Which records on this computer the rules of a view let through, and in which order. The rules mean
//! the same as on the server, see [`zack_proto::rules`]. What they ask beside the record itself is
//! worked out here once for all records.
use super::*;
use chrono::TimeDelta;
use serde_json::json;
use std::collections::BTreeMap;
use zack_proto::crm_fields::Points;
use zack_proto::rules::{self, Order, Others, Plan, Record, Seen, Wrong};
use zack_proto::{Rules, Sort, Status};

/// The records as the rules read them, and what they ask about others.
#[derive(Debug, Default)]
pub struct Around {
    contacts: Vec<zack_proto::Contact>,
    /// Behind the ID of the issue here.
    tasks: Vec<(String, zack_proto::Issue)>,
    fields: Vec<Field>,
    pipelines: Vec<Pipeline>,
    names: HashMap<Id, String>,
    /// The first day of the open tasks about a record.
    due: HashMap<Id, NaiveDate>,
    /// How many contacts a company has.
    people: HashMap<Id, u32>,
    /// What the open and the won deals of a company are worth.
    open: HashMap<Id, i64>,
    won: HashMap<Id, i64>,
}
impl Others for Around {
    fn name(&self, _: Points, id: Id) -> Option<String> {
        self.names.get(&id).cloned()
    }
    fn computed(&self, of: CrmKind, field: &str, id: Id) -> rules::Value<'_> {
        let cents = |of: &HashMap<Id, i64>| match of.get(&id) {
            Some(n) => rules::Value::Number(*n as f64),
            None => rules::Value::Nothing,
        };
        match (field, of) {
            ("next_task", _) => match self.due.get(&id) {
                Some(day) => rules::Value::Day(*day),
                None => rules::Value::Nothing,
            },
            ("contacts", CrmKind::Company) => {
                rules::Value::Number(self.people.get(&id).copied().unwrap_or(0).into())
            }
            ("open", CrmKind::Company) => cents(&self.open),
            ("won", CrmKind::Company) => cents(&self.won),
            _ => rules::Value::Nothing,
        }
    }
}
impl Around {
    fn new(db: &Db) -> Self {
        let mut all = Self {
            contacts: db.contacts.iter().map(|c| c.wire(db)).collect(),
            fields: db.fields.iter().map(|f| f.is.clone()).collect(),
            pipelines: db.pipelines.iter().map(|p| p.is.clone()).collect(),
            ..Self::default()
        };
        let named = db.who.iter().map(|w| (db.lasting_person(&w.id), &w.name));
        let projects = db.projects.iter();
        let named = named.chain(projects.map(|p| (db.lasting_project(&p.id), &p.name)));
        let named = named.chain(db.labels.iter().map(|l| (l.id.clone(), &l.name)));
        let named = named.map(|(id, name)| (wire_id(&id), name.clone()));
        all.names = named.collect();
        let contacts = all.contacts.iter().map(|c| (c.id, c.name.clone()));
        all.names.extend(contacts);
        let companies = db.companies.iter().map(|c| (c.is.id, c.name.clone()));
        all.names.extend(companies);
        all.names
            .extend(db.deals.iter().map(|d| (d.is.id, d.name.clone())));
        for id in all
            .contacts
            .iter()
            .flat_map(|c| c.companies.iter().flatten())
        {
            *all.people.entry(*id).or_default() += 1;
        }
        for i in db.issues.iter().filter(|i| !i.draft) {
            let open = !matches!(i.stored, Stored::Done | Stored::Canceled);
            if let Some(due) = i.due.as_ref().filter(|_| open) {
                let day = db.timeline.date(due.day);
                for r in &i.about {
                    let first = all.due.entry(wire_id(&r.id)).or_insert(day);
                    *first = day.min(*first);
                }
            }
            if i.task.is_some() {
                let id = i.lasting().to_string();
                all.tasks.push((id, task(db, i)));
            }
        }
        all.worth(db);
        all
    }
    /// Each currency by itself, and of them the largest sum.
    fn worth(&mut self, db: &Db) {
        let mut sums: BTreeMap<(Id, bool, &str), i64> = BTreeMap::new();
        for d in db.deals.iter() {
            let won = match db.deal_stage(d).map(|s| s.kind) {
                Some(StageKind::Open) => false,
                Some(StageKind::Won) => true,
                _ => continue,
            };
            let Some(cents) = d.cents else { continue };
            for id in d.is.companies.iter().flatten() {
                *sums.entry((*id, won, &d.is.currency)).or_default() += cents;
            }
        }
        for ((id, won, _), sum) in sums {
            let of = if won { &mut self.won } else { &mut self.open };
            let most = of.entry(id).or_insert(sum);
            *most = sum.max(*most);
        }
    }
}
fn task(db: &Db, i: &Issue) -> zack_proto::Issue {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let one = |id: String| (!id.is_empty()).then(|| wire_id(&id));
    let day = |d: &Option<Due>| d.as_ref().map(|d| db.timeline.date(d.day));
    let labels = i.labels.iter().filter_map(|l| db.label_ids.get(l));
    let labels: Vec<Id> = labels.map(|id| wire_id(id)).collect();
    let status = serde_json::from_value(json!(i.stored.wire())).unwrap_or(Status::Todo);
    // The server says when an issue changed. The sample says "2h", and what was just done here "now".
    let changed = i.up.parse().unwrap_or_else(|_| {
        let ago = TimeDelta::minutes(i.quiet().0.into());
        db.now() - ago
    });
    zack_proto::Issue {
        id: wire_id(i.lasting()),
        rev: zack_proto::Rev::ZERO,
        title: i.title.clone(),
        body: some(&i.desc),
        project: one(db.lasting_project(&i.project)),
        side: None,
        priority: serde_json::from_value(json!(PRIORITY_WIRE[usize::from(i.prio.min(4))])).ok(),
        assignee: one(db.lasting_person(&i.who)),
        parent: None,
        labels: (!labels.is_empty()).then_some(labels),
        milestone: None,
        cycle: None,
        scope: Some(match i.private {
            true => zack_proto::Scope::Private,
            false => zack_proto::Scope::Workspace,
        }),
        stand: None,
        due_on: day(&i.due),
        planned_on: day(&i.planned),
        number: i.id.trim_start_matches("Z-").parse().unwrap_or(0),
        status,
        creator: wire_id(&db.lasting_person(&i.creator)),
        expires_at: None,
        blocked: None,
        ready: None,
        updated_at: changed,
        archived: None,
        position: None,
        about: Some(about(&i.about)),
        task: i.task,
        due_time: some(&i.due_time),
    }
}

/// A record and how the app calls it.
#[derive(Clone, Copy)]
struct One<'a>(&'a str, Record<'a>);
impl<'a> From<One<'a>> for Record<'a> {
    fn from(one: One<'a>) -> Self {
        one.1
    }
}
impl Db {
    fn around(&self) -> Arc<Around> {
        self.looked
            .around
            .get(self.found_turns(), || Around::new(self))
    }
    /// The turns of every table that [`Db::found`] reads. The same ones mean the same answer, as long
    /// as it is the same day. For a [`crate::table::Memo`].
    pub fn found_turns(&self) -> [u64; 9] {
        [
            self.contacts.turn(),
            self.companies.turn(),
            self.deals.turn(),
            self.issues.turn(),
            self.pipelines.turn(),
            self.fields.turn(),
            self.who.turn(),
            self.projects.turn(),
            self.labels.turn(),
        ]
    }
    /// The records that fit, in their order. `search` is what somebody typed to find one.
    ///
    /// It looks at every record of the kind, so whoever draws keeps the answer until something
    /// changes. An error names the field that a rule cannot ask any more: then nothing fits.
    pub fn found(
        &self,
        of: CrmKind,
        rules: Option<&Rules>,
        search: Option<&str>,
        sort: Option<&[Sort]>,
        now: DateTime<Utc>,
    ) -> Result<Vec<RecordId>, Wrong> {
        let around = self.around();
        let seen = self.seen(&around, now);
        let mut all = self.fit(of, &Plan::new(of, rules, search, &seen)?, &around, &seen);
        Order::new(of, sort, &around.fields)?.sort(&mut all, &seen);
        Ok(all.iter().map(|one| RecordId::new(of, one.0)).collect())
    }
    /// How many fit.
    pub fn fitting(
        &self,
        of: CrmKind,
        rules: Option<&Rules>,
        now: DateTime<Utc>,
    ) -> Result<usize, Wrong> {
        let around = self.around();
        let seen = self.seen(&around, now);
        let plan = Plan::new(of, rules, None, &seen)?;
        Ok(self.fit(of, &plan, &around, &seen).len())
    }
    fn seen<'a>(&'a self, around: &'a Around, now: DateTime<Utc>) -> Seen<'a> {
        Seen {
            me: wire_id(&self.lasting_person(&self.me)),
            now,
            zone: &self.days,
            fields: &around.fields,
            pipelines: &around.pipelines,
            others: around,
        }
    }
    fn fit<'a>(
        &'a self,
        of: CrmKind,
        plan: &Plan,
        around: &'a Around,
        seen: &Seen<'a>,
    ) -> Vec<One<'a>> {
        let fits = |one: &One<'a>| plan.fits(one.1, seen);
        match of {
            CrmKind::Contact => {
                let both = self.contacts.iter().zip(&around.contacts);
                let all = both.map(|(c, wire)| One(&c.id, wire.into()));
                all.filter(fits).collect()
            }
            CrmKind::Company => {
                let all = self.companies.iter().map(|c| One(&c.id, (&c.is).into()));
                all.filter(fits).collect()
            }
            CrmKind::Deal => {
                let all = self.deals.iter().map(|d| One(&d.id, (&d.is).into()));
                all.filter(fits).collect()
            }
            CrmKind::Task => {
                let all = around.tasks.iter().map(|(id, i)| One(id, i.into()));
                all.filter(fits).collect()
            }
        }
    }
    /// What a rule or a cell points at, by its name.
    pub fn points_at(&self, what: Points, id: Id) -> Option<String> {
        match what {
            Points::Pipeline => self.pipeline(&id).map(|p| p.name.clone()),
            Points::Stage => {
                let mut all = self.pipelines.iter().flat_map(|p| &p.is.stages);
                all.find(|s| s.id == id).map(|s| s.name.to_string())
            }
            _ => self.around().names.get(&id).cloned(),
        }
    }
}
