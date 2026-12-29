//! Numbers over a period: one page of the server, and the deals behind every number of it.
//!
//! Until the server answered, and without a connection to it, the same page is worked out from the
//! deals on this computer. The server alone knows how deals moved from stage to stage.
use super::crm::{Asker, Field};
use super::*;
use crate::sync::No;
use chrono::{DateTime, Datelike, Local as Zone, Months, NaiveDate, Utc};
use rune::KeyEvent;
use zack_proto::{
    CrmReportOutput, Deal, Money, ReportMonth, ReportPerson, ReportReason, ReportStage, ReportSum,
    StageKind, rules,
};

#[derive(Clone, Debug)]
pub enum Do {
    PeriodMenu,
    Period(Period),
    PersonMenu,
    Person(Option<Id>),
    PipelineMenu,
    Pipeline(Option<Id>),
    Currency(String),
    /// The deals behind a number.
    Behind(Pick),
    /// The one under the cursor of that list.
    Choose(usize),
    /// Asks the server once more.
    Again,
}
/// The dialogs of this module.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    Behind(Pick),
}
/// A time that people ask about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    ThisMonth,
    LastMonth,
    ThisQuarter,
    LastQuarter,
    NextQuarter,
    #[default]
    ThisYear,
    LastYear,
    NextYear,
    /// Half a year back and half a year ahead.
    Around,
}
impl Period {
    pub const ALL: [Period; 9] = [
        Period::ThisMonth,
        Period::LastMonth,
        Period::ThisQuarter,
        Period::LastQuarter,
        Period::NextQuarter,
        Period::ThisYear,
        Period::LastYear,
        Period::NextYear,
        Period::Around,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Period::ThisMonth => t!("crm_day.this_month"),
            Period::LastMonth => t!("crm_day.last_month"),
            Period::ThisQuarter => t!("crm_day.this_quarter"),
            Period::LastQuarter => t!("crm_day.last_quarter"),
            Period::NextQuarter => t!("crm_day.next_quarter"),
            Period::ThisYear => t!("crm_day.this_year"),
            Period::LastYear => t!("crm_day.last_year"),
            Period::NextYear => t!("crm_day.next_year"),
            Period::Around => t!("crm_day.around_now"),
        }
    }
    /// The first and the last day.
    pub fn days(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        let month = i64::from(today.month0());
        // How many months from this one it begins, and how many it has.
        let (begin, count) = match self {
            Period::ThisMonth => (0, 1),
            Period::LastMonth => (-1, 1),
            Period::ThisQuarter => (-(month % 3), 3),
            Period::LastQuarter => (-(month % 3) - 3, 3),
            Period::NextQuarter => (3 - month % 3, 3),
            Period::ThisYear => (-month, 12),
            Period::LastYear => (-month - 12, 12),
            Period::NextYear => (12 - month, 12),
            Period::Around => (-6, 12),
        };
        let first = today.with_day(1).unwrap_or(today);
        let go = |n: i64| {
            let by = Months::new(n.unsigned_abs() as u32);
            let to = match n < 0 {
                true => first.checked_sub_months(by),
                false => first.checked_add_months(by),
            };
            to.unwrap_or(first)
        };
        (go(begin), go(begin + count) - chrono::Days::new(1))
    }
}

/// Which deals are behind a number.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Won,
    Lost,
    Open,
    /// Won and lost together.
    Closed,
    Created,
    /// Won in this month, and open ones that should close in it.
    Month(NaiveDate),
    Stage(Id),
    /// Of one person, or of nobody.
    Person(Option<Id>),
    /// Something happened with them, done by this person.
    Touched(Option<Id>),
    /// Lost for this reason, or without one.
    Reason(Option<String>),
}

/// Where the numbers on screen are from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Server(DateTime<Utc>),
    Here,
}
/// What this module remembers.
#[derive(Default)]
pub struct Local {
    pub period: Period,
    pub person: Option<Id>,
    pub pipeline: Option<Id>,
    currency: Option<String>,
    /// The last answer, with the question that it answers.
    last: Option<(Value, CrmReportOutput, DateTime<Utc>)>,
    /// The same page from the deals on this computer.
    here: Option<CrmReportOutput>,
    /// The question on its way, by its key.
    asked: Option<(String, Value)>,
    asked_at: Option<DateTime<Utc>>,
    /// What the tables were when the numbers were made.
    turns: [u64; 5],
    /// Why there is no answer.
    pub refused: Option<String>,
    /// The row under the cursor in the list of deals.
    pub sel: usize,
}

/// One deal as a report sees it.
struct Seen<'a> {
    deal: &'a Deal,
    kind: StageKind,
    person: Option<Id>,
    /// Counts for this period: every open one, and one that was closed in it.
    here: bool,
}

impl State {
    /// The first and the last day of the report.
    pub fn report_days(&self) -> (NaiveDate, NaiveDate) {
        self.crm.report.period.days(self.today())
    }
    fn report_question(&self) -> Value {
        let (from, to) = self.report_days();
        let x = &self.crm.report;
        let mut ask = json!({"from": from, "to": to, "owner": x.person, "pipeline": x.pipeline});
        if let Some(ask) = ask.as_object_mut() {
            ask.retain(|_, v| !v.is_null());
        }
        ask
    }
    /// The page on screen, and where it is from. An answer to another question is none.
    pub fn report(&self) -> Option<(&CrmReportOutput, Source)> {
        let x = &self.crm.report;
        let ask = self.report_question();
        let last = x.last.as_ref().filter(|(of, ..)| *of == ask);
        match last {
            Some((_, out, at)) => Some((out, Source::Server(*at))),
            None => Some((x.here.as_ref()?, Source::Here)),
        }
    }
    /// The server knows more, and it has not said it yet.
    pub fn report_waits(&self) -> bool {
        self.crm.report.asked.is_some() && !self.offline
    }
    /// The currencies of the page, the one of the team first.
    pub fn report_currencies(&self) -> Vec<String> {
        let Some((out, _)) = self.report() else {
            return vec![];
        };
        let sums = [&out.won, &out.lost, &out.open, &out.created];
        let stages = out.stages.iter().map(|s| &s.now);
        let goals = out.months.iter().filter_map(|m| m.goal.as_ref()).flatten();
        let all = sums.into_iter().chain(stages).flat_map(|s| &s.money);
        let mut all: Vec<String> = all.chain(goals).map(|m| m.currency.clone()).collect();
        let own = self.db.currency();
        all.sort_by_key(|c| (c != own, c.clone()));
        all.dedup();
        all
    }
    /// The currency of every amount on the page.
    pub fn report_currency(&self) -> String {
        let all = self.report_currencies();
        let chosen = self.crm.report.currency.as_ref();
        let chosen = chosen.filter(|c| all.contains(c)).or(all.first());
        chosen.map_or_else(|| self.db.currency().into(), Clone::clone)
    }
    /// The person whom this counts for. What an agent looks after is its person's.
    fn accountable(&self, who: &str) -> Option<Id> {
        let who = self.db.person(who)?;
        let boss = if who.human { &who.id } else { &who.boss };
        (!boss.is_empty()).then(|| wire_id(&self.db.lasting_person(boss)))
    }
    fn report_deals(&self) -> Vec<Seen<'_>> {
        let (from, to) = self.report_days();
        let x = &self.crm.report;
        let all = self.db.deals.iter().filter_map(|d| {
            let deal = &d.is;
            let kind = self.db.deal_stage(deal)?.kind;
            let person = self.accountable(&self.db.person_of(deal.owner));
            let here =
                kind == StageKind::Open || deal.close_on.is_some_and(|d| (from..=to).contains(&d));
            Some(Seen {
                deal,
                kind,
                person,
                here,
            })
        });
        all.filter(|d| x.pipeline.is_none_or(|p| d.deal.pipeline == p))
            .filter(|d| x.person.is_none_or(|p| d.person == Some(p)))
            .collect()
    }
    /// The deals behind a number, the largest first.
    pub fn report_behind(&self, pick: &Pick) -> Vec<&Deal> {
        let (from, to) = self.report_days();
        let within = |day: NaiveDate| (from..=to).contains(&day);
        let touched: HashSet<String> = match pick {
            Pick::Touched(who) => {
                let notes = self.db.notes.iter();
                let notes = notes.filter(|n| within(n.at.with_timezone(&Zone).date_naive()));
                let notes = notes.filter(|n| self.accountable(&n.who) == *who);
                let deals = notes.flat_map(|n| &n.about);
                let deals = deals.filter(|r| r.kind == CrmKind::Deal);
                deals.map(|r| r.id.clone()).collect()
            }
            _ => HashSet::new(),
        };
        let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
        let mut all = self.report_deals();
        all.retain(|d| {
            let is = |kind| d.kind == kind && d.here;
            let deal = d.deal;
            match pick {
                Pick::Won => is(StageKind::Won),
                Pick::Lost => is(StageKind::Lost),
                Pick::Open => is(StageKind::Open),
                Pick::Closed => is(StageKind::Won) || is(StageKind::Lost),
                Pick::Created => within(deal.created.with_timezone(&Zone).date_naive()),
                Pick::Month(m) => {
                    d.here
                        && d.kind != StageKind::Lost
                        && deal.close_on.is_some_and(|c| c.with_day(1) == Some(*m))
                }
                Pick::Stage(stage) => d.here && deal.stage == *stage,
                Pick::Person(who) => d.here && d.person == *who,
                Pick::Touched(_) => touched.contains(&deal.id.to_string()),
                Pick::Reason(why) => {
                    let said = deal.reason.as_deref().unwrap_or_default();
                    is(StageKind::Lost) && same(said, why.as_deref().unwrap_or_default())
                }
            }
        });
        let currency = self.report_currency();
        all.sort_by_key(|d| {
            let rank = match d.kind {
                StageKind::Won => 0,
                StageKind::Open => 1,
                StageKind::Lost => 2,
            };
            let cents = std::cmp::Reverse(d.deal.cents.unwrap_or_default());
            (
                rank,
                d.deal.currency != currency,
                cents,
                d.deal.name.clone(),
            )
        });
        all.into_iter().map(|d| d.deal).collect()
    }

    /// The page as the server would make it, from what is on this computer.
    fn report_here(&self) -> CrmReportOutput {
        #[derive(Clone, Default)]
        struct Sum(u32, BTreeMap<String, i64>);
        impl Sum {
            fn add(&mut self, d: &Deal, cents: i64) {
                self.0 += 1;
                *self.1.entry(d.currency.clone()).or_default() += cents;
            }
            fn done(self) -> ReportSum {
                ReportSum {
                    count: self.0,
                    money: money(self.1),
                }
            }
        }
        fn money(all: BTreeMap<String, i64>) -> Vec<Money> {
            let one = |(currency, cents)| Money { currency, cents };
            all.into_iter().map(one).collect()
        }
        #[derive(Default)]
        struct One {
            sums: [Sum; 3],
            goal: BTreeMap<String, i64>,
            did: [u32; 5],
        }
        let (from, to) = self.report_days();
        let x = &self.crm.report;
        let within = |day: NaiveDate| (from..=to).contains(&day);
        let first = |d: NaiveDate| d.with_day(1).unwrap_or(d);
        let months =
            std::iter::successors(Some(first(from)), |m| m.checked_add_months(Months::new(1)));
        let months: Vec<NaiveDate> = months.take_while(|m| *m <= to).collect();
        let mut each = vec![[const { BTreeMap::<String, i64>::new() }; 3]; months.len()];
        let mut people: BTreeMap<Option<Id>, One> = BTreeMap::new();
        let mut stages: HashMap<Id, Sum> = HashMap::new();
        let mut reasons: BTreeMap<String, (String, Sum)> = BTreeMap::new();
        let [mut won, mut lost, mut open, mut created] = std::array::from_fn(|_| Sum::default());
        let mut weighted = BTreeMap::new();
        let mut took = vec![];
        let all = self.report_deals();
        for d in &all {
            let (deal, cents) = (d.deal, d.deal.cents.unwrap_or_default());
            let made = deal.created.with_timezone(&Zone).date_naive();
            if within(made) {
                created.add(deal, cents);
            }
            if !d.here {
                continue;
            }
            stages.entry(deal.stage).or_default().add(deal, cents);
            let person = people.entry(d.person).or_default();
            let month = deal.close_on.map(first);
            let month = month.and_then(|m| months.iter().position(|x| *x == m));
            let mut note = |n: usize, cents: i64| {
                if let Some(m) = month {
                    *each[m][n].entry(deal.currency.clone()).or_default() += cents;
                }
            };
            match d.kind {
                StageKind::Won => {
                    won.add(deal, cents);
                    person.sums[0].add(deal, cents);
                    note(0, cents);
                    let days = deal.close_on.map(|c| (c - made).num_days());
                    took.extend(days.filter(|d| *d >= 0).map(|d| d as f64));
                }
                StageKind::Lost => {
                    lost.add(deal, cents);
                    person.sums[1].add(deal, cents);
                    let why = deal.reason.as_deref().unwrap_or_default().trim();
                    let one = reasons.entry(why.to_lowercase());
                    let one = one.or_insert_with(|| (why.into(), Sum::default()));
                    one.1.add(deal, cents);
                }
                StageKind::Open => {
                    let stage = self.db.deal_stage(deal).map(|s| s.probability);
                    let chance = deal.probability.or(stage).unwrap_or_default();
                    let likely = cents * i64::from(chance) / 100;
                    open.add(deal, cents);
                    person.sums[2].add(deal, cents);
                    *weighted.entry(deal.currency.clone()).or_default() += likely;
                    note(1, cents);
                    note(2, likely);
                }
            }
        }
        let asked = |who: Option<Id>| x.person.is_none_or(|p| who == Some(p));
        for n in self.db.notes.iter() {
            let who = self.accountable(&n.who);
            if asked(who) && within(n.at.with_timezone(&Zone).date_naive()) {
                let kind = match n.kind {
                    NoteKind::Note => 0,
                    NoteKind::Call => 1,
                    NoteKind::Email => 2,
                    NoteKind::Meeting => 3,
                };
                people.entry(who).or_default().did[kind] += 1;
            }
        }
        // The replica does not say when a task was finished, only what is finished. The day it was
        // due on is close enough for a page that is not the last word.
        for i in self.db.issues.iter() {
            let of = i.stored == Stored::Done && (i.task.is_some() || !i.about.is_empty());
            let day = i.due.as_ref().map(|d| self.db.timeline.date(d.day));
            let who = self.accountable(&i.who);
            if of && who.is_some() && asked(who) && day.is_some_and(within) {
                people.entry(who).or_default().did[4] += 1;
            }
        }
        let mut goal: BTreeMap<String, i64> = BTreeMap::new();
        let mut lines = vec![];
        for p in self.db.pipelines.iter() {
            let used = || p.stages.iter().any(|s| stages.contains_key(&s.id));
            let shown = match x.pipeline {
                Some(asked) => p.is.id == asked,
                None => !p.archived || used(),
            };
            if !shown {
                continue;
            }
            let sample = self.live.is_none().then(|| self.sample_passed(p, &all));
            for (n, stage) in p.stages.iter().enumerate() {
                let passed = sample.as_ref().and_then(|all| all.get(n).copied());
                let (came, went_on, days) = passed.unwrap_or_default();
                lines.push(ReportStage {
                    pipeline: p.is.id,
                    stage: stage.id,
                    now: stages.remove(&stage.id).unwrap_or_default().done(),
                    came,
                    went_on,
                    days,
                });
            }
            for g in p
                .goals
                .iter()
                .flatten()
                .filter(|g| !p.archived && asked(Some(g.person)))
            {
                let (currency, cents) = (&g.money.currency, g.money.cents);
                *goal.entry(currency.clone()).or_default() += cents;
                let theirs = &mut people.entry(Some(g.person)).or_default().goal;
                *theirs.entry(currency.clone()).or_default() += cents * months.len() as i64;
            }
        }
        let aim = |all: BTreeMap<String, i64>| (!all.is_empty()).then(|| money(all));
        let mean = took.iter().sum::<f64>() / took.len().max(1) as f64;
        CrmReportOutput {
            from,
            to,
            won: won.done(),
            lost: lost.done(),
            created: created.done(),
            open: open.done(),
            weighted: money(weighted),
            days_to_win: (!took.is_empty()).then_some(mean),
            months: months
                .iter()
                .zip(each)
                .map(|(month, [won, open, weighted])| ReportMonth {
                    month: *month,
                    won: money(won),
                    open: money(open),
                    weighted: money(weighted),
                    goal: aim(goal.clone()),
                })
                .collect(),
            stages: lines,
            people: people
                .into_iter()
                .map(|(person, one)| {
                    let [won, lost, open] = one.sums.map(Sum::done);
                    let [notes, calls, emails, meetings, tasks] = one.did;
                    ReportPerson {
                        person,
                        won,
                        lost,
                        open,
                        goal: aim(one.goal),
                        notes,
                        calls,
                        emails,
                        meetings,
                        tasks,
                    }
                })
                .collect(),
            reasons: reasons
                .into_iter()
                .map(|(_, (why, lost))| ReportReason {
                    reason: (!why.is_empty()).then_some(why),
                    lost: lost.done(),
                })
                .collect(),
        }
    }
    /// The sample has no history of its deals. Whoever stands in a stage came through all before it.
    fn sample_passed(&self, p: &Pipeline, all: &[Seen]) -> Vec<(u32, u32, Option<f64>)> {
        let place = |d: &Seen| p.stages.iter().position(|s| s.id == d.deal.stage);
        let opened = p
            .stages
            .iter()
            .filter(|s| s.kind == StageKind::Open)
            .count();
        let reached = |d: &Seen| match d.kind {
            StageKind::Won => opened,
            // Lost ones got as far as their number says, always the same.
            StageKind::Lost => place(d).map_or(0, |n| (n + d.deal.name.len()) % 3),
            StageKind::Open => place(d).unwrap_or_default(),
        };
        let now = self.now();
        let one = |(n, stage): (usize, &zack_proto::DealStage)| {
            let of = |least: usize| all.iter().filter(|d| reached(d) >= least).count() as u32;
            let stay = all.iter().filter(|d| d.deal.stage == stage.id);
            let stay: Vec<f64> = stay
                .map(|d| rules::stage_days(d.deal, now) as f64)
                .collect();
            let mean = stay.iter().sum::<f64>() / stay.len().max(1) as f64;
            match stage.kind {
                StageKind::Open => (of(n), of(n + 1), (!stay.is_empty()).then_some(mean)),
                _ => (0, 0, None),
            }
        };
        p.stages.iter().enumerate().map(one).collect()
    }
}

/// Makes the page here, and asks the server for its own.
fn load(s: &mut State) {
    s.crm.report.turns = turns(s);
    s.crm.report.here = Some(s.report_here());
    let ask = s.report_question();
    let x = &mut s.crm.report;
    if x.asked.as_ref().is_some_and(|(_, of)| *of == ask) {
        return;
    }
    x.refused = None;
    let key = s.crm_ask(Asker::Report, "crm.report", ask.clone());
    let now = s.now();
    let x = &mut s.crm.report;
    x.asked = key.map(|key| (key, ask));
    x.asked_at = Some(now);
}
fn turns(s: &State) -> [u64; 5] {
    let db = &s.db;
    [
        db.deals.turn(),
        db.pipelines.turn(),
        db.notes.turn(),
        db.issues.turn(),
        db.who.turn(),
    ]
}

pub(super) fn act(s: &mut State, act: Do) {
    let to = |act| Act::Crm(CrmAct::Report(act));
    let item = |glyph, text: &str, on, act| MenuItem {
        glyph,
        text: text.into(),
        on,
        act: to(act),
    };
    match act {
        Do::PeriodMenu => {
            let now = s.crm.report.period;
            let glyph = || Glyph::Icon(&icons::CALENDAR);
            let items = Period::ALL.map(|p| item(glyph(), p.name(), p == now, Do::Period(p)));
            s.menu(About::Nothing, "", "report-period", items.into());
        }
        Do::PersonMenu => {
            let now = s.crm.report.person;
            let all = Glyph::Icon(&icons::USERS);
            let mut items = vec![item(
                all,
                t!("crm_day.everybody"),
                now.is_none(),
                Do::Person(None),
            )];
            let people = s.db.who.iter().filter(|w| w.human && !w.gone);
            items.extend(people.map(|w| {
                let id = wire_id(&s.db.lasting_person(&w.id));
                item(
                    Glyph::Badge(w.id.clone()),
                    &w.name,
                    now == Some(id),
                    Do::Person(Some(id)),
                )
            }));
            s.menu(About::Nothing, "", "report-person", items);
        }
        Do::PipelineMenu => {
            let now = s.crm.report.pipeline;
            let glyph = || Glyph::Icon(&icons::DEAL);
            let all = t!("crm_day.all_pipelines");
            let mut items = vec![item(glyph(), all, now.is_none(), Do::Pipeline(None))];
            items.extend(s.db.open_pipelines().map(|p| {
                let id = p.is.id;
                item(glyph(), &p.name, now == Some(id), Do::Pipeline(Some(id)))
            }));
            s.menu(About::Nothing, "", "report-pipeline", items);
        }
        Do::Period(period) => {
            s.crm.report.period = period;
            load(s);
        }
        Do::Person(person) => {
            s.crm.report.person = person;
            load(s);
        }
        Do::Pipeline(pipeline) => {
            s.crm.report.pipeline = pipeline;
            load(s);
        }
        Do::Currency(currency) => s.crm.report.currency = Some(currency),
        Do::Behind(pick) => {
            s.crm.report.sel = 0;
            s.ov = Some(Overlay::Crm(crm::Sheet::Report(Sheet::Behind(pick))));
        }
        Do::Choose(n) => s.crm.report.sel = n,
        Do::Again => {
            s.crm.report.asked = None;
            load(s);
        }
    }
}
/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    load(s);
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if s.screen != Screen::Reports {
        return;
    }
    let x = &s.crm.report;
    if x.pipeline
        .is_some_and(|p| s.db.pipeline(&p).is_none_or(|p| p.archived))
    {
        s.crm.report.pipeline = None;
        return load(s);
    }
    if x.turns == turns(s) {
        return;
    }
    // In a busy team something changes all the time. Every few seconds is often enough.
    let rests = x
        .asked_at
        .is_some_and(|at| s.now() - at < chrono::TimeDelta::seconds(5));
    if s.live.is_some() && (rests || x.asked.is_some()) {
        s.crm.report.here = Some(s.report_here());
    } else {
        load(s);
    }
}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(_: &mut State, _: &KeyEvent, _typing: bool, _: &mut Tx) -> bool {
    false
}
/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(s: &mut State, sheet: &Sheet, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Sheet::Behind(pick) = sheet;
    let count = s.report_behind(pick).len();
    let by = match &e.key {
        rune::Key::Down => 1,
        rune::Key::Up => -1,
        rune::Key::Enter => {
            let at = s.crm.report.sel;
            let id = s.report_behind(pick).get(at).map(|d| d.id.to_string());
            if let Some(id) = id {
                s.pointer = false;
                tx.instant();
                let on = RecordId::new(CrmKind::Deal, id);
                s.ov = None;
                s.run(Act::Crm(CrmAct::Open(on)), tx);
            }
            return true;
        }
        _ => return true,
    };
    let to = s.crm.report.sel.saturating_add_signed(by);
    s.crm.report.sel = to.min(count.saturating_sub(1));
    s.pointer = false;
    tx.instant();
    tx.scroll_into_view(format!("behind-{}", s.crm.report.sel));
    true
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(_: &State, _: &Sheet) -> bool {
    false
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(_: &State) -> Vec<Field<'_>> {
    vec![]
}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(s: &mut State, key: &str, said: Result<Value, No>) {
    let x = &mut s.crm.report;
    let Some((_, ask)) = x.asked.take_if(|(of, _)| of == key) else {
        return;
    };
    let said = said.map(serde_json::from_value::<CrmReportOutput>);
    match said {
        Ok(Ok(out)) => {
            let now = s.now();
            s.crm.report.last = Some((ask, out, now));
        }
        Ok(Err(e)) => {
            tracing::warn!("a report that this version cannot read: {e}");
            x.refused = Some(t!("crm_day.report_unread").into());
        }
        Err(no) if no.text.is_empty() => x.refused = Some(t!("crm_day.report_none").into()),
        Err(no) => x.refused = Some(no.text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_has_whole_months() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let today = day(2026, 11, 30);
        let all = [
            (Period::ThisMonth, day(2026, 11, 1), day(2026, 11, 30)),
            (Period::LastMonth, day(2026, 10, 1), day(2026, 10, 31)),
            (Period::ThisQuarter, day(2026, 10, 1), day(2026, 12, 31)),
            (Period::LastQuarter, day(2026, 7, 1), day(2026, 9, 30)),
            (Period::NextQuarter, day(2027, 1, 1), day(2027, 3, 31)),
            (Period::ThisYear, day(2026, 1, 1), day(2026, 12, 31)),
            (Period::LastYear, day(2025, 1, 1), day(2025, 12, 31)),
            (Period::NextYear, day(2027, 1, 1), day(2027, 12, 31)),
            (Period::Around, day(2026, 5, 1), day(2027, 4, 30)),
        ];
        for (period, from, to) in all {
            assert_eq!(period.days(today), (from, to), "{period:?}");
        }
    }
    /// The numbers and the deals behind them are the same deals.
    #[test]
    fn every_number_is_the_sum_of_what_is_behind_it() {
        let mut s = State::mock();
        for period in Period::ALL {
            s.crm.report.period = period;
            let out = s.report_here();
            let sum = |pick: Pick| {
                let all = s.report_behind(&pick);
                let mut money = BTreeMap::<String, i64>::new();
                for d in &all {
                    *money.entry(d.currency.clone()).or_default() += d.cents.unwrap_or_default();
                }
                let money = money
                    .into_iter()
                    .map(|(currency, cents)| Money { currency, cents });
                ReportSum {
                    count: all.len() as u32,
                    money: money.collect(),
                }
            };
            assert_eq!(out.won, sum(Pick::Won), "{period:?}");
            assert_eq!(out.lost, sum(Pick::Lost), "{period:?}");
            assert_eq!(out.open, sum(Pick::Open), "{period:?}");
            assert_eq!(out.created, sum(Pick::Created), "{period:?}");
            for stage in &out.stages {
                assert_eq!(stage.now, sum(Pick::Stage(stage.stage)), "{period:?}");
            }
            for r in &out.reasons {
                assert_eq!(r.lost, sum(Pick::Reason(r.reason.clone())), "{period:?}");
            }
        }
    }
}
