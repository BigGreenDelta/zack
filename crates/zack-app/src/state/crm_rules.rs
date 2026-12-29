//! Which rows a list shows: the panel for filters.
//!
//! The way in for a list:
//! - [`show`] puts the rules of a view in, when it opens.
//! - [`now`] gives the ones that hold, [`turn`] another number after every change of them.
//! - `views::crm_rules` has the button, the bar with the chips and the panel at the right.
//! - `crm_lists::shape` says what else belongs to a view that is saved here, and
//!   `crm_lists::kept` hears which one it became.
//!
//! What somebody changes holds at once. A rule that still waits for its value holds nothing.
use super::crm::{CrmAct, Field, SetUp};
use super::*;
use crate::table::Memo;
use rune::{Key, KeyEvent, Mods};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use zack_i18n::{I18N, KEYS};
use zack_proto::crm_fields::{self, Holds, Known, Points};
use zack_proto::rules::{Zone, fold, takes_nothing};
use zack_proto::{Is, Rule, RuleGroup, RuleValue, Rules, Scope, Short};

mod typed;
use typed::Days;

/// As many as the server takes.
pub const GROUPS: usize = 10;
pub const RULES: usize = 20;
/// More records than this do not help anybody to choose. Typing finds the rest.
const SHOWN: usize = 50;

#[derive(Clone, Debug)]
pub enum Do {
    /// Opens and closes the panel.
    Panel,
    /// The menu of fields, for a rule in this group or in the last one. It hangs on this element.
    Fields(Option<usize>, String),
    /// The rule in this place, below this element.
    Edit(usize, usize, String),
    /// A row of the open menu.
    Row(usize),
    /// Everything but what is chosen.
    Not,
    OrEmpty,
    Remove(usize, usize),
    CopyGroup(usize),
    DropGroup(usize),
    Clear,
    /// Back to what the view says.
    Reset,
    /// Takes the last step back.
    Back,
    /// Asks for the name of a new view.
    Save,
    Private(bool),
    Named,
    /// The view on screen gets these rules.
    Update,
}
impl From<Do> for Act {
    fn from(act: Do) -> Self {
        Act::Crm(CrmAct::Rules(act))
    }
}
/// The dialogs of this module.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    /// Which field. `anchor` is the key of the element it hangs on.
    Field {
        group: Option<usize>,
        anchor: String,
    },
    Rule {
        group: usize,
        rule: usize,
        anchor: String,
    },
    Save,
}
/// What one kind of list shows.
#[derive(Default)]
struct List {
    /// The saved view it came from.
    view: Option<String>,
    base: Rules,
    /// With rules that wait for a value, and groups that wait for a rule.
    now: Rules,
    /// Only what holds.
    holds: Option<Rules>,
    past: Vec<Rules>,
}
/// What this module remembers.
#[derive(Default)]
pub struct Local {
    open: bool,
    lists: BTreeMap<CrmKind, List>,
    turn: u64,
    hits: Memo<(usize, usize)>,
    /// The rows of the open menu.
    rows: Memo<Vec<Choice>>,
    /// The text field of the open menu.
    pub text: TextEdit,
    /// The marked row, where several can be chosen.
    at: usize,
    /// What the rule asked when its menu opened.
    was: Option<(Is, Option<RuleValue>)>,
    pub name: TextEdit,
    pub private: bool,
    /// The title that the rules made. Another one is the person's own.
    titled: String,
}

/// One row of a menu.
#[derive(Clone, Debug)]
pub struct Choice {
    pub text: String,
    pub note: String,
    pub glyph: Glyph,
    /// It can be on beside others.
    pub ticks: bool,
    pub on: bool,
    /// A line above.
    pub line: bool,
    set: Set,
}
#[derive(Clone, Debug, PartialEq)]
enum Set {
    Field(String),
    Flip(RuleValue),
    /// The whole question. Without its value it waits for it.
    Ask(Is, Option<RuleValue>),
}
impl Choice {
    fn new(text: impl Into<String>, set: Set) -> Self {
        Self {
            text: text.into(),
            note: String::new(),
            glyph: Glyph::None,
            ticks: false,
            on: false,
            line: false,
            set,
        }
    }
}

// ── The way in ─────────────────────────────────────────────────────────────

/// A view comes on screen: the list shows what these rules let through. `view` is its ID if it is a
/// saved one. What somebody changed there before is gone.
pub fn show(s: &mut State, of: CrmKind, view: Option<&str>, rules: Option<&Rules>) {
    // What held until now stays for the comparison, or nobody hears that the last rule is gone.
    let old = s.crm.rules.lists.remove(&of);
    let list = List {
        view: view.map(String::from),
        base: rules.cloned().unwrap_or_default(),
        now: rules.cloned().unwrap_or_default(),
        holds: old.and_then(|l| l.holds),
        ..List::default()
    };
    s.crm.rules.lists.insert(of, list);
    settle(s, of);
}
/// Other rules for the list, as if somebody had made them in the panel.
pub fn put(s: &mut State, of: CrmKind, rules: Rules) {
    change(s, of, |now| *now = rules);
}
/// What holds now. Nothing if every record is shown.
pub fn now(s: &State, of: CrmKind) -> Option<&Rules> {
    s.crm.rules.lists.get(&of)?.holds.as_ref()
}
/// Another number after every change, for whoever keeps the rows it found.
pub fn turn(s: &State) -> u64 {
    s.crm.rules.turn
}
/// Days begin at another moment now, so "today" finds others.
pub(super) fn days_moved(s: &mut State) {
    s.crm.rules.turn += 1;
}
/// Somebody changed what the view says.
pub fn strayed(s: &State, of: CrmKind) -> bool {
    let list = s.crm.rules.lists.get(&of);
    list.is_some_and(|l| holding(&l.base) != l.holds)
}
/// The view on screen has rules of its own.
pub fn from_view(s: &State, of: CrmKind) -> bool {
    let list = s.crm.rules.lists.get(&of);
    list.is_some_and(|l| holding(&l.base).is_some())
}
/// How many fit, and how many there are.
pub fn hits(s: &State, of: CrmKind) -> (usize, usize) {
    let day = s.db.days.day(s.now());
    let mut key = [0; 12];
    key[..9].copy_from_slice(&s.db.found_turns());
    key[9] = turn(s);
    key[10] = of as u64;
    key[11] = chrono::Datelike::num_days_from_ce(&day) as u64;
    let count = |rules| s.db.fitting(of, rules, s.now()).unwrap_or(0);
    *s.crm
        .rules
        .hits
        .get(key, || (count(now(s, of)), count(None)))
}
/// The list on screen, if it is one that can be filtered.
pub fn on(s: &State) -> Option<CrmKind> {
    s.crm_screen().kind().filter(|_| s.on_crm())
}
/// The panel stands at the right of the list.
pub fn open(s: &State) -> bool {
    s.crm.rules.open && on(s).is_some() && s.record().is_none()
}

// ── In words ───────────────────────────────────────────────────────────────

/// The words under a key that is put together while the program runs.
fn word(key: &str) -> Option<&'static str> {
    static ALL: std::sync::LazyLock<HashMap<&str, zack_i18n::Key>> =
        std::sync::LazyLock::new(|| {
            let mine = KEYS.iter().filter(|k| k.starts_with("crm_rules."));
            mine.map(|k| (*k, zack_i18n::Key::named(KEYS, k))).collect()
        });
    let key = ALL.get(key)?;
    Some(I18N.text_in(zack_i18n::now(), *key))
}
/// How a field is called.
pub fn field_name(field: &Known<'_>) -> String {
    match field {
        Known::Builtin(b) => word(b.word).unwrap_or(b.name).into(),
        Known::Own(f) => f.name.clone(),
    }
}
/// How an option of a field is called.
pub fn option_name(field: &Known<'_>, key: &str) -> String {
    let name = match field {
        Known::Builtin(b) => word(&format!("{}_{key}", b.word)).map(String::from),
        Known::Own(f) => {
            let mut all = f.options.iter().flatten();
            all.find(|o| *o.key == *key).map(|o| o.name.to_string())
        }
    };
    name.unwrap_or_else(|| t!("crm_rules.gone").into())
}
/// "10.000,5" in German, without what is zero.
fn number(n: f64) -> String {
    let (thousands, point) = match zack_i18n::now() {
        0 => (',', '.'),
        _ => ('.', ','),
    };
    let cents = (n.abs() * 100.0).round() as u64;
    let whole = (cents / 100).to_string();
    let mut text = String::new();
    if n < 0.0 {
        text.push('-');
    }
    for (at, c) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at).is_multiple_of(3) {
            text.push(thousands);
        }
        text.push(c);
    }
    match cents % 100 {
        0 => {}
        c if c % 10 == 0 => text += &format!("{point}{}", c / 10),
        c => text += &format!("{point}{c:02}"),
    }
    text
}
fn listed(value: Option<&RuleValue>) -> &[RuleValue] {
    match value {
        Some(RuleValue::Many(all)) => all,
        Some(one) => std::slice::from_ref(one),
        None => &[],
    }
}
fn text(text: &str) -> RuleValue {
    let short: String = text.chars().take(1000).collect();
    RuleValue::Text(Short::new(&short).unwrap_or_default())
}
fn many(mut all: Vec<RuleValue>) -> Option<RuleValue> {
    match all.len() {
        0 => None,
        1 => all.pop(),
        _ => Some(RuleValue::Many(all)),
    }
}
/// Several of them can be meant, and somebody chooses them from a list.
fn chosen(holds: Holds) -> bool {
    matches!(
        holds,
        Holds::Choice | Holds::Choices | Holds::One(_) | Holds::Many(_)
    )
}
fn dated(holds: Holds) -> bool {
    matches!(holds, Holds::Date | Holds::Moment)
}
/// A rule in words: the field, what stands between, and the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub field: String,
    pub rest: String,
    /// "Phase: Angebot", but "Betrag über 1.000".
    colon: bool,
}
impl Said {
    pub fn whole(&self) -> String {
        let between = if self.colon { ": " } else { " " };
        format!("{}{between}{}", self.field, self.rest)
    }
}

impl State {
    fn rule_fields(&self) -> Vec<zack_proto::Field> {
        self.db.fields.iter().map(|f| f.is.clone()).collect()
    }
    fn value_said(&self, field: &Known<'_>, value: &RuleValue) -> String {
        let person = matches!(
            field.holds(),
            Holds::One(Points::Person) | Holds::Many(Points::Person)
        );
        match (field.holds(), value) {
            (_, RuleValue::Yesno(true)) => t!("crm_rules.yes").into(),
            (_, RuleValue::Yesno(false)) => t!("crm_rules.no").into(),
            (Holds::Money, RuleValue::Number(n)) => number(n / 100.0),
            (Holds::Percent, RuleValue::Number(n)) => t!("crm_rules.percent", n = number(*n)),
            (_, RuleValue::Number(n)) => number(*n),
            (Holds::Choice | Holds::Choices, RuleValue::Text(key)) => option_name(field, key),
            (_, RuleValue::Text(me)) if person && **me == *"me" => t!("crm_rules.me").into(),
            (Holds::One(what) | Holds::Many(what), RuleValue::Text(id)) => {
                let name = id.parse().ok().and_then(|id| self.db.points_at(what, id));
                name.unwrap_or_else(|| t!("crm_rules.gone").into())
            }
            (Holds::Date | Holds::Moment, RuleValue::Text(day)) => match day.parse() {
                Ok(day) => self.say_day(day),
                Err(_) => day.to_string(),
            },
            (_, RuleValue::Text(text)) => text.to_string(),
            (_, RuleValue::Many(all)) => {
                let all: Vec<_> = all.iter().map(|v| self.value_said(field, v)).collect();
                match &all[..] {
                    [] => String::new(),
                    [one] => one.clone(),
                    [rest @ .., last] => {
                        t!("crm_rules.or_last", rest = rest.join(", "), last = last)
                    }
                }
            }
        }
    }
    /// What is asked. Where the value is missing stand three dots.
    fn asked_said(&self, field: &Known<'_>, is: Is, value: Option<&RuleValue>) -> String {
        let holds = field.holds();
        let v = value.map_or("…".into(), |v| self.value_said(field, v));
        let side = |n: usize| {
            let one = listed(value).get(n);
            one.map_or("…".into(), |v| self.value_said(field, v))
        };
        let today = matches!(value, Some(RuleValue::Text(t)) if **t == *"today");
        let count = match value {
            Some(RuleValue::Number(n)) if dated(holds) => Some(*n as u64),
            _ => None,
        };
        let plain = chosen(holds) || holds == Holds::Yesno;
        match is {
            Is::Is | Is::AnyOf if plain => v,
            Is::IsNot | Is::NoneOf if plain => t!("crm_rules.says_but", value = v),
            Is::Is if dated(holds) => t!("crm_rules.says_on", value = v),
            Is::IsNot if dated(holds) => t!("crm_rules.says_not_on", value = v),
            Is::Is | Is::AnyOf => t!("crm_rules.says_is", value = v),
            Is::IsNot | Is::NoneOf => t!("crm_rules.says_not", value = v),
            Is::Contains => t!("crm_rules.says_contains", value = v),
            Is::NotContains => t!("crm_rules.says_lacks", value = v),
            Is::Starts => t!("crm_rules.says_starts", value = v),
            Is::More => t!("crm_rules.says_more", value = v),
            Is::Less => t!("crm_rules.says_less", value = v),
            Is::Between => t!("crm_rules.says_between", a = side(0), b = side(1)),
            Is::Before if today => t!("crm_rules.says_past").into(),
            Is::After if today => t!("crm_rules.says_ahead").into(),
            Is::Before => match count {
                Some(n) => tn!("crm_rules.says_ago", n),
                None => t!("crm_rules.says_before", value = v),
            },
            Is::After => match count {
                Some(n) => tn!("crm_rules.says_in_more", n),
                None => t!("crm_rules.says_after", value = v),
            },
            Is::LastDays => tn!("crm_rules.says_last_days", count.unwrap_or(0)),
            Is::NextDays => tn!("crm_rules.says_next_days", count.unwrap_or(0)),
            Is::Today => t!("crm_rules.says_today").into(),
            Is::ThisWeek => t!("crm_rules.says_this_week").into(),
            Is::LastWeek => t!("crm_rules.says_last_week").into(),
            Is::NextWeek => t!("crm_rules.says_next_week").into(),
            Is::ThisMonth => t!("crm_rules.says_this_month").into(),
            Is::LastMonth => t!("crm_rules.says_last_month").into(),
            Is::NextMonth => t!("crm_rules.says_next_month").into(),
            Is::ThisQuarter => t!("crm_rules.says_this_quarter").into(),
            Is::LastQuarter => t!("crm_rules.says_last_quarter").into(),
            Is::NextQuarter => t!("crm_rules.says_next_quarter").into(),
            Is::ThisYear => t!("crm_rules.says_this_year").into(),
            Is::Empty => t!("crm_rules.says_empty").into(),
            Is::Filled => t!("crm_rules.says_filled").into(),
        }
    }
    /// A rule as a chip and the panel say it.
    pub fn rule_said(&self, of: CrmKind, rule: &Rule) -> Said {
        let fields = self.rule_fields();
        let Some(field) = crm_fields::find(of, &rule.field, &fields) else {
            return Said {
                field: rule.field.to_string(),
                rest: t!("crm_rules.gone").into(),
                colon: true,
            };
        };
        let mut rest = self.asked_said(&field, rule.is, rule.value.as_ref());
        if rule.or_empty == Some(true) && rule.is != Is::Empty {
            rest = t!("crm_rules.or_empty", rule = rest);
        }
        let plain = chosen(field.holds()) || field.holds() == Holds::Yesno;
        Said {
            field: field_name(&field),
            rest,
            colon: plain && !matches!(rule.is, Is::Empty | Is::Filled),
        }
    }
    /// Some rules as the title of a view.
    pub(super) fn rules_title(&self, of: CrmKind, groups: &[RuleGroup]) -> String {
        let all = groups.iter().flat_map(|g| &g.all);
        let all: Vec<String> = all.map(|r| self.rule_said(of, r).whole()).collect();
        all.join(", ").chars().take(60).collect()
    }
    /// The rules without anything that only some people see. A view for everybody would tell its
    /// name, and the server refuses it.
    pub(super) fn shared_rules(&self, of: CrmKind, rules: &Rules) -> Rules {
        let fields = self.rule_fields();
        let clean = |rule: &Rule| {
            let field = crm_fields::find(of, &rule.field, &fields);
            let kind = match field.map(|f| f.holds()) {
                Some(Holds::One(what) | Holds::Many(what)) => match what {
                    Points::Contact => CrmKind::Contact,
                    Points::Company => CrmKind::Company,
                    Points::Deal => CrmKind::Deal,
                    _ => return Some(rule.clone()),
                },
                _ => return Some(rule.clone()),
            };
            let shared = |v: &&RuleValue| match v {
                RuleValue::Text(id) => !self.is_private(&RecordId::new(kind, &**id)),
                _ => true,
            };
            let all = listed(rule.value.as_ref());
            let left: Vec<RuleValue> = all.iter().filter(shared).cloned().collect();
            if left.len() == all.len() {
                return Some(rule.clone());
            }
            let value = match &rule.value {
                Some(RuleValue::Many(_)) if !left.is_empty() => Some(RuleValue::Many(left)),
                _ => None,
            };
            value.is_some().then(|| Rule {
                value,
                ..rule.clone()
            })
        };
        let groups = rules.any.iter().map(|g| RuleGroup {
            all: g.all.iter().filter_map(clean).collect(),
        });
        Rules {
            any: groups.filter(|g| !g.all.is_empty()).collect(),
        }
    }
    /// The view that is about to be saved for everybody leaves something out.
    pub fn rules_kept_back(&self, of: CrmKind) -> bool {
        let rules = now(self, of).filter(|_| !self.crm.rules.private);
        rules.is_some_and(|r| self.shared_rules(of, r) != *r)
    }
    /// The groups as the bar and the panel draw them.
    pub fn rule_groups(&self, of: CrmKind) -> &[RuleGroup] {
        self.crm
            .rules
            .lists
            .get(&of)
            .map_or(&[], |l| &l.now.any[..])
    }
    /// The rule whose menu is open.
    pub fn rule_edited(&self) -> Option<(usize, usize)> {
        match &self.ov {
            Some(Overlay::Crm(crm::Sheet::Rules(Sheet::Rule { group, rule, .. }))) => {
                Some((*group, *rule))
            }
            _ => None,
        }
    }
    pub fn rules_back(&self, of: CrmKind) -> bool {
        let list = self.crm.rules.lists.get(&of);
        list.is_some_and(|l| l.past.iter().any(|p| holding(p) != l.holds))
    }
    /// The saved view on screen, if it is one that this person may change.
    pub fn rules_view(&self, of: CrmKind) -> Option<&str> {
        let id = self.crm.rules.lists.get(&of)?.view.as_deref()?;
        let view = self.db.crm_views.iter().find(|v| v.id == id)?;
        (Some(view.is.owner) == self.me_id()).then_some(id)
    }
}

// ── What can be chosen ─────────────────────────────────────────────────────

/// The usual questions about days.
const DAYS: [(Is, Option<u32>); 19] = [
    (Is::Today, None),
    (Is::LastDays, Some(7)),
    (Is::LastDays, Some(30)),
    (Is::LastDays, Some(90)),
    (Is::NextDays, Some(7)),
    (Is::NextDays, Some(30)),
    (Is::Before, Some(30)),
    (Is::ThisWeek, None),
    (Is::LastWeek, None),
    (Is::NextWeek, None),
    (Is::ThisMonth, None),
    (Is::LastMonth, None),
    (Is::NextMonth, None),
    (Is::ThisQuarter, None),
    (Is::LastQuarter, None),
    (Is::NextQuarter, None),
    (Is::ThisYear, None),
    (Is::Before, None),
    (Is::After, None),
];
/// `or_empty` makes sense there: what has no value could be meant as well.
fn may_be_empty(is: Is) -> bool {
    matches!(
        is,
        Is::IsNot | Is::NoneOf | Is::NotContains | Is::Before | Is::Less
    )
}
/// "is" and "is any of" are one question for whoever types.
fn alike(a: Is, b: Is) -> bool {
    let plain = |is| match is {
        Is::AnyOf => Is::Is,
        Is::NoneOf => Is::IsNot,
        is => is,
    };
    plain(a) == plain(b)
}
fn first_question(holds: Holds) -> Is {
    match holds {
        Holds::Number | Holds::Money | Holds::Percent => Is::More,
        holds if dated(holds) => Is::Is,
        holds => holds.asks()[0],
    }
}

impl State {
    fn rule_at(&self, of: CrmKind, group: usize, rule: usize) -> Option<&Rule> {
        self.rule_groups(of).get(group)?.all.get(rule)
    }
    /// What the open menu offers.
    pub fn rule_rows(&self, sheet: &Sheet) -> Vec<Choice> {
        let Some(of) = on(self) else {
            return vec![];
        };
        // Drawing asks for them, and so does each key. Every record is looked at once for a text.
        let x = &self.crm.rules;
        let rule = match sheet {
            Sheet::Rule { group, rule, .. } => self.rule_at(of, *group, *rule),
            _ => None,
        };
        let mut asked = DefaultHasher::new();
        let words = (&x.text.text, zack_i18n::now(), self.today());
        format!("{of:?} {sheet:?} {rule:?} {:?} {words:?}", x.was).hash(&mut asked);
        let mut key = [asked.finish(); 10];
        key[..9].copy_from_slice(&self.db.found_turns());
        let rows = x.rows.get(key, || self.look_for_rows(of, sheet));
        rows.to_vec()
    }
    fn look_for_rows(&self, of: CrmKind, sheet: &Sheet) -> Vec<Choice> {
        match sheet {
            Sheet::Field { .. } => self.field_rows(of),
            Sheet::Rule { group, rule, .. } => {
                let fields = self.rule_fields();
                let rule = self.rule_at(of, *group, *rule);
                let field = rule.and_then(|r| crm_fields::find(of, &r.field, &fields));
                match rule.zip(field) {
                    Some((rule, field)) => self.value_rows(of, &field, rule),
                    None => vec![],
                }
            }
            Sheet::Save => vec![],
        }
    }
    fn field_rows(&self, of: CrmKind) -> Vec<Choice> {
        let fields = self.rule_fields();
        let q = fold(self.crm.rules.text.text.trim());
        let all = crm_fields::all(of, &fields);
        let all = all.into_iter().filter(Known::filters);
        let named = all.map(|f| (field_name(&f), f));
        let mut found: Vec<_> = named.filter(|(name, _)| fold(name).contains(&q)).collect();
        found.sort_by_key(|(name, _)| !fold(name).starts_with(&q));
        let row = |(name, f): (String, Known<'_>)| Choice::new(name, Set::Field(f.name().into()));
        found.into_iter().map(row).collect()
    }
    fn value_rows(&self, of: CrmKind, field: &Known<'_>, rule: &Rule) -> Vec<Choice> {
        let holds = field.holds();
        let typed = self.crm.rules.text.text.trim();
        let ask = |is: Is, value: Option<RuleValue>| {
            let said = self.asked_said(field, is, value.as_ref());
            Choice {
                on: rule.is == is && rule.value == value,
                ..Choice::new(said, Set::Ask(is, value))
            }
        };
        let mut rows = if chosen(holds) {
            self.option_rows(of, field, rule)
        } else if holds == Holds::Yesno {
            let one = |yes| ask(Is::Is, Some(RuleValue::Yesno(yes)));
            vec![one(true), one(false)]
        } else if dated(holds) {
            self.day_rows(typed, &ask)
        } else if matches!(holds, Holds::Number | Holds::Money | Holds::Percent) {
            let cents = if holds == Holds::Money { 100.0 } else { 1.0 };
            let value = |n: &f64| RuleValue::Number((n * cents * 100.0).round() / 100.0);
            match &typed::numbers(typed)[..] {
                [a, b] => vec![ask(
                    Is::Between,
                    Some(RuleValue::Many(vec![value(a), value(b)])),
                )],
                all => [Is::More, Is::Less, Is::Is, Is::IsNot]
                    .map(|is| ask(is, all.first().map(value)))
                    .into(),
            }
        } else {
            let words: Vec<RuleValue> = typed::words(typed).iter().map(|w| text(w)).collect();
            let several = words.len() > 1;
            let value = many(words);
            let all = [Is::Contains, Is::NotContains, Is::Is, Is::IsNot, Is::Starts];
            let fits = |is: &Is| holds.asks().contains(is);
            let all = all.into_iter().filter(fits).map(|is| match is {
                Is::Is if several => Is::AnyOf,
                Is::IsNot if several => Is::NoneOf,
                is => is,
            });
            all.map(|is| ask(is, value.clone())).collect()
        };
        // Whoever looks for an option, or types days, means none of these.
        let searches = (chosen(holds) || dated(holds)) && !typed.is_empty();
        // A built-in switch is on or off and never empty.
        let always = matches!(field, Known::Builtin(_)) && holds == Holds::Yesno;
        if !searches && !always {
            let first = rows.len();
            rows.extend([ask(Is::Empty, None), ask(Is::Filled, None)]);
            rows[first].line = first > 0;
        }
        rows
    }
    fn day_rows(&self, typed: &str, ask: &dyn Fn(Is, Option<RuleValue>) -> Choice) -> Vec<Choice> {
        let day = |d: chrono::NaiveDate| text(&d.to_string());
        let count = |n: u32| RuleValue::Number(n.into());
        let usual = || {
            DAYS.map(|(is, n)| match (is, n) {
                (Is::Before | Is::After, None) => ask(is, Some(text("today"))),
                (is, n) => ask(is, n.map(count)),
            })
        };
        if typed.is_empty() {
            let mut rows: Vec<Choice> = usual().into();
            // What it asked when the menu opened stands first, where somebody sees it.
            if let Some((is, value)) = self.crm.rules.was.clone()
                && !matches!(is, Is::Empty | Is::Filled)
                && (takes_nothing(is) || value.is_some())
            {
                let first = ask(is, value);
                rows.retain(|r| r.set != first.set);
                rows.insert(0, first);
            }
            return rows;
        }
        let read = typed::days(typed, self.today());
        if !read.is_empty() {
            let one = |d| match d {
                Days::Count(is, n) => ask(is, Some(count(n))),
                Days::On(is, d) => ask(is, Some(day(d))),
                Days::Between(a, b) => {
                    ask(Is::Between, Some(RuleValue::Many(vec![day(a), day(b)])))
                }
            };
            return read.into_iter().map(one).collect();
        }
        let q = fold(typed);
        let has = |c: &Choice| {
            let said = fold(&c.text);
            // "nächster Monat" finds "nächsten Monat".
            let word = |w: &str| {
                let stem = match w.len() {
                    0..=4 => w,
                    n => w.get(..n - 1).unwrap_or(w),
                };
                said.split_whitespace().any(|x| x.starts_with(stem))
            };
            q.split_whitespace().all(word)
        };
        usual().into_iter().filter(has).collect()
    }
    fn option_rows(&self, of: CrmKind, field: &Known<'_>, rule: &Rule) -> Vec<Choice> {
        let d = &self.db;
        let on = listed(rule.value.as_ref());
        let q = fold(self.crm.rules.text.text.trim());
        let mut searched = false;
        let mut all: Vec<(RuleValue, String, Glyph, String)> = vec![];
        let mut add = |id: &str, name: &str, glyph: Glyph, note: &str| {
            all.push((text(id), name.into(), glyph, note.into()));
        };
        let id = |id: &str| wire_id(id).to_string();
        match field.holds() {
            Holds::One(what) | Holds::Many(what) => match what {
                Points::Person => {
                    add("me", t!("crm_rules.me"), Glyph::Badge(d.me.clone()), "");
                    // An agent can have a task, and never a customer.
                    let fits = |w: &&Who| !w.gone && (w.human || of == CrmKind::Task);
                    for w in d.who.iter().filter(fits) {
                        let glyph = Glyph::Badge(w.id.clone());
                        add(&id(&d.lasting_person(&w.id)), &w.name, glyph, "");
                    }
                }
                Points::Project => {
                    for p in d.projects.iter() {
                        add(
                            &id(&d.lasting_project(&p.id)),
                            &p.name,
                            Glyph::Bead(p.bead),
                            "",
                        );
                    }
                }
                Points::Label => {
                    for l in d.labels.iter() {
                        add(&id(&l.id), &l.name, Glyph::Icon(&icons::TAG), "");
                    }
                }
                Points::Pipeline => {
                    for p in d.open_pipelines() {
                        add(&p.id, &p.name, Glyph::None, "");
                    }
                }
                Points::Stage => {
                    let several = d.open_pipelines().count() > 1;
                    for p in d.open_pipelines() {
                        let note = if several { &*p.name } else { "" };
                        for x in &p.is.stages {
                            add(&x.id.to_string(), &x.name, Glyph::None, note);
                        }
                    }
                }
                Points::Company => {
                    searched = true;
                    for c in d.companies.iter() {
                        add(&c.id, &c.name, Glyph::Icon(&icons::COMPANY), "");
                    }
                }
                Points::Contact => {
                    searched = true;
                    for c in d.contacts.iter() {
                        add(&id(&c.id), &c.name, Glyph::Icon(&icons::USER), &c.company);
                    }
                }
                Points::Deal => {
                    searched = true;
                    for x in d.deals.iter() {
                        add(&x.id, &x.name, Glyph::Icon(&icons::DEAL), "");
                    }
                }
            },
            _ => {
                for key in field.options() {
                    add(key, &option_name(field, key), Glyph::None, "");
                }
            }
        }
        // One that is gone can still be taken out of the rule.
        let missing = |v: &&RuleValue| !all.iter().any(|x| x.0 == **v);
        let gone: Vec<_> = on.iter().filter(missing).cloned().collect();
        all.extend(gone.into_iter().map(|v| {
            let name = self.value_said(field, &v);
            (v, name, Glyph::None, String::new())
        }));
        all.retain(|x| fold(&x.1).contains(&q));
        if searched {
            // The ones it had stand first, and none jumps away under the pointer.
            let was = self.crm.rules.was.as_ref();
            let was = listed(was.and_then(|w| w.1.as_ref()));
            all.sort_by_cached_key(|x| {
                let name = fold(&x.1);
                (!was.contains(&x.0), !name.starts_with(&q), name)
            });
            all.truncate(SHOWN);
        }
        let rows = all.into_iter().map(|(value, name, glyph, note)| Choice {
            glyph,
            note,
            ticks: true,
            on: on.contains(&value),
            ..Choice::new(name, Set::Flip(value))
        });
        rows.collect()
    }
    /// The row that Enter takes: the one that holds, or where several can be on the one somebody
    /// went to.
    pub fn rule_mark(&self, sheet: &Sheet, rows: &[Choice]) -> Option<usize> {
        let several = matches!(sheet, Sheet::Field { .. }) || rows.iter().any(|r| r.ticks);
        if several {
            return (!rows.is_empty()).then(|| self.crm.rules.at.min(rows.len() - 1));
        }
        rows.iter().position(|r| r.on)
    }
    /// What stands in the empty field, or nothing where nobody has to type.
    pub fn rule_hint(&self, sheet: &Sheet) -> Option<&'static str> {
        let of = on(self)?;
        let Sheet::Rule { group, rule, .. } = sheet else {
            return Some(t!("crm_rules.find_field"));
        };
        let fields = self.rule_fields();
        let field = crm_fields::find(of, &self.rule_at(of, *group, *rule)?.field, &fields)?;
        match field.holds() {
            Holds::Yesno => None,
            Holds::Date | Holds::Moment => Some(t!("crm_rules.type_days")),
            Holds::Number | Holds::Money | Holds::Percent => Some(t!("crm_rules.type_number")),
            holds if chosen(holds) => Some(t!("crm_rules.find")),
            _ => Some(t!("crm_rules.type_text")),
        }
    }
    /// What can be added to the question of the open rule: everything but these, and also what is
    /// empty. Each says whether it is on.
    pub fn rule_ways(&self, group: usize, rule: usize) -> [Option<bool>; 2] {
        let Some((of, rule)) = on(self).and_then(|of| Some((of, self.rule_at(of, group, rule)?)))
        else {
            return [None, None];
        };
        let fields = self.rule_fields();
        let picks = crm_fields::find(of, &rule.field, &fields).is_some_and(|f| chosen(f.holds()));
        let asks = !matches!(rule.is, Is::Empty | Is::Filled);
        let not = matches!(rule.is, Is::IsNot | Is::NoneOf);
        [
            (picks && asks).then_some(not),
            may_be_empty(rule.is).then_some(rule.or_empty == Some(true)),
        ]
    }
}

// ── What somebody does ─────────────────────────────────────────────────────

/// Without what waits for a value or for a rule.
fn holding(rules: &Rules) -> Option<Rules> {
    let groups = rules.any.iter().map(|g| RuleGroup {
        all: g.all.iter().filter(|r| says(r)).cloned().collect(),
    });
    let any: Vec<_> = groups.filter(|g| !g.all.is_empty()).collect();
    (!any.is_empty()).then_some(Rules { any })
}
/// It does not wait for a value.
pub fn says(rule: &Rule) -> bool {
    takes_nothing(rule.is) || !listed(rule.value.as_ref()).is_empty()
}
fn settle(s: &mut State, of: CrmKind) {
    if let Some(list) = s.crm.rules.lists.get_mut(&of) {
        let holds = holding(&list.now);
        if holds != list.holds {
            list.holds = holds;
            s.crm.rules.turn += 1;
        }
    }
}
/// Changes the rules. Every step can be taken back.
fn change(s: &mut State, of: CrmKind, f: impl FnOnce(&mut Rules)) {
    remember(s, of);
    edit(s, of, f);
}
/// A rule from somewhere else in a list, like a chip on a card: into every group, or out of all of
/// them if it is there already.
pub(super) fn flip(s: &mut State, of: CrmKind, rule: &Rule) {
    change(s, of, |r| {
        if r.any.is_empty() {
            r.any.push(RuleGroup { all: vec![] });
        }
        let there = r.any.iter().all(|g| g.all.contains(rule));
        for g in &mut r.any {
            g.all.retain(|x| x != rule);
            g.all.extend((!there).then(|| rule.clone()));
        }
        r.any.retain(|g| !g.all.is_empty());
    });
}
fn remember(s: &mut State, of: CrmKind) {
    let list = s.crm.rules.lists.entry(of).or_default();
    let now = holding(&list.now).unwrap_or_default();
    if list.past.last() != Some(&now) {
        list.past.push(now);
    }
}
fn edit(s: &mut State, of: CrmKind, f: impl FnOnce(&mut Rules)) {
    f(&mut s.crm.rules.lists.entry(of).or_default().now);
    settle(s, of);
}
/// A menu closed over a rule without a value: the rule goes, too.
fn tidy(s: &mut State, of: CrmKind) {
    if s.rule_edited().is_some() {
        return;
    }
    let open = s.crm.rules.open;
    if let Some(list) = s.crm.rules.lists.get_mut(&of) {
        list.now.any.iter_mut().for_each(|g| g.all.retain(says));
        // In the panel a new group waits for its first rule.
        list.now.any.retain(|g| open || !g.all.is_empty());
    }
}
fn show_sheet(s: &mut State, sheet: Sheet) {
    s.crm.rules.at = 0;
    s.ov = Some(Overlay::Crm(crm::Sheet::Rules(sheet)));
}
fn open_rule(s: &mut State, of: CrmKind, group: usize, rule: usize, anchor: String) {
    let fields = s.rule_fields();
    let Some(now) = s.rule_at(of, group, rule).cloned() else {
        return;
    };
    let Some(field) = crm_fields::find(of, &now.field, &fields) else {
        return;
    };
    let values = listed(now.value.as_ref());
    let holds = field.holds();
    let typed = |v: &RuleValue| match v {
        RuleValue::Number(n) if holds == Holds::Money => number(n / 100.0),
        RuleValue::Number(n) => number(*n),
        RuleValue::Text(t) => t.to_string(),
        _ => String::new(),
    };
    let between = if now.is == Is::Between { " – " } else { ", " };
    let text = match chosen(holds) || dated(holds) || holds == Holds::Yesno {
        true => String::new(),
        false => {
            let all: Vec<_> = values.iter().map(typed).collect();
            all.join(between)
        }
    };
    s.crm.rules.text = TextEdit::new(text);
    s.crm.rules.was = Some((now.is, now.value.clone()));
    show_sheet(
        s,
        Sheet::Rule {
            group,
            rule,
            anchor,
        },
    );
}
/// Puts the row into the rule that is open. Returns whether it is complete then.
fn take(s: &mut State, of: CrmKind, set: Set) -> bool {
    let Some((group, rule)) = s.rule_edited() else {
        return false;
    };
    let mut done = false;
    edit(s, of, |rules| {
        let rule = rules.any.get_mut(group).and_then(|g| g.all.get_mut(rule));
        let Some(rule) = rule else { return };
        match set {
            Set::Ask(is, value) => (rule.is, rule.value) = (is, value),
            Set::Flip(value) => {
                let not = matches!(rule.is, Is::IsNot | Is::NoneOf);
                rule.is = if not { Is::NoneOf } else { Is::AnyOf };
                let mut all = listed(rule.value.as_ref()).to_vec();
                match all.iter().position(|v| *v == value) {
                    Some(at) => drop(all.remove(at)),
                    // As many as the server takes.
                    None if all.len() < 200 => all.push(value),
                    None => {}
                }
                rule.value = many(all);
            }
            Set::Field(_) => {}
        }
        if !may_be_empty(rule.is) {
            rule.or_empty = None;
        }
        done = says(rule);
    });
    done
}
/// Somebody typed in the field of the open menu.
pub(crate) fn typed_in(s: &mut State) {
    s.crm.rules.at = 0;
    let Some(of) = on(s) else { return };
    let Some(Overlay::Crm(crm::Sheet::Rules(sheet @ Sheet::Rule { group, rule, .. }))) =
        s.ov.clone()
    else {
        return;
    };
    let rows = s.rule_rows(&sheet);
    if rows.is_empty() {
        // Nobody knows what that means, so it asks again what it asked before.
        if s.rule_hint(&sheet) == Some(t!("crm_rules.type_days"))
            && let Some((is, value)) = s.crm.rules.was.clone()
        {
            take(s, of, Set::Ask(is, value));
        }
        return;
    }
    // Where several can be chosen the text only finds them.
    if rows.iter().any(|r| r.ticks) {
        return;
    }
    let Some(is) = s.rule_at(of, group, rule).map(|r| r.is) else {
        return;
    };
    let empty = s.crm.rules.text.text.trim().is_empty();
    let dates = rows
        .iter()
        .any(|r| matches!(r.set, Set::Ask(Is::Today | Is::LastDays, _)));
    // An empty field of days shows the usual ones, and what was chosen stays.
    if empty && dates {
        return;
    }
    let same = |r: &&Choice| matches!(r.set, Set::Ask(x, _) if alike(x, is) && !takes_nothing(x));
    let row = rows.iter().find(same).or(rows.first());
    if let Some(set) = row.map(|r| r.set.clone()) {
        take(s, of, set);
    }
}

pub(super) fn act(s: &mut State, act: Do) {
    let Some(of) = on(s) else { return };
    match act {
        Do::Row(n) => return row(s, of, n),
        Do::Not | Do::OrEmpty => {
            let Some((group, rule)) = s.rule_edited() else {
                return;
            };
            return edit(s, of, |rules| {
                let Some(rule) = rules.any.get_mut(group).and_then(|g| g.all.get_mut(rule)) else {
                    return;
                };
                if let Do::OrEmpty = act {
                    rule.or_empty = (rule.or_empty != Some(true)).then_some(true);
                    return;
                }
                rule.is = match rule.is {
                    Is::IsNot | Is::NoneOf => Is::AnyOf,
                    _ => Is::NoneOf,
                };
                rule.or_empty = None;
            });
        }
        _ => {}
    }
    if !matches!(act, Do::Private(_) | Do::Named) {
        s.ov = None;
        // The page of a record beside the list and the panel need the same place.
        tidy(s, of);
    }
    match act {
        Do::Panel => {
            let open = open(s);
            s.commit_inspector();
            s.crm.peek = None;
            s.crm.rules.open = !open;
            tidy(s, of);
        }
        Do::Fields(group, anchor) => {
            s.crm.rules.text.clear();
            show_sheet(s, Sheet::Field { group, anchor });
        }
        Do::Edit(group, rule, anchor) => {
            remember(s, of);
            open_rule(s, of, group, rule, anchor);
        }
        Do::Remove(group, rule) => change(s, of, |r| {
            if let Some(g) = r.any.get_mut(group).filter(|g| rule < g.all.len()) {
                g.all.remove(rule);
            }
            r.any.retain(|g| !g.all.is_empty());
        }),
        Do::CopyGroup(group) => change(s, of, |r| {
            if let Some(g) = r.any.get(group).cloned().filter(|_| r.any.len() < GROUPS) {
                r.any.insert(group + 1, g);
            }
        }),
        Do::DropGroup(group) => change(s, of, |r| {
            if group < r.any.len() {
                r.any.remove(group);
            }
        }),
        Do::Clear => change(s, of, |r| r.any.clear()),
        Do::Reset => {
            let base = s.crm.rules.lists.get(&of).map(|l| l.base.clone());
            change(s, of, |r| *r = base.unwrap_or_default());
        }
        Do::Back => {
            if let Some(list) = s.crm.rules.lists.get_mut(&of) {
                while let Some(was) = list.past.pop() {
                    if holding(&was) != list.holds {
                        list.now = was;
                        break;
                    }
                }
                settle(s, of);
            }
        }
        Do::Save => {
            let title = s.rules_title(of, s.rule_groups(of));
            let x = &mut s.crm.rules;
            (x.name, x.titled, x.private) = (TextEdit::new(title.clone()), title, true);
            show_sheet(s, Sheet::Save);
        }
        Do::Private(private) => {
            let all = Rules {
                any: s.rule_groups(of).to_vec(),
            };
            let title = match private {
                true => s.rules_title(of, &all.any),
                false => s.rules_title(of, &s.shared_rules(of, &all).any),
            };
            let x = &mut s.crm.rules;
            x.private = private;
            if x.name.text == x.titled {
                (x.name, x.titled) = (TextEdit::new(title.clone()), title);
            }
        }
        Do::Named => named(s, of),
        Do::Update => {
            let Some(id) = s.rules_view(of).map(String::from) else {
                return;
            };
            let rules = now(s, of).cloned();
            let view = s.db.crm_views.by_id(&id);
            let shared = view.is_some_and(|v| v.visibility == Scope::Workspace);
            if shared && rules.as_ref().is_some_and(|r| s.shared_rules(of, r) != *r) {
                // Without that rule everybody would get another view than the one on screen.
                return s.warn(t!("crm_rules.names_private"), ToastAct::None);
            }
            let msg = t!("crm_rules.view_updated");
            let mut view = crm_lists::shape(s, of);
            view["rules"] = json!(rules);
            s.save_setup(msg, SetUp::View, &id, view);
            fixed(s, of, Some(id.clone()));
            crm_lists::kept(s, of, &id);
        }
        Do::Row(_) | Do::Not | Do::OrEmpty => {}
    }
}
fn row(s: &mut State, of: CrmKind, n: usize) {
    let Some(Overlay::Crm(crm::Sheet::Rules(sheet))) = s.ov.clone() else {
        return;
    };
    let Some(choice) = s.rule_rows(&sheet).into_iter().nth(n) else {
        return;
    };
    match (choice.set, sheet) {
        (Set::Field(name), Sheet::Field { group, anchor }) => {
            let fields = s.rule_fields();
            let Some(field) = crm_fields::find(of, &name, &fields) else {
                return;
            };
            let rule = Rule {
                field: Short::new(&name).unwrap_or_default(),
                is: first_question(field.holds()),
                value: None,
                or_empty: None,
            };
            remember(s, of);
            let last = s.rule_groups(of).len().saturating_sub(1);
            let group = group.unwrap_or(last);
            let full = s.rule_groups(of).get(group).map_or(0, |g| g.all.len()) >= RULES;
            if full {
                return s.warn(t!("crm_rules.group_is_full"), ToastAct::None);
            }
            edit(s, of, |r| {
                while r.any.len() <= group {
                    r.any.push(RuleGroup { all: vec![] });
                }
                r.any[group].all.push(rule);
            });
            let rule = s.rule_groups(of)[group].all.len() - 1;
            open_rule(s, of, group, rule, anchor);
        }
        (set @ Set::Flip(_), _) => {
            s.crm.rules.at = n;
            take(s, of, set);
        }
        (set @ Set::Ask(..), _) => {
            if take(s, of, set) {
                s.ov = None;
            }
        }
        _ => {}
    }
}
/// The view says now what the list shows.
fn fixed(s: &mut State, of: CrmKind, view: Option<String>) {
    let list = s.crm.rules.lists.entry(of).or_default();
    list.view = view;
    list.now = list.holds.clone().unwrap_or_default();
    list.base = list.now.clone();
    list.past.clear();
}
fn named(s: &mut State, of: CrmKind) {
    let name: String = s.crm.rules.name.text.trim().chars().take(180).collect();
    if name.is_empty() {
        return;
    }
    let last = s.db.crm_views.iter().map(|v| v.position);
    let position = last.fold(0.0, f64::max) + 1.0;
    let scope = match s.crm.rules.private {
        true => "private",
        false => "workspace",
    };
    let mut rules = now(s, of).cloned();
    if !s.crm.rules.private {
        rules = rules.and_then(|r| holding(&s.shared_rules(of, &r)));
    }
    let mut view = json!({"of": of, "name": name, "visibility": scope, "position": position,
        "rules": rules});
    // What the list has besides: its columns, how it is sorted, list or board.
    if let (Some(view), Value::Object(more)) = (view.as_object_mut(), crm_lists::shape(s, of)) {
        view.extend(more);
        view.retain(|_, v| !v.is_null());
    }
    s.ov = None;
    let id = uuid::Uuid::new_v4().to_string();
    let msg = t!("crm_rules.view_saved", name = name);
    s.save_setup(msg, SetUp::View, &id, view);
    // The list shows the view as everybody gets it.
    if rules != now(s, of).cloned() {
        change(s, of, |now| *now = rules.unwrap_or_default());
    }
    fixed(s, of, Some(id.clone()));
    crm_lists::kept(s, of, &id);
}

/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    let kinds: Vec<CrmKind> = s.crm.rules.lists.keys().copied().collect();
    for of in kinds {
        let views = &s.db.crm_views;
        let Some(list) = s.crm.rules.lists.get_mut(&of) else {
            continue;
        };
        let Some(id) = &list.view else { continue };
        let Some(view) = views.iter().find(|v| v.id == *id) else {
            list.view = None;
            continue;
        };
        let rules = view.is.rules.clone().unwrap_or_default();
        if rules != list.base {
            // Somebody else changed the view. What somebody changed here stays.
            let same = holding(&list.base) == list.holds;
            list.base = rules.clone();
            if same {
                list.now = rules;
                settle(s, of);
            }
        }
    }
}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    let Some(of) = on(s).filter(|_| !typing && e.mods == Mods::default()) else {
        return false;
    };
    let act = match &e.key {
        Key::Text(f) if matches!(&**f, "f" | "F") => {
            let last = s.rule_groups(of).len().saturating_sub(1);
            let anchor = match open(s) {
                true => format!("rules-add-{last}"),
                false => BUTTON.into(),
            };
            Do::Fields(None, anchor)
        }
        Key::Escape if open(s) => Do::Panel,
        _ => return false,
    };
    s.pointer = false;
    tx.instant();
    s.run(act.into(), tx);
    true
}
/// The key of the button in the header of a list.
pub const BUTTON: &str = "rules-button";

/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(s: &mut State, sheet: &Sheet, e: &KeyEvent, tx: &mut Tx) -> bool {
    if *sheet == Sheet::Save {
        return false;
    }
    let rows = s.rule_rows(sheet);
    let mark = s.rule_mark(sheet, &rows);
    s.pointer = false;
    match &e.key {
        Key::Down | Key::Up => {
            let n = rows.len();
            if n == 0 {
                return true;
            }
            let down = e.key == Key::Down;
            let to = match mark {
                Some(at) => (at + if down { 1 } else { n - 1 }) % n,
                None if down => 0,
                None => n - 1,
            };
            tx.instant();
            tx.scroll_into_view(format!("rule-row-{to}"));
            s.crm.rules.at = to;
            let set = rows[to].set.clone();
            // Where only one can be on, it holds as soon as somebody gets there.
            if matches!(set, Set::Ask(..))
                && !rows.iter().any(|r| r.ticks)
                && let Some(of) = on(s)
            {
                take(s, of, set);
            }
            true
        }
        // A focused button keeps its own Enter.
        Key::Enter if tx.focused().is_some_and(|f| f != FIELD) => false,
        Key::Enter => {
            tx.instant();
            let act: Act = match mark {
                Some(at) => Do::Row(at).into(),
                None => Act::CloseOverlay,
            };
            s.run(act, tx);
            true
        }
        _ => false,
    }
}
/// The key of the text field in the menu.
pub const FIELD: &str = "rules-text";

/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(s: &State, sheet: &Sheet) -> bool {
    match sheet {
        Sheet::Save => s.crm.rules.name.focused,
        _ => s.crm.rules.text.focused,
    }
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(_: &State) -> Vec<Field<'_>> {
    vec![]
}
