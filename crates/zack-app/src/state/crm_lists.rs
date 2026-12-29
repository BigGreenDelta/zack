//! The lists of contacts, companies and deals, and the board: which view is open, what it shows, what
//! is selected, and everything that is typed right in them.
use super::crm::Field;
use super::*;
use crate::sync::No;
use crate::table::Memo;
use chrono::{Datelike, NaiveDate};
use rune::KeyEvent;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::Arc;
use zack_proto::crm_fields::{self, Known};
use zack_proto::rules::{self, Order, Plan, Record, fold};
use zack_proto::{CrmLayout, Is, Rule, RuleGroup, RuleValue, Rules, Scope, Short, Sort};

pub mod entry;
use super::crm_field::{
    Choice, Unfit, name as field_name, patch, read_cash, value as value_of,
};
use super::crm_merge::{plain_company, plain_domain};
use entry::{Entry, Ground, Look, picks, several, wire};

/// The tabs that every team has. A saved view is a tab with its own ID.
const ALL: &str = "all";
const MINE: &str = "mine";
const NOBODY: &str = "nobody";
const CLOSING: &str = "closing";
const STALE: &str = "stale";
const UNPLANNED: &str = "unplanned";

#[derive(Clone, Debug)]
pub enum Do {
    /// Opens a view.
    Tab(String),
    /// What can be done with the view that is open.
    TabMenu,
    /// Asks for another name of a view, and who sees it.
    NameView(String),
    ViewPrivate(bool),
    ViewNamed,
    /// Forgets what was changed about the view.
    ResetView,
    RemoveView(String),
    Layout(CrmLayout),
    PipelineMenu,
    /// Empty for all of them.
    Pipeline(String),
    SortMenu,
    /// Up, then down, then as it was.
    Sort(String),
    Columns,
    /// Shows a column or hides it.
    Column(String),
    /// Puts a column where another one stands.
    ColumnTo(String, usize),
    HeadMenu(String),
    /// No filter and no search.
    ShowAll,
    /// Only what has this value in this field, or no longer.
    Only(String, String),
    Pick(String),
    PickTo(String),
    PickAll,
    Unpick,
    /// A menu with the values of a field, for one record or several.
    Ask(&'static str, Vec<RecordId>),
    Set(&'static str, Vec<RecordId>, Value),
    /// Starts to type in a cell.
    Edit(String, String),
    /// Takes what is offered at this place.
    Take(usize),
    /// Saves the cell. Then goes on to the next or the last one.
    Done(i32),
    Leave,
    Add,
    /// Although somebody with this name is there.
    AddAnyway,
    /// The longer form for what is typed.
    Longer,
    FormTake(usize, usize),
    FormDone,
    /// Cards that were dropped on a column, beside another card or on top.
    Drop(Vec<String>, String, Beside),
    /// The card under the cursor goes this many columns and places on.
    Step(i32, i32),
    Fold(String),
}
/// Next to which card, and whether below it.
pub type Beside = Option<(String, bool)>;
fn act_of(act: Do) -> Act {
    Act::Crm(CrmAct::Lists(act))
}

/// The dialogs of this module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sheet {
    /// Fields of a new record, or those that a stage needs.
    Form,
    /// The name of a view and who sees it.
    View,
    Columns,
}
/// What somebody changed about a view, but for its filter, which `crm_rules` has. It stays on this computer until it is saved in the view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changed {
    /// Empty for the usual order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<Vec<Sort>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<CrmLayout>,
    /// Empty for all pipelines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<String>,
}
/// How somebody looks at the lists, remembered on this computer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The open tab of each kind.
    tab: BTreeMap<String, String>,
    changed: BTreeMap<String, Changed>,
    wide: BTreeMap<String, f32>,
    /// Columns of a board that are not as they are at first: the closed stages stand folded.
    turned: BTreeSet<String>,
}
/// The cell somebody types in.
pub struct Typing {
    pub on: RecordId,
    pub entry: Entry,
    seen: Option<crate::sync::Seen>,
    /// What stood there, to save only what is another value.
    was: Value,
}
impl Typing {
    /// The record and the field, to tell one cell from another.
    pub(crate) fn at(&self) -> (String, String) {
        (self.on.id.to_string(), self.entry.field.clone())
    }
}
/// What a form is for.
#[derive(Clone, Debug, PartialEq)]
pub enum For {
    New(CrmKind),
    /// Deals on their way to a stage that needs something.
    Stage(Move),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub ids: Vec<String>,
    pub stage: String,
    /// Where they stand in it.
    places: Vec<f64>,
    /// By hand, which is heard.
    dropped: bool,
    /// The deals as they were before the form asked for something, so it writes over nobody.
    seen: Vec<Option<sync::Seen>>,
}
pub struct Form {
    pub what: For,
    pub entries: Vec<Entry>,
}
#[derive(Default)]
pub struct Naming {
    /// The view that gets another name.
    pub of: String,
    pub name: TextEdit,
    pub private: bool,
}
/// Where a card would land.
#[derive(Clone, Debug, PartialEq)]
pub struct Aim {
    pub column: String,
    pub beside: Beside,
}
/// A header cell in the hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub column: usize,
    pub to: usize,
    pub dx: f32,
    /// Let go so far below the header, the column is hidden.
    pub away: bool,
}

/// What this module remembers.
#[derive(Default)]
pub struct Local {
    kept: Kept,
    /// Another number after every change here that decides what a list shows.
    turn: u64,
    /// The tab of each kind whose filter holds.
    loaded: BTreeMap<&'static str, String>,
    ground: Memo<Ground>,
    people: Memo<People>,
    list: Memo<List>,
    /// How often a list was worked out. A test holds it to once for each change.
    pub worked: Cell<usize>,
    /// The words to look for, in this list.
    pub find: TextEdit,
    /// The kind that was looked at last.
    last: Option<(CrmKind, Option<String>)>,
    pub add: TextEdit,
    /// Who the typed line would add once more.
    pub already: Option<(RecordId, bool)>,
    cur: [String; 3],
    /// Its place, for when it goes away.
    place: usize,
    /// The column of the cursor. It shows once the keys moved it.
    pub col: usize,
    pub col_shown: bool,
    pub sel: BTreeSet<String>,
    /// Where a range begins.
    from: String,
    /// The last press on a row: when, and what was open beside the list before it.
    pressed: Option<(f64, String, Option<RecordId>)>,
    pub cell: Option<Typing>,
    pub form: Option<Form>,
    pub naming: Naming,
    pub columns: TextEdit,
    pub aim: Option<Aim>,
    pub held: Option<Held>,
}

// ── What a list shows ──────────────────────────────────────────────────────

/// The people in the shape of the protocol, which is the one that rules read.
#[derive(Default)]
pub struct People(Vec<(Arc<Contact>, Arc<zack_proto::Contact>)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Sum {
    pub currency: String,
    pub cents: i64,
    pub weighted: i64,
}
/// A column of a board.
pub struct Column {
    /// A stage or a lifecycle, empty for what has none.
    pub key: String,
    pub rows: Vec<usize>,
    pub sums: Vec<Sum>,
}
/// What a view shows, worked out once for every change.
pub struct List {
    pub of: CrmKind,
    /// How many there are, whatever the view shows of them.
    pub all: usize,
    /// Where each record stands in its table, in the order they are shown.
    pub rows: Vec<usize>,
    pub sums: Vec<Sum>,
    pub columns: Vec<Column>,
    people: Arc<People>,
}
impl List {
    pub fn record<'a>(&'a self, db: &'a Db, n: usize) -> Option<Record<'a>> {
        Some(match self.of {
            CrmKind::Contact => Record::Contact(&self.people.0.get(n)?.1),
            CrmKind::Company => Record::Company(&db.companies.get(n)?.is),
            CrmKind::Deal => Record::Deal(&db.deals.get(n)?.is),
            CrmKind::Task => return None,
        })
    }
    pub fn id<'a>(&self, db: &'a Db, n: usize) -> &'a str {
        id_at(db, self.of, n)
    }
    /// The rows as they stand on screen, column by column on a board.
    fn order(&self) -> Vec<usize> {
        if self.columns.is_empty() {
            return self.rows.clone();
        }
        let all = self.columns.iter().flat_map(|c| &c.rows);
        all.copied().collect()
    }
}
fn id_at(db: &Db, of: CrmKind, n: usize) -> &str {
    match of {
        CrmKind::Contact => db.contacts.get(n).map(|c| &*c.id),
        CrmKind::Company => db.companies.get(n).map(|c| &*c.id),
        CrmKind::Deal => db.deals.get(n).map(|d| &*d.id),
        CrmKind::Task => None,
    }
    .unwrap_or_default()
}
/// A record and its place, to sort both together.
#[derive(Clone, Copy)]
struct Placed<'a>(usize, Record<'a>);
impl<'a> From<Placed<'a>> for Record<'a> {
    fn from(p: Placed<'a>) -> Self {
        p.1
    }
}
fn add_up<'a>(deals: impl Iterator<Item = &'a Deal>, pipelines: &[Pipeline]) -> Vec<Sum> {
    let mut sums: Vec<Sum> = vec![];
    for d in deals {
        let Some(cents) = d.cents else { continue };
        let likely = rules::probability(d, pipelines).unwrap_or(0);
        let weighted = (cents as f64 * f64::from(likely) / 100.0).round() as i64;
        match sums.iter_mut().find(|s| s.currency == d.currency) {
            Some(s) => (s.cents, s.weighted) = (s.cents + cents, s.weighted + weighted),
            None => sums.push(Sum {
                currency: d.currency.clone(),
                cents,
                weighted,
            }),
        }
    }
    sums.sort_by(|a, b| b.cents.cmp(&a.cents).then(a.currency.cmp(&b.currency)));
    sums
}
fn short<const N: usize>(text: &str) -> Short<N> {
    Short::new(text).unwrap_or_default()
}
fn rule(field: &str, is: Is, value: Option<RuleValue>) -> Rule {
    Rule {
        field: short(field),
        is,
        value,
        or_empty: None,
    }
}
/// The filter that a chip on a card stands for.
pub fn only(field: &str, value: &str) -> Rule {
    rule(field, Is::AnyOf, Some(RuleValue::Text(short(value))))
}
/// What a tab that every team has asks for.
fn rules_of(of: CrmKind, tab: &str) -> Option<Rules> {
    let text = |t: &str| Some(RuleValue::Text(short(t)));
    let open = || rule("state", Is::Is, text("open"));
    let all = match tab {
        MINE => vec![rule("owner", Is::Is, text("me"))],
        NOBODY => vec![rule("owner", Is::Empty, None)],
        CLOSING => vec![open(), rule("close_on", Is::ThisMonth, None)],
        STALE => vec![rule("stale", Is::Is, Some(RuleValue::Yesno(true)))],
        // Neither a task with a day nor a step that is still ahead.
        UNPLANNED if of == CrmKind::Deal => vec![open(), rule("next_task", Is::Empty, None)],
        UNPLANNED => vec![
            rule("next_task", Is::Empty, None),
            Rule {
                or_empty: Some(true),
                ..rule("next_on", Is::Before, text("today"))
            },
        ],
        _ => return None,
    };
    let any = vec![RuleGroup { all }];
    Some(Rules { any })
}
impl State {
    /// The kind of the list on screen. Tasks have their own.
    pub fn crm_kind(&self) -> CrmKind {
        let kind = self.crm_screen().kind();
        let kind = kind.filter(|k| *k != CrmKind::Task);
        kind.unwrap_or(CrmKind::Contact)
    }
    /// What the open tab and the changes to it are kept under. The contacts of a project have their
    /// own, or a filter of the whole list would hide some of them.
    fn crm_place(&self) -> &'static str {
        match self.crm_project() {
            Some(_) => "project",
            None => kind_key(self.crm_kind()),
        }
    }
    /// The key of the open view: one of the tabs that are always there, or the ID of a saved one.
    pub fn crm_tab(&self) -> &str {
        let tab = self.crm.lists.kept.tab.get(self.crm_place());
        let tab = tab.map_or(ALL, |t| t);
        match self.crm_tabs().iter().any(|t| t.0 == tab) {
            true => tab,
            false => ALL,
        }
    }
    /// All tabs with their names.
    pub fn crm_tabs(&self) -> Vec<(&str, &str)> {
        let of = self.crm_kind();
        let mut out = vec![
            (ALL, t!("state.all")),
            (MINE, t!("phone.mine")),
            (NOBODY, t!("crm_table.unassigned")),
        ];
        if of != CrmKind::Company {
            out.push((UNPLANNED, t!("crm_table.no_next_step")));
        }
        if of == CrmKind::Deal {
            out.push((CLOSING, t!("crm_table.closing_this_month")));
            out.push((STALE, t!("crm_rules.stale")));
        }
        let mine = |v: &&Rec<CrmView>| {
            v.of == of
                && !v.archived
                && (v.visibility == Scope::Workspace || Some(v.is.owner) == self.me_id())
        };
        let mut own: Vec<_> = self.db.crm_views.iter().filter(mine).collect();
        own.sort_by(|a, b| a.position.total_cmp(&b.position));
        out.extend(own.into_iter().map(|v| (&*v.id, &*v.name)));
        out
    }
    /// The saved view that is open.
    pub fn crm_view(&self) -> Option<&Rec<CrmView>> {
        self.db.crm_views.by_id(self.crm_tab())
    }
    /// What the changes to the open view are kept under. The usual tabs have the same names in every
    /// list.
    fn changed_key(&self) -> String {
        match self.crm_view() {
            Some(v) => v.id.clone(),
            None => format!("{}-{}", self.crm_place(), self.crm_tab()),
        }
    }
    fn changed(&self) -> Option<&Changed> {
        self.crm.lists.kept.changed.get(&self.changed_key())
    }
    pub fn crm_changed(&self) -> bool {
        self.changed().is_some_and(|c| *c != Changed::default())
    }
    /// The order somebody asked for. Empty for the usual one.
    pub fn crm_sort(&self) -> &[Sort] {
        match self.changed().and_then(|c| c.sort.as_ref()) {
            Some(sort) => sort,
            None => {
                let view = self.crm_view().and_then(|v| v.is.sort.as_deref());
                view.unwrap_or_default()
            }
        }
    }
    pub fn crm_board(&self) -> bool {
        let of = self.crm_kind();
        let layout = self.changed().and_then(|c| c.layout);
        let layout = layout.or(self.crm_view().map(|v| v.layout));
        // Whoever opens the deals wants to see where they stand.
        let usual = match of == CrmKind::Deal && self.crm_tab() != STALE {
            true => CrmLayout::Board,
            false => CrmLayout::List,
        };
        layout.unwrap_or(usual) == CrmLayout::Board
    }
    /// The pipeline that is shown. A board always has one, a list can show all.
    pub fn crm_pipeline(&self) -> Option<&Rec<Pipeline>> {
        if self.crm_kind() != CrmKind::Deal {
            return None;
        }
        let said = self.changed().and_then(|c| c.pipeline.clone());
        let said = said.or_else(|| Some(self.crm_view()?.pipeline?.to_string()));
        let found = said.and_then(|id| self.db.pipelines.by_id(&id));
        let found = found.filter(|p| !p.archived);
        found.or_else(|| {
            let first = self.db.open_pipelines().next();
            first.filter(|_| self.crm_board())
        })
    }
    /// The columns that are shown, by the names of their fields. The name of a record is always the
    /// first. A field that is gone is left out.
    pub fn crm_columns(&self) -> Vec<String> {
        let of = self.crm_kind();
        let ground = self.crm_ground();
        let said = self.changed().and_then(|c| c.columns.as_ref());
        let said = said.or(self.crm_view().and_then(|v| v.is.columns.as_ref()));
        let mut all = match said {
            Some(all) => all.clone(),
            None => {
                let usual = crm_fields::columns(of).iter();
                usual.map(|c| (*c).to_owned()).collect()
            }
        };
        all.retain(|c| {
            let field = ground.find(of, c);
            c != "name"
                && field.is_some_and(|f| f.column() && !matches!(f, Known::Own(f) if f.archived))
        });
        all.insert(0, "name".into());
        all
    }
    pub fn crm_wide(&self, column: &str) -> f32 {
        let of = self.crm_kind();
        let kept = &self.crm.lists.kept.wide;
        if let Some(wide) = kept.get(&format!("{}.{column}", kind_key(of))) {
            return *wide;
        }
        use crm_fields::{Holds::*, Points};
        let ground = self.crm_ground();
        match ground.find(of, column).map(|f| f.holds()) {
            _ if column == "name" => 232.0,
            Some(Mail | Link) => 200.0,
            Some(Many(Points::Company | Points::Contact) | One(Points::Company)) => 176.0,
            Some(Money | Date | Moment) => 132.0,
            Some(Number | Percent | Yesno) => 112.0,
            // With the steps on the way there.
            Some(One(Points::Stage)) => 188.0,
            Some(One(Points::Person) | Choice) => 136.0,
            _ => 148.0,
        }
    }
    pub(crate) fn set_crm_wide(&mut self, column: &str, wide: f32) {
        let key = format!("{}.{column}", kind_key(self.crm_kind()));
        let wide = wide.round().clamp(72.0, 640.0);
        self.crm.lists.kept.wide.insert(key, wide);
    }
    /// A column has got its width.
    pub(crate) fn keep_crm_wide(&self) {
        self.save_prefs();
    }
    pub fn crm_ground(&self) -> Arc<Ground> {
        let db = &self.db;
        let of = [db.fields.turn(), db.pipelines.turn()];
        self.crm.lists.ground.get(of, || Ground {
            fields: db.fields.iter().map(|f| f.is.clone()).collect(),
            pipelines: db.pipelines.iter().map(|p| p.is.clone()).collect(),
        })
    }
    /// Whoever looks, for the rules of the protocol.
    pub fn crm_seen<'a>(&'a self, ground: &'a Ground, others: &'a Look<'a>) -> rules::Seen<'a> {
        rules::Seen {
            me: self.me_id().unwrap_or_default(),
            now: self.now(),
            zone: &self.db.days,
            fields: &ground.fields,
            pipelines: &ground.pipelines,
            others,
        }
    }
    /// The records of the open view. Asked for as often as somebody likes, it is worked out only when
    /// something it depends on is another one.
    pub fn crm_list(&self) -> Arc<List> {
        let (db, local, of) = (&self.db, &self.crm.lists, self.crm_kind());
        let sort = self.crm_sort();
        let rules = crm_rules::now(self, of);
        let mut asked = rules.into_iter().flat_map(|r| &r.any).flat_map(|g| &g.all);
        let next = |f: &str| f == "next_task";
        let tasks = asked.any(|r| next(&r.field)) || sort.iter().any(|x| next(&x.field));
        // An hour is short enough for "today" and for a deal that stands still.
        let hour = self.now().timestamp() / 3600;
        let turns = [
            local.turn,
            crm_rules::turn(self),
            of as u64,
            db.contacts.turn(),
            db.companies.turn(),
            db.deals.turn(),
            db.pipelines.turn(),
            db.fields.turn(),
            db.crm_views.turn(),
            db.labels.turn(),
            db.who.turn(),
            if tasks { db.issues.turn() } else { 0 },
            hour as u64,
            self.crm_project().map_or(0, |p| {
                let mut h = std::hash::DefaultHasher::new();
                std::hash::Hash::hash(p, &mut h);
                std::hash::Hasher::finish(&h)
            }),
        ];
        local.list.get(turns, || self.work_out(of, rules, sort))
    }
    fn work_out(&self, of: CrmKind, rules: Option<&Rules>, sort: &[Sort]) -> List {
        let (db, local) = (&self.db, &self.crm.lists);
        local.worked.set(local.worked.get() + 1);
        let of_people = [db.contacts.turn(), db.who.turn(), db.projects.turn()];
        let people = local.people.get(of_people, || {
            let one = |c: &Arc<Contact>| (c.clone(), Arc::new(c.wire(db)));
            People(db.contacts.iter().map(one).collect())
        });
        let mut list = List {
            of,
            all: 0,
            rows: vec![],
            sums: vec![],
            columns: vec![],
            people,
        };
        let ground = self.crm_ground();
        let others = Look(db);
        let seen = self.crm_seen(&ground, &others);
        let find = local.find.text.trim();
        let find = (!find.is_empty()).then_some(find);
        // A rule about a field that is gone would hide everything. Without it more is shown.
        let plan = Plan::new(of, rules, find, &seen).or_else(|_| Plan::new(of, None, find, &seen));
        let Ok(plan) = plan else { return list };
        let count = match of {
            CrmKind::Contact => db.contacts.len(),
            CrmKind::Company => db.companies.len(),
            _ => db.deals.len(),
        };
        let here = |n: &usize| match self.crm_project() {
            Some(p) => db.contacts.get(*n).is_some_and(|c| c.project == p),
            None => true,
        };
        list.all = (0..count).filter(here).count();
        let board = self.crm_board();
        let pipeline = self.crm_pipeline().map(|p| p.is.id);
        let mut rows: Vec<Placed> = (0..count)
            .filter(here)
            .filter_map(|n| Some(Placed(n, list.record(db, n)?)))
            .filter(|p| match p.1 {
                Record::Deal(d) => pipeline.is_none_or(|id| d.pipeline == id),
                _ => true,
            })
            .filter(|p| plan.fits(p.1, &seen))
            .collect();
        let by_hand = [Sort {
            field: short("position"),
            down: None,
        }];
        let sort = match sort {
            [] if board && of == CrmKind::Deal => Some(&by_hand[..]),
            [] => None,
            sort => Some(sort),
        };
        let order = Order::new(of, sort, &ground.fields).or_else(|_| Order::new(of, None, &[]));
        if let Ok(order) = order {
            order.sort(&mut rows, &seen);
        }
        if sort.is_none() && of == CrmKind::Deal {
            // The day it closes is the usual order. What is over comes last, the newest first.
            let over = |p: &Placed| matches!(p.1, Record::Deal(d) if d.closed.is_some());
            let (mut closed, open): (Vec<_>, Vec<_>) = rows.into_iter().partition(over);
            closed.reverse();
            rows = open.into_iter().chain(closed).collect();
        }
        let deals = |rows: &[usize]| {
            let deals = rows.iter().filter_map(|n| db.deals.get(*n));
            add_up(deals.map(|d| &d.is), &ground.pipelines)
        };
        let columns = if board {
            let keys = self.column_keys(of);
            let mut columns: Vec<_> = keys
                .into_iter()
                .map(|key| Column {
                    key,
                    rows: vec![],
                    sums: vec![],
                })
                .collect();
            for Placed(n, record) in &rows {
                let key = column_of(*record);
                if let Some(c) = columns.iter_mut().find(|c| c.key == key) {
                    c.rows.push(*n);
                }
            }
            // Nobody without a lifecycle needs no column for it.
            columns.retain(|c| !c.key.is_empty() || !c.rows.is_empty());
            if of == CrmKind::Deal {
                for c in &mut columns {
                    c.sums = deals(&c.rows);
                }
            }
            columns
        } else {
            vec![]
        };
        let rows: Vec<usize> = rows.into_iter().map(|p| p.0).collect();
        if of == CrmKind::Deal {
            list.sums = deals(&rows);
        }
        (list.rows, list.columns) = (rows, columns);
        list
    }
    fn column_keys(&self, of: CrmKind) -> Vec<String> {
        match (of, self.crm_pipeline()) {
            (CrmKind::Deal, None) => vec![],
            (CrmKind::Deal, Some(p)) => p.is.stages.iter().map(|s| s.id.to_string()).collect(),
            _ => {
                let life = crm_fields::find(of, "lifecycle", &[]);
                let keys = life.map(|f| f.options()).unwrap_or_default();
                let all = std::iter::once("").chain(keys);
                all.map(str::to_owned).collect()
            }
        }
    }
    /// The columns of a board that show their cards.
    pub fn crm_folded(&self, key: &str) -> bool {
        let turned = self.crm.lists.kept.turned.contains(key);
        let ground = self.crm_ground();
        let stage = key.parse().ok().and_then(|id| ground.stage(id));
        stage.is_some_and(|s| s.kind != StageKind::Open) != turned
    }
    pub fn crm_cur(&self) -> &str {
        &self.crm.lists.cur[index(self.crm_kind())]
    }
    /// The cursor goes to a row, by the pointer or by a key.
    pub(crate) fn crm_go_to(&mut self, id: &str) {
        let of = index(self.crm_kind());
        self.crm.lists.cur[of] = id.into();
    }
    /// Something about the view changed: the list is worked out again, and this computer keeps it.
    fn change_crm_view(&mut self, f: impl FnOnce(&mut Changed)) {
        let key = self.changed_key();
        let all = &mut self.crm.lists.kept.changed;
        let changed = all.entry(key.clone()).or_default();
        f(changed);
        if *changed == Changed::default() {
            all.remove(&key);
        }
        self.crm_turn();
        self.save_prefs();
    }
    fn run_rules(&mut self, act: crm_rules::Do) {
        self.crm(CrmAct::Rules(act));
    }
    fn crm_turn(&mut self) {
        self.crm.lists.turn += 1;
    }
    /// The words to look for are other ones.
    pub(crate) fn crm_found(&mut self) {
        self.crm_turn();
        follow(self);
    }
    /// One word for the file with what this computer remembers.
    pub(super) fn crm_lists_word(&self) -> Option<String> {
        let kept = &self.crm.lists.kept;
        let text = serde_json::to_string(kept).ok().filter(|t| t != "{}")?;
        let empty = serde_json::to_string(&Kept::default()).ok()?;
        // The words of that file stand apart by blanks, and a name in a filter can have some.
        let whole = text.chars().map(|c| match c.is_whitespace() {
            true => format!("\\u{:04x}", c as u32),
            false => c.into(),
        });
        (text != empty).then(|| format!("crm-lists:{}", whole.collect::<String>()))
    }
    pub(super) fn read_crm_lists(&mut self, word: &str) {
        self.crm.lists.kept = serde_json::from_str(word).unwrap_or_default();
    }
}
pub fn kind_key(of: CrmKind) -> &'static str {
    match of {
        CrmKind::Contact => "contact",
        CrmKind::Company => "company",
        CrmKind::Deal => "deal",
        CrmKind::Task => "task",
    }
}
fn index(of: CrmKind) -> usize {
    (of as usize).min(2)
}
fn column_of(record: Record) -> String {
    let life = |l: Option<Lifecycle>| json!(l).as_str().unwrap_or_default().to_owned();
    match record {
        Record::Contact(c) => life(c.lifecycle),
        Record::Company(c) => life(c.lifecycle),
        Record::Deal(d) => d.stage.to_string(),
        Record::Task(_) => String::new(),
    }
}
impl Local {
    /// Every record that is selected, else the one that is meant.
    pub fn with(&self, id: &str) -> Vec<String> {
        match self.sel.contains(id) {
            true => self.sel.iter().cloned().collect(),
            false => vec![id.into()],
        }
    }
    pub fn picked(&self, r: &RecordId) -> bool {
        self.sel.contains(&r.id)
    }
}

// ── What somebody does ─────────────────────────────────────────────────────

pub(super) fn act(s: &mut State, act: Do) {
    match act {
        Do::Tab(tab) if tab == s.crm_tab() => tab_menu(s, "tab-on"),
        Do::Tab(tab) => {
            let of = s.crm_place();
            s.crm.lists.kept.tab.insert(of.into(), tab);
            s.crm.lists.sel.clear();
            s.crm_turn();
            s.save_prefs();
            follow(s);
        }
        Do::TabMenu => tab_menu(s, "crm-view-menu"),
        Do::NameView(of) => {
            let Some(view) = s.db.crm_views.by_id(&of) else {
                return;
            };
            s.crm.lists.naming = Naming {
                name: TextEdit::new(&*view.name),
                private: view.visibility == Scope::Private,
                of,
            };
            s.ov = Some(Overlay::Crm(crm::Sheet::Lists(Sheet::View)));
        }
        Do::ViewPrivate(private) => {
            // A title that the rules made says no name of somebody that only some people see.
            let naming = &s.crm.lists.naming;
            let view = s.db.crm_views.by_id(&naming.of);
            let title = view.and_then(|v| {
                let rules = v.is.rules.as_ref()?;
                let titles = [
                    s.rules_title(v.of, &rules.any),
                    s.rules_title(v.of, &s.shared_rules(v.of, rules).any),
                ];
                let made = titles.contains(&naming.name.text);
                made.then(|| titles[usize::from(!private)].clone())
            });
            if let Some(title) = title.filter(|t| !t.is_empty()) {
                s.crm.lists.naming.name = TextEdit::new(title);
            }
            s.crm.lists.naming.private = private;
        }
        Do::ViewNamed => view_named(s),
        Do::ResetView => {
            let key = s.changed_key();
            s.crm.lists.kept.changed.remove(&key);
            s.crm_turn();
            s.save_prefs();
            s.run_rules(crm_rules::Do::Reset);
            follow(s);
        }
        Do::RemoveView(id) => {
            let name = s.db.crm_views.by_id(&id).map(|v| v.name.clone());
            let msg = t!(
                "contacts.removed",
                name = contacts::brief(&name.unwrap_or_default())
            );
            s.crm.lists.kept.changed.remove(&id);
            s.save_setup(msg, crm::SetUp::View, &id, json!({"archived": true}));
            follow(s);
        }
        Do::Layout(layout) => {
            s.change_crm_view(|c| c.layout = Some(layout));
            follow(s);
        }
        Do::PipelineMenu => {
            let now = s.crm_pipeline().map(|p| p.id.clone());
            let item = |id: &str, text: &str| MenuItem {
                glyph: Glyph::None,
                text: text.into(),
                on: now.as_deref().unwrap_or_default() == id,
                act: act_of(Do::Pipeline(id.into())),
            };
            let mut items: Vec<_> =
                s.db.open_pipelines()
                    .map(|p| item(&p.id, &p.name))
                    .collect();
            if !s.crm_board() {
                items.insert(0, item("", t!("crm_table.all_pipelines")));
            }
            s.menu(About::Nothing, "", "crm-pipeline", items);
        }
        Do::Pipeline(id) => {
            s.change_crm_view(|c| c.pipeline = Some(id));
            follow(s);
        }
        Do::SortMenu => sort_menu(s),
        Do::Sort(field) => {
            let sort = match s.crm_sort() {
                [x, ..] if *x.field == *field && x.down != Some(true) => vec![(field, true)],
                [x, ..] if *x.field == *field => vec![],
                _ if field.is_empty() => vec![],
                _ => vec![(field, false)],
            };
            let sort = sort.into_iter().map(|(field, down)| Sort {
                field: short(&field),
                down: down.then_some(true),
            });
            let sort = sort.collect();
            s.change_crm_view(|c| c.sort = Some(sort));
        }
        Do::Columns => {
            s.crm.lists.columns = TextEdit::default();
            s.ov = Some(Overlay::Crm(crm::Sheet::Lists(Sheet::Columns)));
        }
        Do::Column(name) => {
            let mut all = s.crm_columns();
            match all.iter().position(|c| *c == name) {
                Some(at) => drop(all.remove(at)),
                None => all.push(name),
            }
            set_columns(s, all);
        }
        Do::ColumnTo(name, to) => {
            let mut all = s.crm_columns();
            if let Some(at) = all.iter().position(|c| *c == name).filter(|at| *at > 0) {
                let name = all.remove(at);
                all.insert(to.clamp(1, all.len()), name);
                set_columns(s, all);
            }
        }
        Do::HeadMenu(name) => head_menu(s, &name),
        Do::ShowAll => {
            s.crm.lists.find = TextEdit::default();
            s.run_rules(crm_rules::Do::Clear);
            s.crm_found();
        }
        Do::Only(field, value) => {
            let of = s.crm_kind();
            crm_rules::flip(s, of, &only(&field, &value));
            follow(s);
        }
        Do::Pick(id) => {
            let sel = &mut s.crm.lists.sel;
            if !sel.remove(&id) {
                sel.insert(id.clone());
            }
            s.crm.lists.from.clone_from(&id);
            s.crm_go_to(&id);
        }
        Do::PickTo(id) => {
            let list = s.crm_list();
            let order = list.order();
            let at = |id: &str| order.iter().position(|n| list.id(&s.db, *n) == id);
            let from = at(&s.crm.lists.from).or_else(|| at(s.crm_cur()));
            if let (Some(a), Some(b)) = (from, at(&id)) {
                let range = &order[a.min(b)..=a.max(b)];
                let ids: Vec<_> = range.iter().map(|n| list.id(&s.db, *n).into()).collect();
                s.crm.lists.sel.extend(ids);
                s.crm_go_to(&id);
            }
        }
        Do::PickAll => {
            let list = s.crm_list();
            let all: BTreeSet<String> = list
                .rows
                .iter()
                .map(|n| list.id(&s.db, *n).into())
                .collect();
            s.crm.lists.sel = match s.crm.lists.sel == all {
                true => BTreeSet::new(),
                false => all,
            };
        }
        Do::Unpick => s.crm.lists.sel.clear(),
        Do::Ask(field, all) => {
            let items = value_items(s, field, &all);
            let ground = s.crm_ground();
            let title = ground.find(s.crm_kind(), field);
            let title = title.map_or("", |f| field_name(&f)).to_owned();
            let bar = format!("crm-bulk-{field}");
            let anchor = match s.crm.lists.sel.is_empty() {
                true => row(s).unwrap_or_default(),
                false => bar,
            };
            let about = match &all[..] {
                [one] => About::Record(one.clone(), field),
                _ => About::Nothing,
            };
            s.menu(about, &title, &anchor, items);
        }
        Do::Set(field, all, value) => set(s, field, all, value),
        Do::Edit(id, field) => edit(s, &id, &field),
        Do::Take(at) => take(s, at),
        Do::Done(step) => done(s, step),
        Do::Leave => s.crm.lists.cell = None,
        Do::Add => add_typed(s, false),
        Do::AddAnyway => add_typed(s, true),
        Do::Longer => longer(s),
        Do::FormTake(n, at) => form_take(s, n, at),
        Do::FormDone => form_done(s),
        Do::Drop(ids, column, beside) => drop_on(s, ids, &column, beside),
        Do::Step(columns, places) => step(s, columns, places),
        Do::Fold(key) => {
            let turned = &mut s.crm.lists.kept.turned;
            if !turned.remove(&key) {
                turned.insert(key);
            }
            s.save_prefs();
        }
    }
}

fn tab_menu(s: &mut State, anchor: &str) {
    let item = |icon, text: &str, act| MenuItem {
        glyph: Glyph::Icon(icon),
        text: text.into(),
        on: false,
        act: act_of(act),
    };
    let mut items = vec![];
    let view = s.crm_view();
    let own = view.filter(|v| Some(v.is.owner) == s.me_id() || s.db.is_admin());
    if s.crm_changed() || crm_rules::strayed(s, s.crm_kind()) {
        if s.rules_view(s.crm_kind()).is_some() {
            items.push(MenuItem {
                act: crm_rules::Do::Update.into(),
                ..item(&icons::CHECK, t!("crm_table.save_changes"), Do::Unpick)
            });
        }
        items.push(item(
            &icons::UNDO,
            t!("crm_table.reset_view"),
            Do::ResetView,
        ));
    }
    items.push(MenuItem {
        act: crm_rules::Do::Save.into(),
        ..item(
            &icons::PLUS,
            t!("linear-lists.save_as_new_view"),
            Do::Unpick,
        )
    });
    if let Some(v) = own {
        let id = v.id.clone();
        let name = t!("crm_table.rename_or_share");
        items.push(item(&icons::PEN, name, Do::NameView(id.clone())));
        items.push(item(
            &icons::ARCHIVE,
            t!("contacts.remove"),
            Do::RemoveView(id),
        ));
    }
    s.menu(About::Nothing, "", anchor, items);
}
fn view_named(s: &mut State) {
    let naming = &s.crm.lists.naming;
    let name = naming.name.text.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let who = match naming.private {
        true => Scope::Private,
        false => Scope::Workspace,
    };
    let id = naming.of.clone();
    s.ov = None;
    let msg = t!("crm_table.view_saved", name = name);
    let mut data = json!({"name": name, "visibility": who});
    if who == Scope::Workspace
        && let Some(view) = s.db.crm_views.by_id(&id)
        && let Some(rules) = &view.is.rules
    {
        let shared = s.shared_rules(view.of, rules);
        if shared != *rules {
            data["rules"] = json!((!shared.any.is_empty()).then_some(shared));
        }
    }
    s.save_setup(msg, crm::SetUp::View, &id, data);
}
fn sort_menu(s: &mut State) {
    let of = s.crm_kind();
    let ground = s.crm_ground();
    let now = s.crm_sort().first();
    let shown = s.crm_columns();
    let usual = match s.crm_board() && of == CrmKind::Deal {
        true => t!("crm_table.by_hand").to_owned(),
        false => {
            let field = ground.find(of, crm_fields::order(of));
            t!(
                "crm_table.usual_order",
                field = field.map_or("", |f| field_name(&f))
            )
        }
    };
    let mut items = vec![MenuItem {
        glyph: Glyph::None,
        text: usual,
        on: now.is_none(),
        act: act_of(Do::Sort(String::new())),
    }];
    let all = crm_fields::all(of, &ground.fields);
    // First what the columns show, then the rest.
    let place = |f: &Known| shown.iter().position(|c| *c == f.name()).unwrap_or(99);
    let mut all: Vec<_> = all
        .into_iter()
        .filter(|f| f.sorts() && f.column())
        .collect();
    all.sort_by_key(place);
    for f in all {
        let on = now.filter(|x| *x.field == *f.name());
        let glyph = match on.map(|x| x.down == Some(true)) {
            None => Glyph::None,
            Some(true) => Glyph::Icon(&icons::ARROWDOWN),
            Some(false) => Glyph::Icon(&icons::ARROWUP),
        };
        items.push(MenuItem {
            glyph,
            text: field_name(&f).into(),
            on: on.is_some(),
            act: act_of(Do::Sort(f.name().into_owned())),
        });
    }
    s.menu(About::Nothing, "", "crm-sort", items);
}
fn head_menu(s: &mut State, name: &str) {
    let item = |icon, text: &str, act| MenuItem {
        glyph: Glyph::Icon(icon),
        text: text.into(),
        on: false,
        act: act_of(act),
    };
    let ground = s.crm_ground();
    let field = ground.find(s.crm_kind(), name);
    let mut items = vec![];
    if field.is_some_and(|f| f.sorts()) {
        items.push(item(
            &icons::ARROWUP,
            t!("actions.sort"),
            Do::Sort(name.into()),
        ));
    }
    if name != "name" {
        let at = s.crm_columns().iter().position(|c| c == name).unwrap_or(1);
        let to = |to| Do::ColumnTo(name.into(), to);
        if at > 1 {
            items.push(item(&icons::CHEVL, t!("crm_table.move_left"), to(at - 1)));
        }
        if at + 1 < s.crm_columns().len() {
            items.push(item(&icons::CHEV, t!("crm_table.move_right"), to(at + 1)));
        }
        items.push(item(
            &icons::X,
            t!("linear-lists.hide_column"),
            Do::Column(name.into()),
        ));
    }
    items.push(item(
        &icons::SLIDERS,
        t!("crm_table.choose_columns"),
        Do::Columns,
    ));
    s.menu(About::Nothing, "", &format!("crm-head-{name}"), items);
}
fn set_columns(s: &mut State, all: Vec<String>) {
    let usual = crm_fields::columns(s.crm_kind());
    let same = s.crm_view().is_none() && all.iter().eq(usual.iter());
    s.change_crm_view(|c| c.columns = (!same).then_some(all));
}

// ── Values of one record or several ────────────────────────────────────────

/// What a menu offers for a field. With several records it marks what all of them have.
fn value_items(s: &State, field: &'static str, all: &[RecordId]) -> Vec<MenuItem> {
    let of = all.first().map_or(s.crm_kind(), |r| r.kind);
    let ground = s.crm_ground();
    let Some(known) = ground.find(of, field) else {
        return vec![];
    };
    let now = all.iter().map(|r| s.record_field(r, field));
    let now: Vec<Value> = now
        .map(|v| serde_json::from_str(&v.unwrap_or_default()).unwrap_or_default())
        .collect();
    let has = |v: &Value, now: &Value| match now {
        Value::Array(all) => all.contains(v),
        now => now == v,
    };
    // Something to take away is offered only if there is something.
    let some = now.iter().find(|v| !v.is_null()).cloned();
    let asked = Entry {
        value: some.unwrap_or_default(),
        ..Entry::default()
    };
    let mut offers = s.choices_for(&known, &asked);
    if field == "stage" {
        // Deals stay in their pipeline. Another one is a field of its own.
        let first = all.first().and_then(|r| s.db.deal(&r.id));
        let line = first.and_then(|d| s.db.pipeline(&d.pipeline));
        let has = |v: &Value| {
            let id = v.as_str().unwrap_or_default();
            line.is_none_or(|p| p.is.stages.iter().any(|x| x.id.to_string() == id))
        };
        offers.retain(|c| has(&c.value));
        for c in &mut offers {
            let id = c.value.as_str().and_then(|id| id.parse().ok());
            if let Some(stage) = id.and_then(|id| ground.stage(id)) {
                c.text = stage.name.to_string();
            }
        }
    }
    let item = |c: Choice| MenuItem {
        glyph: c.glyph,
        text: c.text,
        on: now.iter().all(|n| has(&c.value, n)),
        act: act_of(Do::Set(field, all.to_vec(), c.value)),
    };
    offers.into_iter().map(item).collect()
}
/// The same as entries below an action, for a right-click.
pub(super) fn choices(s: &State, act: &Do) -> Vec<MenuItem> {
    match act {
        Do::Ask(field, all) => value_items(s, field, all),
        _ => vec![],
    }
}
/// The words for a change of a field.
fn changed_words(s: &State, field: &Known, all: &[RecordId]) -> String {
    let field = field_name(field);
    match all {
        [one] => {
            let name = s.db.record_name(one).unwrap_or_default();
            t!(
                "crm_table.changed",
                field = field,
                name = contacts::brief(name)
            )
        }
        all => tn!("crm_table.changed_many", all.len(), field = field),
    }
}
fn set(s: &mut State, field: &str, all: Vec<RecordId>, value: Value) {
    let of = all.first().map_or(s.crm_kind(), |r| r.kind);
    if field == "stage" && of == CrmKind::Deal {
        let ids = all.into_iter().map(|r| r.id).collect();
        return to_stage(s, ids, value.as_str().unwrap_or_default(), None);
    }
    let ground = s.crm_ground();
    let Some(known) = ground.find(of, field) else {
        return;
    };
    let msg = changed_words(s, &known, &all);
    let now = |r: &RecordId| -> Value {
        let now = s.record_field(r, field).unwrap_or_default();
        serde_json::from_str(&now).unwrap_or_default()
    };
    let list = |v: Value| v.as_array().cloned().unwrap_or_default();
    // One of several comes to all of them, unless all have it. Then it goes.
    let plural = several(known.holds()) && !value.is_array();
    let away = plural && all.iter().all(|r| list(now(r)).contains(&value));
    let new = |r: &RecordId| match plural {
        false => value.clone(),
        true => {
            let mut has = list(now(r));
            has.retain(|v| *v != value);
            if !away {
                has.push(value.clone());
            }
            json!(has)
        }
    };
    let changes: Vec<_> = all
        .iter()
        .map(|r| (r, new(r)))
        .filter(|(r, new)| *new != now(r))
        .map(|(r, new)| (r.clone(), patch(&known.name(), new)))
        .collect();
    s.save_records(msg, changes);
    follow(s);
}

// ── A cell ─────────────────────────────────────────────────────────────────

/// Whether a card shows this field as chips, if the view has it among its columns: the labels, and
/// what somebody picks for a field that the team made.
pub fn on_cards(field: &Known) -> bool {
    use crm_fields::Holds;
    match field {
        Known::Own(_) => matches!(field.holds(), Holds::Choice | Holds::Choices),
        Known::Builtin(b) => b.name == "labels",
    }
}
/// Whether a value can be changed where it stands. A text of several lines has the page for that.
pub fn edits(field: &Known) -> bool {
    field.edits() && field.holds() != crm_fields::Holds::Long
}
fn edit(s: &mut State, id: &str, field: &str) {
    commit(s);
    let of = s.crm_kind();
    let (ground, list) = (s.crm_ground(), s.crm_list());
    let Some(known) = ground.find(of, field).filter(edits) else {
        return;
    };
    let Some(n) = place_of(&s.db, of, id) else {
        return;
    };
    let others = Look(&s.db);
    let seen = s.crm_seen(&ground, &others);
    let Some(record) = list.record(&s.db, n) else {
        return;
    };
    let now = wire(&record.value(known, &seen));
    let entry = s.entry(&known, now, currency_of(s, record));
    let on = RecordId::new(of, id);
    let new = Typing {
        was: entry.value.clone(),
        seen: s.record_seen(&on),
        entry,
        on,
    };
    if let Some(at) = s.crm_columns().iter().position(|c| c == field) {
        s.crm.lists.col = at;
    }
    s.crm_go_to(id);
    s.crm.lists.cell = Some(new);
    s.crm.focus = Some("crm-cell".into());
}
fn place_of(db: &Db, of: CrmKind, id: &str) -> Option<usize> {
    match of {
        CrmKind::Contact => db.contacts.iter().position(|c| c.id == id),
        CrmKind::Company => db.companies.iter().position(|c| c.id == id),
        CrmKind::Deal => db.deals.iter().position(|d| d.id == id),
        CrmKind::Task => None,
    }
}
/// The currency of the amounts of a record. The sums of a company have the one they were made of.
pub fn currency_of<'a>(s: &'a State, record: Record<'a>) -> &'a str {
    match record {
        Record::Deal(d) => &d.currency,
        _ => s.db.currency(),
    }
}
/// Makes what somebody picked by typing a new name, and gives its ID.
fn made(s: &mut State, field: &Known, name: &Value) -> Value {
    let kind = match field.holds() {
        crm_fields::Holds::Many(crm_fields::Points::Contact) => CrmKind::Contact,
        _ => CrmKind::Company,
    };
    let owner = s.me_id();
    let all = vec![(kind, json!({"name": name, "owner": owner}))];
    let msg = t!("contacts.added", name = name.as_str().unwrap_or_default());
    let new = s.new_records(msg, all);
    json!(new.first().map(|r| wire_id(&r.id)))
}
fn take(s: &mut State, at: usize) {
    let of = s.crm_kind();
    let ground = s.crm_ground();
    let Some(cell) = &s.crm.lists.cell else {
        return;
    };
    let Some(known) = ground.find(of, &cell.entry.field) else {
        return;
    };
    let mut offers = s.choices_for(&known, &cell.entry);
    if at >= offers.len() {
        return done(s, 0);
    }
    let choice = offers.remove(at);
    let value = match choice.new {
        true => made(s, &known, &choice.value),
        false => choice.value,
    };
    let holds = known.holds();
    let Some(cell) = &mut s.crm.lists.cell else {
        return;
    };
    cell.entry.pick(holds, value);
    cell.entry.text = TextEdit::default();
    let new = patch(&known.name(), cell.entry.value.clone());
    save_cell(s, &known, new);
    if several(holds) {
        // There can be more, so it stays open.
        s.crm.focus = Some("crm-cell".into());
    } else {
        s.crm.lists.cell = None;
    }
}
fn save_cell(s: &mut State, known: &Known, patch: Value) {
    let new = value_of(&patch, &known.name()).clone();
    let Some(cell) = &mut s.crm.lists.cell else {
        return;
    };
    if cell.was == new {
        return;
    }
    cell.was = new.clone();
    let (on, seen) = (cell.on.clone(), cell.seen.take());
    if known.name() == "stage" {
        let id = new.as_str().unwrap_or_default();
        return to_stage(s, vec![on.id], id, None);
    }
    let msg = changed_words(s, known, std::slice::from_ref(&on));
    s.save_record(msg, &on, patch, seen);
    // Whatever comes next is typed on what was just saved.
    let seen = s.record_seen(&on);
    if let Some(cell) = &mut s.crm.lists.cell {
        cell.seen = seen;
    }
}
/// Saves what was typed. False: it means nothing, and the cell says why.
fn save_typed(s: &mut State) -> bool {
    let ground = s.crm_ground();
    let of = s.crm_kind();
    let Some(cell) = &s.crm.lists.cell else {
        return true;
    };
    let Some(known) = ground.find(of, &cell.entry.field) else {
        return true;
    };
    match s.typed(&known, &cell.entry) {
        Ok(new) => {
            save_cell(s, &known, new);
            true
        }
        Err(why) => {
            if let Some(cell) = &mut s.crm.lists.cell {
                cell.entry.wrong = Some(why);
            }
            false
        }
    }
}
fn done(s: &mut State, step: i32) {
    if !save_typed(s) {
        s.crm.focus = Some("crm-cell".into());
        return;
    }
    let Some(cell) = s.crm.lists.cell.take() else {
        return;
    };
    follow(s);
    if step == 0 {
        return;
    }
    let ground = s.crm_ground();
    let columns = s.crm_columns();
    let of = s.crm_kind();
    let can = |c: &String| ground.find(of, c).is_some_and(|f| edits(&f));
    let at = columns.iter().position(|c| *c == cell.entry.field);
    let at = at.unwrap_or(0) as i32;
    let mut next = at + step;
    while let Some(name) = usize::try_from(next).ok().and_then(|n| columns.get(n)) {
        if can(name) {
            return edit(s, &cell.on.id, name);
        }
        next += step;
    }
}
/// Somebody leaves a cell: it saves what was typed. What means nothing is dropped, and that is said.
pub(super) fn commit(s: &mut State) {
    if s.crm.lists.cell.is_none() {
        return;
    }
    let ok = save_typed(s);
    if let Some(cell) = s.crm.lists.cell.take()
        && !ok
        && let Some(why) = cell.entry.wrong
    {
        s.warn(why.says(), ToastAct::None);
    }
}

// ── A new one ──────────────────────────────────────────────────────────────

/// What a typed line makes: first the company it names if nobody knows it yet.
struct Said {
    all: Vec<(CrmKind, Value)>,
    name: String,
}
/// Cut at commas, but not inside "4,200".
fn pieces(line: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut from = 0;
    let bytes = line.as_bytes();
    let digit = |n: Option<usize>| n.and_then(|n| bytes.get(n)).is_some_and(u8::is_ascii_digit);
    for (at, c) in line.char_indices() {
        let inside = c == ',' && digit(at.checked_sub(1)) && digit(Some(at + 1));
        if matches!(c, ',' | ';' | '\t') && !inside {
            out.push(&line[from..at]);
            from = at + c.len_utf8();
        }
    }
    out.push(&line[from..]);
    out.retain(|p| !p.trim().is_empty());
    out.into_iter().map(str::trim).collect()
}
fn is_domain(text: &str) -> bool {
    let bare = text
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let last = bare.rsplit('.').next().unwrap_or_default();
    bare.contains('.')
        && !bare.contains([' ', '@'])
        && last.trim_end_matches('/').chars().all(char::is_alphabetic)
        && last.len() > 1
}
/// Addresses that say nothing about where somebody works.
fn is_free_mail(host: &str) -> bool {
    const FREE: [&str; 14] = [
        "gmail",
        "googlemail",
        "outlook",
        "hotmail",
        "live",
        "yahoo",
        "icloud",
        "me",
        "gmx",
        "web",
        "t-online",
        "aol",
        "proton",
        "protonmail",
    ];
    host.split('.').next().is_some_and(|h| FREE.contains(&h))
}
impl State {
    fn company_called(&self, name: &str) -> Option<&Rec<Company>> {
        let want = plain_company(name);
        let mut all = self.db.companies.iter().map(|c| &**c);
        all.find(|c| plain_company(&c.name) == want)
    }
    fn company_at(&self, host: &str) -> Option<&Rec<Company>> {
        if host.is_empty() || is_free_mail(host) {
            return None;
        }
        let mut all = self.db.companies.iter().map(|c| &**c);
        all.find(|c| {
            let more = c.domains.iter().flatten();
            let mut all = c.domain.iter().chain(more);
            all.any(|d| d.eq_ignore_ascii_case(host))
        })
    }
    /// Who has a new record. In the list of what belongs to nobody it stays there.
    fn new_owner(&self) -> Value {
        match self.crm_tab() {
            NOBODY => Value::Null,
            _ => json!(self.me_id()),
        }
    }
    /// `made` are the companies of the lines before this one: their names and IDs.
    fn read_new(
        &self,
        kind: CrmKind,
        line: &str,
        made: &mut Vec<(String, String)>,
    ) -> Option<Said> {
        let owner = self.new_owner();
        let mut all = vec![];
        // The ID of a company with this name, which is made first if nobody knows it.
        let mut company = |name: &str, host: Option<&str>| {
            let known = made.iter().find(|m| m.0 == plain_company(name));
            if let Some(id) = known.map(|m| &m.1) {
                return json!([id]);
            }
            if let Some(c) = self.company_called(name) {
                return json!([c.id]);
            }
            let id = uuid::Uuid::new_v4().to_string();
            made.push((plain_company(name), id.clone()));
            let host = host.filter(|h| !is_free_mail(h) && self.company_at(h).is_none());
            let new = json!({"id": id, "name": name, "domain": host, "owner": owner});
            all.push((CrmKind::Company, new));
            json!([id])
        };
        let (name, data) = match kind {
            CrmKind::Contact => {
                let l = contacts::read_line(line);
                let some = |t: &str| (!t.is_empty()).then(|| t.to_owned());
                let host = l.email.split_once('@').map(|m| m.1.to_lowercase());
                let companies = match (&*l.company, host.as_deref()) {
                    ("", host) => {
                        let found = host.and_then(|h| self.company_at(h));
                        found.map_or(Value::Null, |c| json!([c.id]))
                    }
                    (name, host) => company(name, host),
                };
                let data = json!({"name": l.name, "email": some(&l.email), "companies": companies,
                    "phone": some(&l.phone), "role": some(&l.rest.join(", ")), "owner": owner});
                (l.name, data)
            }
            CrmKind::Company => {
                let mut rest = pieces(line).into_iter();
                let name = rest.next()?;
                let mut data = json!({"name": name, "owner": owner});
                if is_domain(name) {
                    data["domain"] = json!(plain_domain(name));
                }
                for p in rest {
                    let digits = p.chars().filter(char::is_ascii_digit).count();
                    let key = match p {
                        p if is_domain(p) => "domain",
                        _ if digits > 5 => "phone",
                        _ if data["city"].is_null() => "city",
                        _ => "industry",
                    };
                    data[key] = match key {
                        "domain" => json!(plain_domain(p)),
                        _ => json!(p),
                    };
                }
                (name.into(), data)
            }
            _ => {
                let mut rest = pieces(line).into_iter();
                let name = rest.next()?;
                let mut data = json!({"name": name, "owner": owner,
                    "pipeline": self.crm_pipeline().map(|p| p.is.id)});
                for p in rest {
                    if let Some((cents, currency)) =
                        read_cash(p).filter(|_| data["cents"].is_null())
                    {
                        data["cents"] = json!(cents);
                        data["currency"] = json!(currency);
                    } else if let Some(day) = contacts::day(p, self.today()) {
                        data["close_on"] = json!(day);
                    } else if let Some(c) =
                        self.db.contacts.iter().find(|c| fold(&c.name) == fold(p))
                    {
                        data["contacts"] = json!([wire_id(&c.id)]);
                    } else if data["companies"].is_null() {
                        data["companies"] = company(p, None);
                    }
                }
                (name.into(), data)
            }
        };
        if name.trim().is_empty() {
            return None;
        }
        all.push((kind, data));
        Some(Said { all, name })
    }
    /// Whoever the typed line means is there already. True: beyond doubt, by the address.
    fn known_already(&self, kind: CrmKind, line: &str) -> Option<(RecordId, bool)> {
        let line = line.trim();
        if line.is_empty() || line.contains('\n') {
            return None;
        }
        match kind {
            CrmKind::Contact => {
                let l = contacts::read_line(line);
                let mail = |c: &Contact| {
                    let mut all = std::iter::once(&c.email).chain(&c.emails);
                    !l.email.is_empty() && all.any(|m| m.eq_ignore_ascii_case(&l.email))
                };
                let named = fold(&l.name);
                // Somebody with another address is another person.
                let name = |c: &Contact| {
                    (l.email.is_empty() || c.email.is_empty()) && fold(&c.name) == named
                };
                let all = || self.db.contacts.iter();
                let found = all().find(|c| mail(c)).map(|c| (c, true));
                let found = found.or_else(|| Some((all().find(|c| name(c))?, false)));
                found.map(|(c, sure)| (RecordId::new(kind, &*c.id), sure))
            }
            CrmKind::Company => {
                let all = pieces(line);
                let mut hosts = all.iter().filter(|p| is_domain(p));
                let found = hosts.find_map(|h| self.company_at(&plain_domain(h)));
                let found = found.map(|c| (c, true));
                let found = found.or_else(|| Some((self.company_called(all.first()?)?, false)));
                found.map(|(c, sure)| (RecordId::new(kind, &*c.id), sure))
            }
            _ => None,
        }
    }
    pub(crate) fn crm_add_typed(&mut self) {
        let text = &self.crm.lists.add.text;
        self.crm.lists.already = self.known_already(self.crm_kind(), text);
    }
}
fn add_typed(s: &mut State, anyway: bool) {
    let kind = s.crm_kind();
    if let Some((on, _)) = s.crm.lists.already.clone().filter(|_| !anyway) {
        s.crm.lists.add = TextEdit::default();
        s.crm.lists.already = None;
        // Somebody of the whole list, who belongs to no project yet, comes into this one.
        let free = s.db.contact(&on.id).filter(|c| c.project.is_empty());
        if let Some(name) = free.map(|c| contacts::brief(&c.name))
            && let Some(project) = s.crm_project().map(|p| s.db.lasting_project(p))
        {
            let msg = t!("contacts.added", name = name);
            s.save_record(msg, &on, json!({ "project": project }), None);
        }
        s.crm_go_to(&on.id);
        return s.crm(CrmAct::Peek(on));
    }
    let text = s.crm.lists.add.text.clone();
    let mut all = vec![];
    let (mut names, mut made) = (vec![], vec![]);
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Some(said) = s.read_new(kind, line, &mut made) else {
            continue;
        };
        names.push(said.name);
        all.extend(said.all);
    }
    if names.is_empty() {
        s.crm.focus = Some("crm-line".into());
        return;
    }
    // The server takes no longer ones, and nobody has them.
    if names.iter().any(|n| n.chars().count() > 180) {
        let what = t!("contacts.line");
        return s.warn(t!("contacts.that_is_too_long", what = what), ToastAct::None);
    }
    if names.len() > 100 {
        return s.warn(t!("crm_table.too_many_lines"), ToastAct::None);
    }
    s.crm.lists.add = TextEdit::default();
    s.crm.lists.already = None;
    make(s, kind, &names, all);
    // The next one can be typed at once.
    s.crm.focus = Some("crm-line".into());
}
/// Makes them, puts the cursor there, and says so if the open view does not show them.
fn make(s: &mut State, kind: CrmKind, names: &[String], mut all: Vec<(CrmKind, Value)>) {
    if let Some(project) = s.crm_project().map(|p| s.db.lasting_project(p)) {
        for (_, data) in all.iter_mut().filter(|n| n.0 == kind) {
            data["project"] = json!(project);
        }
    }
    let msg = match names {
        [name] => t!("contacts.added", name = contacts::brief(name)),
        names => tn!("crm_table.added_many", names.len()),
    };
    let new = s.new_records(msg.clone(), all);
    let Some(last) = new.iter().rfind(|r| r.kind == kind) else {
        return;
    };
    let list = s.crm_list();
    let shown = list.rows.iter().any(|n| list.id(&s.db, *n) == last.id);
    if shown {
        s.crm_go_to(&last.id);
    } else {
        let text = t!("crm_table.not_in_this_view", what = msg);
        s.say(text, ToastAct::Undo);
    }
}
/// The fields of the longer form, and those a team made that have to be filled in.
fn form_fields(s: &State, kind: CrmKind) -> Vec<String> {
    let usual: &[&str] = match kind {
        CrmKind::Contact => &[
            "name",
            "companies",
            "email",
            "phone",
            "role",
            "owner",
            "lifecycle",
        ],
        CrmKind::Company => &[
            "name",
            "domain",
            "phone",
            "city",
            "industry",
            "owner",
            "lifecycle",
        ],
        _ => &[
            "name",
            "cents",
            "stage",
            "close_on",
            "companies",
            "contacts",
            "owner",
        ],
    };
    let own = s.db.own_fields(kind).filter(|f| f.required == Some(true));
    let own = own.map(|f| format!("fields.{}", f.key));
    usual.iter().map(|f| (*f).to_owned()).chain(own).collect()
}
fn longer(s: &mut State) {
    let kind = s.crm_kind();
    let said = s.read_new(kind, &s.crm.lists.add.text, &mut vec![]);
    let mut data = json!({"owner": s.new_owner()});
    let mut company = None;
    for (k, v) in said.into_iter().flat_map(|x| x.all) {
        if k == kind {
            data = v;
        } else {
            company = v["name"].as_str().map(str::to_owned);
        }
    }
    if company.is_some() {
        // Nobody made it yet. It waits as typed words, and picking it makes it.
        data["companies"] = Value::Null;
    }
    if kind == CrmKind::Deal && data["stage"].is_null() {
        let first = s.crm_pipeline().or(s.db.open_pipelines().next());
        data["stage"] = json!(first.and_then(|p| p.stages.first()).map(|x| x.id));
    }
    let ground = s.crm_ground();
    let entries = form_fields(s, kind).into_iter().filter_map(|name| {
        let known = ground.find(kind, &name)?;
        let currency = data["currency"].as_str().unwrap_or(s.db.currency());
        let mut e = s.entry(&known, data[&name].clone(), currency);
        if name == "companies" {
            e.text = TextEdit::new(company.clone().unwrap_or_default());
        }
        Some(e)
    });
    let entries = entries.collect();
    s.crm.lists.form = Some(Form {
        what: For::New(kind),
        entries,
    });
    s.ov = Some(Overlay::Crm(crm::Sheet::Lists(Sheet::Form)));
    s.crm.focus = Some("crm-form-0".into());
}
fn form_kind(form: &Form) -> CrmKind {
    match form.what {
        For::New(kind) => kind,
        For::Stage(_) => CrmKind::Deal,
    }
}
fn form_take(s: &mut State, n: usize, at: usize) {
    let ground = s.crm_ground();
    let Some(form) = &s.crm.lists.form else {
        return;
    };
    let Some(e) = form.entries.get(n) else {
        return;
    };
    let Some(known) = ground.find(form_kind(form), &e.field) else {
        return;
    };
    let mut offers = s.choices_for(&known, e);
    if at >= offers.len() {
        return;
    }
    let choice = offers.remove(at);
    let value = match choice.new {
        true => made(s, &known, &choice.value),
        false => choice.value,
    };
    let new = s.entry(&known, value.clone(), s.db.currency());
    if let Some(e) = s.crm.lists.form.as_mut().and_then(|f| f.entries.get_mut(n)) {
        e.pick(known.holds(), value);
        (e.text, e.was) = (new.text, new.was);
    }
    s.crm.focus = Some(format!("crm-form-{n}"));
}
fn form_done(s: &mut State) {
    let ground = s.crm_ground();
    let Some(form) = &s.crm.lists.form else {
        return;
    };
    let kind = form_kind(form);
    let needed = matches!(form.what, For::Stage(_));
    let mut data = json!({});
    let mut wrong: Vec<(usize, Unfit)> = vec![];
    let mut to_make = vec![];
    for (n, e) in form.entries.iter().enumerate() {
        let Some(known) = ground.find(kind, &e.field) else {
            continue;
        };
        // A name that was typed and not picked is meant as well, if only one can be meant.
        let typed = e.text.text.trim();
        if picks(known.holds()) && !typed.is_empty() {
            let offers = s.choices_for(&known, e);
            let same = offers.iter().find(|c| fold(&c.text) == fold(typed));
            match same.or_else(|| offers.first().filter(|_| offers.len() == 1)) {
                Some(c) if c.new => to_make.push((n, known, c.value.clone())),
                Some(c) => {
                    let mut e = e.clone();
                    if !c.on {
                        e.pick(known.holds(), c.value.clone());
                    }
                    crate::model::merge(&mut data, &patch(&known.name(), e.value));
                }
                None => wrong.push((n, Unfit::Pick)),
            }
            continue;
        }
        match s.typed(&known, e) {
            Err(why) => wrong.push((n, why)),
            Ok(new) => {
                let v = value_of(&new, &known.name());
                if needed && crm_field::is_empty(v) {
                    wrong.push((n, Unfit::Needed));
                } else if !v.is_null() || known.name() == "owner" {
                    crate::model::merge(&mut data, &new);
                }
            }
        }
    }
    if let Some(form) = &mut s.crm.lists.form
        && !wrong.is_empty()
    {
        for (n, e) in form.entries.iter_mut().enumerate() {
            e.wrong = wrong.iter().find(|w| w.0 == n).map(|w| w.1);
        }
        s.crm.focus = Some(format!("crm-form-{}", wrong[0].0));
        return;
    }
    for (_, known, name) in to_make {
        let id = made(s, &known, &name);
        crate::model::merge(&mut data, &patch(&known.name(), json!([id])));
    }
    let Some(form) = s.crm.lists.form.take() else {
        return;
    };
    s.ov = None;
    match form.what {
        For::New(kind) => {
            if kind == CrmKind::Deal {
                let stage = data["stage"].as_str().unwrap_or_default().to_owned();
                let line = s.db.pipelines.iter().find(|p| {
                    let mut all = p.is.stages.iter();
                    all.any(|x| x.id.to_string() == stage)
                });
                data["pipeline"] = json!(line.map(|p| p.is.id));
            }
            let name = data["name"].as_str().unwrap_or_default().to_owned();
            s.crm.lists.add = TextEdit::default();
            s.crm.lists.already = None;
            make(s, kind, &[name], vec![(kind, data)]);
        }
        For::Stage(to) => move_to(s, &to, &data),
    }
    follow(s);
}

// ── Stages and places ──────────────────────────────────────────────────────

/// Brings deals to a stage. If it needs something that is missing, a form asks for it first.
fn to_stage(s: &mut State, mut ids: Vec<String>, stage: &str, places: Option<Vec<f64>>) {
    let ground = s.crm_ground();
    let Some(to) = stage.parse().ok().and_then(|id| ground.stage(id)) else {
        return;
    };
    if places.is_none() {
        ids.retain(|id| s.db.deal(id).is_some_and(|d| d.stage != to.id));
    }
    let to_go = Move {
        dropped: places.is_some(),
        places: places.unwrap_or_else(|| places_in(s, &ids, stage, &None)),
        stage: stage.into(),
        seen: ids
            .iter()
            .map(|id| s.record_seen(&RecordId::new(CrmKind::Deal, &**id)))
            .collect(),
        ids,
    };
    let others = Look(&s.db);
    let seen = s.crm_seen(&ground, &others);
    let needs = || to.needs.iter().flatten().map(|n| &**n);
    let mut missing: Vec<&str> = vec![];
    let coming = to_go.ids.iter().filter_map(|id| s.db.deal(id));
    for d in coming.filter(|d| d.stage != to.id) {
        missing.extend(rules::missing(needs(), Record::Deal(&d.is), &seen));
        // It always has the one of its stage, and here its own is meant.
        let own = needs().any(|n| n == "probability") && d.is.probability.is_none();
        if own && to.kind == StageKind::Open {
            missing.push("probability");
        }
    }
    let asked: Vec<_> = needs().filter(|n| missing.contains(n)).collect();
    if asked.is_empty() {
        return move_to(s, &to_go, &json!({}));
    }
    let entries = asked.into_iter().map(|field| Entry {
        field: field.into(),
        ..Entry::default()
    });
    let form = Form {
        entries: entries.collect(),
        what: For::Stage(to_go),
    };
    s.crm.lists.form = Some(form);
    s.ov = Some(Overlay::Crm(crm::Sheet::Lists(Sheet::Form)));
    s.crm.focus = Some("crm-form-0".into());
}
fn move_to(s: &mut State, go: &Move, more: &Value) {
    let ground = s.crm_ground();
    let (ids, places) = (&go.ids, &go.places);
    let Some(to) = go.stage.parse().ok().and_then(|id| ground.stage(id)) else {
        return;
    };
    let line = ground.pipelines.iter();
    let mut line = line.filter(|p| p.stages.iter().any(|x| x.id == to.id));
    let pipeline = line.next().map(|p| p.id);
    let came = |id: &String| s.db.deal(id).is_some_and(|d| d.stage != to.id);
    let new = ids.iter().filter(|id| came(id)).count();
    let name = ids.first().and_then(|id| s.db.deal(id));
    let name = contacts::brief(name.map_or("", |d| &d.name));
    let msg = match (ids.len(), new) {
        // Only the order is another one. Everybody sees that.
        (_, 0) => String::new(),
        (1, _) => t!("crm_table.moved_to", name = name, stage = &*to.name),
        (n, _) => tn!("crm_table.moved_many", n, stage = &*to.name),
    };
    let mut all = vec![];
    for ((id, place), seen) in ids.iter().zip(places).zip(&go.seen) {
        let mut patch = json!({"position": place});
        if came(id) {
            patch["stage"] = json!(to.id);
            patch["pipeline"] = json!(pipeline);
            for (key, value) in more.as_object().into_iter().flatten() {
                patch[key] = value.clone();
            }
        }
        all.push((RecordId::new(CrmKind::Deal, id), patch, seen.clone()));
    }
    s.save_all(msg, all);
    if new > 0 && to.kind == StageKind::Won {
        s.sound(Sound::Won);
    } else if new > 0 && go.dropped {
        s.sound(Sound::Drop);
    }
    follow(s);
}
/// The distance of two cards, as the server puts them.
const STRIDE: f64 = 1000.0;
/// Places in a stage for deals beside another one, or above all others.
fn places_in(s: &State, ids: &[String], stage: &str, beside: &Beside) -> Vec<f64> {
    let there = s.db.deals.iter();
    let there = there.filter(|d| d.stage.to_string() == stage && !ids.contains(&d.id));
    let mut there: Vec<(f64, &str)> = there.map(|d| (d.position, &*d.id)).collect();
    there.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
    let n = ids.len() as f64 + 1.0;
    let at = beside.as_ref().and_then(|(id, below)| {
        let at = there.iter().position(|x| x.1 == id)?;
        Some(at + usize::from(*below))
    });
    let at = at.unwrap_or(0);
    let up = at.checked_sub(1).map(|at| there[at].0);
    let down = there.get(at).map(|x| x.0);
    let (low, high) = match (up, down) {
        (Some(up), Some(down)) => (up, down),
        (Some(up), None) => (up, up + STRIDE * n),
        (None, Some(down)) => (down - STRIDE * n, down),
        (None, None) => (0.0, STRIDE * n),
    };
    let place = |k: usize| low + (high - low) * (k as f64 + 1.0) / n;
    (0..ids.len()).map(place).collect()
}
fn drop_on(s: &mut State, mut ids: Vec<String>, column: &str, beside: Beside) {
    s.crm.lists.aim = None;
    let of = s.crm_kind();
    if of != CrmKind::Deal {
        let all: Vec<_> = ids.into_iter().map(|id| RecordId::new(of, id)).collect();
        let value = match column {
            "" => Value::Null,
            key => json!(key),
        };
        let now = |r| s.record_data(r).map(|d| d["lifecycle"].clone());
        if all.iter().any(|r| now(r).is_some_and(|now| now != value)) {
            s.sound(Sound::Drop);
            set(s, "lifecycle", all, value);
        }
        return;
    }
    // In the order in which they stand now.
    let list = s.crm_list();
    let order = list.order();
    let place = |id: &String| order.iter().position(|n| list.id(&s.db, *n) == id);
    ids.sort_by_cached_key(place);
    let by_hand = s.crm_sort().is_empty();
    if let Some((id, _)) = &beside
        && ids.contains(id)
    {
        return;
    }
    let stays = |id: &String| s.db.deal(id).is_some_and(|d| d.stage.to_string() == column);
    // On the free part of its own column a card stays where it is.
    if beside.is_none() || !by_hand {
        ids.retain(|id| !stays(id));
    }
    if ids.is_empty() {
        return;
    }
    let places = places_in(s, &ids, column, &beside.filter(|_| by_hand));
    to_stage(s, ids, column, Some(places));
}
/// With Alt and an arrow the card goes, and not the cursor.
fn step(s: &mut State, columns: i32, places: i32) {
    if !s.crm_board() {
        return;
    }
    let list = s.crm_list();
    let cur = s.crm_cur().to_owned();
    let find = |c: &Column| c.rows.iter().position(|n| list.id(&s.db, *n) == cur);
    let Some((at, row)) = list
        .columns
        .iter()
        .enumerate()
        .find_map(|(n, c)| Some((n, find(c)?)))
    else {
        return;
    };
    if columns != 0 {
        let to = usize::try_from(at as i32 + columns).ok();
        if let Some(to) = to.and_then(|n| list.columns.get(n)) {
            let key = to.key.clone();
            drop_on(s, vec![cur], &key, None);
        }
        return;
    }
    let rows = &list.columns[at].rows;
    let next = usize::try_from(row as i32 + places).ok();
    if s.crm_kind() == CrmKind::Deal
        && let Some(beside) = next.and_then(|n| rows.get(n))
    {
        let beside = (list.id(&s.db, *beside).to_owned(), places > 0);
        drop_on(s, vec![cur], &list.columns[at].key, Some(beside));
    }
}

// ── What the frame asks ────────────────────────────────────────────────────

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    let of = Some((s.crm_kind(), s.crm_project().map(String::from)));
    let local = &mut s.crm.lists;
    (local.cell, local.already, local.pressed) = (None, None, None);
    local.add = TextEdit::default();
    // Back from a page the list is as it was. In another one these words find nothing.
    if std::mem::replace(&mut local.last, of.clone()) != of {
        local.find = TextEdit::default();
    }
    local.sel.clear();
    local.col_shown = false;
    s.crm_turn();
    follow(s);
}
/// Starts a new record of this kind. The list of it is on screen.
pub(super) fn add(s: &mut State, _: CrmKind) {
    s.crm.focus = Some("crm-line".into());
}
/// What else can be done with these records, for Cmd K, a right-click and the keys.
pub(crate) fn rows(s: &State, all: &[RecordId]) -> Vec<actions::Row> {
    let Some(of) = all.first().map(|r| r.kind) else {
        return vec![];
    };
    let row = |icon, name: &str, keys, field| actions::Row {
        glyph: Glyph::Icon(icon),
        name: name.into(),
        keys,
        also: "",
        group: 1,
        act: act_of(Do::Ask(field, all.to_vec())),
    };
    let ground = s.crm_ground();
    let named = |field| {
        let known = ground.find(of, field);
        known.map_or(String::new(), |f| field_name(&f).to_owned())
    };
    let mut out = vec![];
    if of == CrmKind::Task {
        return out;
    }
    if of == CrmKind::Deal {
        out.push(row(&icons::DEAL, &named("stage"), "S", "stage"));
    }
    out.push(row(&icons::USER, &named("owner"), "A", "owner"));
    if of != CrmKind::Deal {
        out.push(row(&icons::SIGNAL, &named("lifecycle"), "S", "lifecycle"));
    }
    if !s.db.labels.is_empty() {
        out.push(row(&icons::TAG, &named("labels"), "L", "labels"));
    }
    out.push(row(&icons::PROJECT, &named("project"), "", "project"));
    out.push(row(&icons::LOCK, &named("scope"), "", "scope"));
    out
}
/// What a view of this list keeps besides its rules, as `crm.save` names it: `columns`, `sort`,
/// `layout` and `pipeline`. The panel for filters asks it when somebody saves a view there.
pub(super) fn shape(s: &State, of: CrmKind) -> Value {
    if of != s.crm_kind() {
        return json!({});
    }
    let sort = s.crm_sort();
    json!({
        "layout": if s.crm_board() { CrmLayout::Board } else { CrmLayout::List },
        "sort": (!sort.is_empty()).then_some(sort),
        "columns": s.crm_columns(),
        "pipeline": s.crm_pipeline().map(|p| p.is.id),
    })
}
/// The list on screen was saved as this view. Its rules are in the panel already.
pub(super) fn kept(s: &mut State, of: CrmKind, view: &str) {
    // What was changed is in the view now, and the one before is as it was.
    let (key, place) = (s.changed_key(), s.crm_place());
    let kept = &mut s.crm.lists.kept;
    kept.changed.remove(&key);
    kept.tab.insert(place.into(), view.into());
    let there = loading(s, view);
    s.crm.lists.loaded.insert(kind_key(of), there);
    s.crm_turn();
    s.save_prefs();
    follow(s);
}
/// A tab of a list, and of which project.
fn loading(s: &State, tab: &str) -> String {
    match s.crm_project() {
        Some(p) => format!("{p}/{tab}"),
        None => tab.into(),
    }
}
/// The filter of the open view goes to where filters are kept, once for each time it is opened.
fn load(s: &mut State) {
    let of = s.crm_kind();
    let tab = s.crm_tab().to_owned();
    let there = loading(s, &tab);
    if s.crm.lists.loaded.get(kind_key(of)) == Some(&there) {
        return;
    }
    let (view, rules) = match s.crm_view() {
        Some(v) => (Some(v.id.clone()), v.is.rules.clone()),
        None => (None, rules_of(of, &tab)),
    };
    crm_rules::show(s, of, view.as_deref(), rules.as_ref());
    s.crm.lists.loaded.insert(kind_key(of), there);
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if !s.on_crm() || s.crm_screen().kind().is_none_or(|k| k == CrmKind::Task) {
        return;
    }
    load(s);
    let list = s.crm_list();
    let of = s.crm_kind();
    let order = list.order();
    if !s.crm.lists.sel.is_empty() {
        let shown: HashSet<&str> = order.iter().map(|n| id_at(&s.db, of, *n)).collect();
        s.crm.lists.sel.retain(|id| shown.contains(&**id));
    }
    let gone = |r: &RecordId| s.db.record_name(r).is_none();
    if s.crm.lists.cell.as_ref().is_some_and(|c| gone(&c.on)) {
        s.crm.lists.cell = None;
    }
    s.crm
        .lists
        .already
        .take_if(|(r, _)| s.db.record_name(r).is_none());
    // A cursor whose row went away stays at its place in the list.
    let at = order.iter().position(|n| list.id(&s.db, *n) == s.crm_cur());
    match at {
        Some(at) => s.crm.lists.place = at,
        None => {
            let at = s.crm.lists.place.min(order.len().saturating_sub(1));
            let id = order.get(at).map_or("", |n| list.id(&s.db, *n)).to_owned();
            s.crm_go_to(&id);
        }
    }
}
/// The key of the row under the cursor, so that it stays in sight.
pub(super) fn row(s: &State) -> Option<String> {
    let cur = s.crm_cur();
    (!cur.is_empty()).then(|| format!("crm-{cur}"))
}
/// What a command is about: what is selected, else the row under the cursor.
pub(super) fn meant(s: &State) -> Option<On> {
    let of = s.crm_kind();
    let sel = &s.crm.lists.sel;
    let cur = s.crm_cur();
    let all: Vec<_> = match sel.is_empty() {
        true => vec![RecordId::new(of, cur)],
        false => sel.iter().map(|id| RecordId::new(of, &**id)).collect(),
    };
    all.first().filter(|r| !r.id.is_empty())?;
    Some(On::Records(all))
}
/// Every selected record, if this is one of them.
pub(crate) fn along(s: &State, all: &[RecordId]) -> Option<On> {
    let sel = &s.crm.lists.sel;
    let mine = !all.is_empty() && all.iter().all(|r| sel.contains(&r.id));
    mine.then(|| meant(s)).flatten()
}
/// The scroll panes around that row, from the outside in.
pub(super) fn panes(s: &State) -> Vec<String> {
    if !s.crm_board() {
        return vec!["crm-table".into()];
    }
    let list = s.crm_list();
    let cur = s.crm_cur();
    let has = |c: &&Column| c.rows.iter().any(|n| list.id(&s.db, *n) == cur);
    let mut out = vec!["crm-board".into()];
    let mine = list.columns.iter().find(has);
    out.extend(mine.map(|c| format!("crm-cards-{}", c.key)));
    out
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let local = &s.crm.lists;
    let kind = kind_key(s.crm_kind());
    let mut out = vec![
        ("crm-line", kind, local.add.focused),
        ("crm-find", kind, local.find.focused),
    ];
    if let Some(cell) = &local.cell {
        out.push(("crm-cell", &*cell.on.id, cell.entry.text.focused));
    }
    out
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(s: &State, sheet: &Sheet) -> bool {
    let local = &s.crm.lists;
    match sheet {
        Sheet::Form => {
            let mut all = local.form.iter().flat_map(|f| &f.entries);
            all.any(|e| e.text.focused)
        }
        Sheet::View => local.naming.name.focused,
        Sheet::Columns => local.columns.focused,
    }
}
/// Text that is typed and not saved. Null for none.
pub(super) fn draft(s: &State) -> Value {
    let add = s.crm.lists.add.text.trim();
    match add.is_empty() {
        true => Value::Null,
        false => json!({"of": kind_key(s.crm_kind()), "add": add}),
    }
}
/// The same text in the next window.
pub(super) fn bring_back(s: &mut State, v: Value) {
    // It waits for the list it was typed in.
    if v["of"] == kind_key(s.crm_kind()) {
        s.crm.lists.add = TextEdit::new(v["add"].as_str().unwrap_or_default());
        s.crm_add_typed();
    }
}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(_: &mut State, _key: &str, _: Result<Value, No>) {}

// ── Keys ───────────────────────────────────────────────────────────────────

/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    use rune::Key;
    let mut go = |s: &mut State, act: Do| {
        s.pointer = false;
        tx.instant();
        s.run(act_of(act), tx);
        true
    };
    if typing {
        let local = &s.crm.lists;
        if let Some(cell) = local.cell.as_ref().filter(|c| c.entry.text.focused) {
            let offers = s.crm_offers().len();
            let at = cell.entry.at;
            return match &e.key {
                Key::Escape => go(s, Do::Leave),
                Key::Tab => {
                    go(s, Do::Done(if e.mods.shift { -1 } else { 1 }));
                    in_sight(s, tx);
                    true
                }
                Key::Enter if s.crm_takes() => go(s, Do::Take(at)),
                Key::Enter => go(s, Do::Done(0)),
                Key::Down | Key::Up if offers > 0 => {
                    let by = if e.key == Key::Down { 1 } else { offers - 1 };
                    if let Some(cell) = &mut s.crm.lists.cell {
                        cell.entry.at = (at + by) % offers;
                    }
                    tx.instant();
                    true
                }
                _ => false,
            };
        }
        let find = local.find.focused;
        if find && matches!(e.key, Key::Escape) && !local.find.text.is_empty() {
            s.crm.lists.find = TextEdit::default();
            s.crm_found();
            tx.instant();
            return false;
        }
        if (find || local.add.focused) && matches!(e.key, Key::Down) && !e.mods.shift {
            tx.instant();
            tx.blur();
            return true;
        }
        if find && matches!(e.key, Key::Enter) {
            tx.instant();
            tx.blur();
            return true;
        }
        return false;
    }
    let cur = s.crm_cur().to_owned();
    let on = RecordId::new(s.crm_kind(), &*cur);
    let beside = s.record().is_some();
    let list = s.crm_list();
    let order = list.order();
    let up_down = match &e.key {
        Key::Down => 1,
        Key::Up => -1,
        Key::Text(t) if matches!(&**t, "j" | "J") => 1,
        Key::Text(t) if matches!(&**t, "k" | "K") => -1,
        _ => 0,
    };
    if up_down != 0 {
        let at = order.iter().position(|n| list.id(&s.db, *n) == cur);
        let next = at.map_or(0, |n| n as i32 + up_down);
        let next = next.clamp(0, (order.len() as i32 - 1).max(0)) as usize;
        let Some(next) = order.get(next).map(|n| list.id(&s.db, *n).to_owned()) else {
            return true;
        };
        if e.mods.shift {
            s.crm.lists.sel.extend(at.is_some().then_some(cur));
            s.crm.lists.sel.insert(next.clone());
        }
        return go_on(s, next, beside, tx);
    }
    match &e.key {
        Key::Left | Key::Right if s.crm_board() => {
            let by = if e.key == Key::Left { -1 } else { 1 };
            let has = |c: &Column| c.rows.iter().any(|n| list.id(&s.db, *n) == cur);
            let at = list.columns.iter().position(has).unwrap_or(0) as i32;
            let mut to = at + by;
            while let Some(c) = usize::try_from(to).ok().and_then(|n| list.columns.get(n)) {
                if let Some(first) = c.rows.first().filter(|_| !s.crm_folded(&c.key)) {
                    let id = list.id(&s.db, *first).to_owned();
                    return go_on(s, id, beside, tx);
                }
                to += by;
            }
            true
        }
        Key::Left | Key::Right => {
            let last = s.crm_columns().len().saturating_sub(1);
            let local = &mut s.crm.lists;
            // The first press only shows where it is.
            if local.col_shown {
                let by = if e.key == Key::Left { -1 } else { 1 };
                local.col = (local.col as i32 + by).clamp(0, last as i32) as usize;
            }
            (local.col_shown, s.pointer) = (true, false);
            tx.instant();
            in_sight(s, tx);
            true
        }
        Key::Function(2) if !s.crm_board() => {
            let column = s.crm_columns().get(s.crm.lists.col).cloned();
            match column {
                Some(column) if !cur.is_empty() => {
                    go(s, Do::Edit(cur, column));
                    in_sight(s, tx);
                    true
                }
                _ => true,
            }
        }
        Key::Escape if !beside && !s.crm.lists.sel.is_empty() => go(s, Do::Unpick),
        Key::Delete => {
            let Some(On::Records(all)) = s.crm_meant() else {
                return false;
            };
            s.pointer = false;
            tx.instant();
            s.run(Act::Crm(CrmAct::Archive(all)), tx);
            true
        }
        Key::Text(t) => match &**t {
            "x" | "X" if !cur.is_empty() => go(s, Do::Pick(cur)),
            // These mean the row under the cursor, whatever is selected.
            " " if !cur.is_empty() && !beside => {
                s.pointer = false;
                tx.instant();
                s.run(Act::Crm(CrmAct::Peek(on)), tx);
                true
            }
            "n" | "N" => {
                s.pointer = false;
                tx.instant();
                s.run(Act::Crm(CrmAct::New(on.kind)), tx);
                true
            }
            "/" => {
                tx.instant();
                tx.focus_when_shown("crm-find", true);
                true
            }
            _ => false,
        },
        Key::Enter if !cur.is_empty() && !beside => {
            s.pointer = false;
            tx.instant();
            s.run(Act::Crm(CrmAct::Open(on)), tx);
            true
        }
        _ => false,
    }
}
/// The cell with the cursor can be outside of what fits, or below the name. The name never is.
fn in_sight(s: &State, tx: &mut Tx) {
    if s.crm.lists.col > 0 {
        tx.scroll_into_view("crm-reach");
    }
}
/// The cursor goes there. What is open beside the list goes with it.
fn go_on(s: &mut State, id: String, beside: bool, tx: &mut Tx) -> bool {
    s.pointer = false;
    s.crm_go_to(&id);
    s.crm.lists.from.clone_from(&id);
    follow(s);
    if beside {
        let on = RecordId::new(s.crm_kind(), &*id);
        s.run(Act::Crm(CrmAct::Peek(on)), tx);
    }
    tx.instant();
    tx.scroll_into_view(format!("crm-{id}"));
    true
}
/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(s: &mut State, sheet: &Sheet, e: &KeyEvent, tx: &mut Tx) -> bool {
    use rune::Key;
    let mut go = |s: &mut State, act: Do| {
        s.pointer = false;
        tx.instant();
        s.run(act_of(act), tx);
        true
    };
    match sheet {
        Sheet::Form => {
            let Some((n, at)) = s.crm.lists.form.as_ref().and_then(|f| {
                let n = f.entries.iter().position(|e| e.text.focused)?;
                Some((n, f.entries[n].at))
            }) else {
                return false;
            };
            let offers = s.crm_form_offers(n).len();
            let chosen = s.crm.lists.form.as_ref().is_some_and(|f| {
                let e = &f.entries[n];
                at > 0 || !e.text.text.trim().is_empty() && s.crm_form_picks(n)
            });
            match &e.key {
                Key::Enter if e.mods.cmd || e.mods.ctrl => go(s, Do::FormDone),
                Key::Enter if chosen && at < offers => go(s, Do::FormTake(n, at)),
                Key::Enter => go(s, Do::FormDone),
                Key::Down | Key::Up if offers > 0 => {
                    let by = if e.key == Key::Down { 1 } else { offers - 1 };
                    if let Some(f) = &mut s.crm.lists.form {
                        f.entries[n].at = (at + by) % offers;
                    }
                    tx.instant();
                    true
                }
                _ => false,
            }
        }
        Sheet::View => match &e.key {
            Key::Enter => go(s, Do::ViewNamed),
            _ => false,
        },
        Sheet::Columns => match &e.key {
            // The first that fits what is typed.
            Key::Enter if !s.crm.lists.columns.text.trim().is_empty() => {
                match s.crm_column_offers().first().map(|c| c.0.clone()) {
                    Some(name) => go(s, Do::Column(name)),
                    None => true,
                }
            }
            _ => false,
        },
    }
}

impl State {
    /// The caret left this cell by a press somewhere else. After Tab another one is open already.
    pub(crate) fn leave_crm_cell(&mut self, at: &(String, String)) {
        if self.crm.lists.cell.as_ref().is_some_and(|c| c.at() == *at) {
            commit(self);
        }
    }
    /// What is picked for a field, in words.
    pub fn crm_picked(&self, field: &Known, value: &Value) -> String {
        let e = Entry {
            value: value.clone(),
            ..Entry::default()
        };
        let all = self.choices_for(field, &e).into_iter();
        let all = all.filter(|c| c.on && !c.value.is_null()).map(|c| c.text);
        all.collect::<Vec<_>>().join(", ")
    }
    /// What the open cell offers.
    pub fn crm_offers(&self) -> Vec<Choice> {
        let ground = self.crm_ground();
        let Some(cell) = &self.crm.lists.cell else {
            return vec![];
        };
        let known = ground.find(cell.on.kind, &cell.entry.field);
        known.map_or(vec![], |f| self.choices_for(&f, &cell.entry))
    }
    /// Whether Enter takes the marked offer of the open cell. Where nothing was typed or marked, it
    /// only closes a field that can have several values.
    fn crm_takes(&self) -> bool {
        let ground = self.crm_ground();
        let Some(cell) = &self.crm.lists.cell else {
            return false;
        };
        let known = ground.find(cell.on.kind, &cell.entry.field);
        let e = &cell.entry;
        known.is_some_and(|f| {
            let typed = !e.text.text.trim().is_empty();
            picks(f.holds()) && (typed || e.at > 0 || !several(f.holds())) || e.at > 0
        })
    }
    pub fn crm_form_offers(&self, n: usize) -> Vec<Choice> {
        let ground = self.crm_ground();
        let Some((form, e)) = self
            .crm
            .lists
            .form
            .as_ref()
            .and_then(|f| Some((f, f.entries.get(n)?)))
        else {
            return vec![];
        };
        let known = ground.find(form_kind(form), &e.field);
        known.map_or(vec![], |f| self.choices_for(&f, e))
    }
    fn crm_form_picks(&self, n: usize) -> bool {
        let ground = self.crm_ground();
        let form = self.crm.lists.form.as_ref();
        form.is_some_and(|f| {
            let e = f.entries.get(n);
            let known = e.and_then(|e| ground.find(form_kind(f), &e.field));
            known.is_some_and(|k| picks(k.holds()))
        })
    }
    pub fn crm_form_kind(&self) -> CrmKind {
        self.crm
            .lists
            .form
            .as_ref()
            .map_or(CrmKind::Contact, form_kind)
    }
    /// Every column that there can be: its name, its words and whether it is shown. Those that are
    /// shown stand first and in their order.
    pub fn crm_column_offers(&self) -> Vec<(String, String, bool)> {
        let of = self.crm_kind();
        let ground = self.crm_ground();
        let shown = self.crm_columns();
        let q = fold(self.crm.lists.columns.text.trim());
        let board = self.crm_board();
        let mut all: Vec<_> = crm_fields::all(of, &ground.fields)
            .into_iter()
            .filter(|f| f.column() && f.name() != "name" && (!board || on_cards(f)))
            .map(|f| (f.name().into_owned(), field_name(&f).to_owned()))
            .filter(|f| q.is_empty() || fold(&f.1).contains(&q))
            .map(|(name, words)| (shown.contains(&name), name, words))
            .map(|(on, name, words)| (name, words, on))
            .collect();
        all.sort_by_key(|f| shown.iter().position(|c| *c == f.0).unwrap_or(usize::MAX));
        all
    }
    /// A press on a row: the first opens it beside the list, the next one its page. Both presses of a
    /// double click come here as well, and the second of them opens nothing.
    pub(crate) fn crm_press(&mut self, id: &str, tx: &mut Tx) {
        self.pointer = true;
        tx.instant();
        self.crm.lists.col_shown = false;
        if tx.mods().shift {
            return self.run(act_of(Do::PickTo(id.into())), tx);
        }
        if tx.mods().cmd || tx.mods().ctrl {
            return self.run(act_of(Do::Pick(id.into())), tx);
        }
        let now = tx.clock();
        let on = RecordId::new(self.crm_kind(), id);
        let twice = |p: &(f64, String, _)| p.1 == id && now - p.0 < DOUBLE;
        if self.crm.lists.pressed.as_ref().is_some_and(twice) {
            return;
        }
        self.crm_go_to(id);
        self.crm.lists.from = id.into();
        let open = self.peeked() == Some(&on);
        self.crm.lists.pressed = Some((now, id.into(), self.peeked().cloned()));
        let act = if open {
            CrmAct::Open(on)
        } else {
            CrmAct::Peek(on)
        };
        self.run_on_row(Act::Crm(act), tx);
    }
    /// The second press of a double click on a cell. What the first one opened goes again.
    pub(crate) fn crm_press_twice(&mut self, id: &str, column: &str, tx: &mut Tx) {
        let ground = self.crm_ground();
        let known = ground.find(self.crm_kind(), column);
        if self.crm_board() || !known.is_some_and(|f| edits(&f)) {
            return;
        }
        // The first press opened the page. Nobody types in a list that is gone.
        if self.crm_screen().kind().is_none() {
            return;
        }
        if let Some((_, _, before)) = self.crm.lists.pressed.take() {
            self.crm.peek = before;
        }
        self.run(act_of(Do::Edit(id.into(), column.into())), tx);
    }
    /// A card or a selection was dropped.
    pub(crate) fn crm_drop(&mut self, id: &str, aim: Aim, tx: &mut Tx) {
        self.pointer = true;
        tx.instant();
        let ids = self.crm.lists.with(id);
        self.run(act_of(Do::Drop(ids, aim.column.clone(), aim.beside)), tx);
        // It lands where you see it, also in a column that is scrolled.
        let deck = format!("crm-cards-{}", aim.column);
        tx.scroll_into_view_in(deck, format!("crm-{id}"));
    }
}
/// Within this time a second press is one of a double click, in seconds.
const DOUBLE: f64 = 0.5;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_at_commas_but_not_inside_a_number() {
        assert_eq!(
            pieces("Website, 4,200, Example GmbH"),
            ["Website", "4,200", "Example GmbH"]
        );
        assert_eq!(pieces("Website; 4200;"), ["Website", "4200"]);
        assert_eq!(plain_company("Example & Co. KG"), "example");
        assert!(is_domain("example.com") && is_domain("https://www.example.com/"));
        assert!(!is_domain("4.200") && !is_domain("Dr. Berg"));
        assert_eq!(plain_domain("https://www.Example.com/a"), "example.com");
    }
}
