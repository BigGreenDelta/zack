//! The customers of a team: people, companies, deals, what was said, and how all of it is shown.
use super::*;
use std::collections::BTreeMap;

/// Text with at most `N` characters. Around it nothing counts, and empty means nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(transparent)]
pub struct Short<const N: usize>(String);
impl<const N: usize> Short<N> {
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        (text.chars().count() <= N).then(|| Self(text.to_owned()))
    }
    /// `None` for an empty one.
    pub fn filled(self) -> Option<String> {
        (!self.0.is_empty()).then_some(self.0)
    }
}
impl<const N: usize> std::ops::Deref for Short<N> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl<'de, const N: usize> Deserialize<'de> for Short<N> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::new(&text).ok_or_else(|| serde::de::Error::custom("invalid text length"))
    }
}
impl<const N: usize> JsonSchema for Short<N> {
    fn inline_schema() -> bool {
        true
    }
    fn schema_name() -> std::borrow::Cow<'static, str> {
        format!("Short{N}").into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "string", "maxLength": N})
    }
}

macro_rules! words {
    ($($(#[$meta:meta])* pub enum $name:ident { $($(#[$at:meta])* $variant:ident,)+ })+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Copy, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$at])* $variant,)+ }
        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant,)+];
        }
    )+};
}
words! {
    /// What a rule, a field, a view or an import is about. A task is an issue.
    pub enum CrmKind {
        Contact,
        Company,
        Deal,
        Task,
    }
    /// How far somebody is on the way to being a customer. By itself it only moves forward.
    pub enum Lifecycle {
        Subscriber,
        Lead,
        MarketingLead,
        SalesLead,
        Opportunity,
        Customer,
        Evangelist,
        Other,
    }
    pub enum LeadStatus {
        New,
        Open,
        InProgress,
        OpenDeal,
        Unqualified,
        Attempted,
        Connected,
        BadTiming,
    }
    pub enum StageKind {
        Open,
        Won,
        Lost,
    }
    pub enum DealKind {
        New,
        Existing,
    }
    pub enum TaskKind {
        Todo,
        Call,
        Email,
    }
    pub enum Direction {
        In,
        Out,
    }
    pub enum FieldType {
        Text,
        Long,
        Number,
        Money,
        Percent,
        Date,
        Moment,
        Yesno,
        Choice,
        Choices,
        Mail,
        Phone,
        Link,
        Person,
    }
    pub enum CrmLayout {
        List,
        Board,
    }
    pub enum Is {
        Is,
        IsNot,
        AnyOf,
        NoneOf,
        Contains,
        NotContains,
        Starts,
        More,
        Less,
        Between,
        Before,
        After,
        LastDays,
        NextDays,
        Today,
        ThisWeek,
        LastWeek,
        NextWeek,
        ThisMonth,
        LastMonth,
        NextMonth,
        ThisQuarter,
        LastQuarter,
        NextQuarter,
        ThisYear,
        Empty,
        Filled,
    }
}

/// The value of an own field. A day is `2026-12-29`, a moment is UTC, money is whole cents, a choice
/// is the key of its option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FieldValue {
    Yesno(bool),
    Number(f64),
    Text(Short<4000>),
    Many(#[schemars(length(max = 100))] Vec<Short<180>>),
}
/// Own fields by their key.
pub type FieldValues = BTreeMap<String, FieldValue>;
/// What a save changes. A key that is left out stays, `null` empties it.
pub type FieldPatch = BTreeMap<String, Option<FieldValue>>;

record! {
    pub struct Money {
        /// Three letters, like EUR.
        pub currency: String,
        pub cents: i64,
    }
    #[derive(Default)]
    /// The people, companies and deals that a note or a task is about.
    pub struct About {
        #[schemars(length(max = 50))]
        pub contacts: Option<Vec<Id>>,
        #[schemars(length(max = 50))]
        pub companies: Option<Vec<Id>>,
        #[schemars(length(max = 50))]
        pub deals: Option<Vec<Id>>,
    }

    pub struct Company {
        pub id: Id,
        pub rev: Rev,
        pub name: String,
        /// Without `www.`. The mail addresses of its people end in it.
        pub domain: Option<String>,
        /// Further ones.
        pub domains: Option<Vec<String>>,
        pub phone: Option<String>,
        pub website: Option<String>,
        pub linkedin: Option<String>,
        pub industry: Option<String>,
        /// How many people work there.
        pub size: Option<u32>,
        pub address: Option<String>,
        pub zip: Option<String>,
        pub city: Option<String>,
        pub country: Option<String>,
        pub about: Option<String>,
        pub parent: Option<Id>,
        pub owner: Option<Id>,
        pub lifecycle: Option<Lifecycle>,
        pub lead: Option<LeadStatus>,
        pub labels: Option<Vec<Id>>,
        pub fields: Option<FieldValues>,
        /// Where it came from, like `hubspot`.
        pub source: Option<String>,
        /// The last thing that happened, and the last call, mail or meeting.
        pub last: Option<Time>,
        pub contacted: Option<Time>,
        pub scope: Scope,
        pub creator: Id,
        pub created: Time,
        pub archived: bool,
    }
    pub struct CompanyDetail {
        pub company: Company,
        pub contacts: u32,
        pub open: Vec<Money>,
        pub won: Vec<Money>,
        pub next_task: Option<NextTask>,
    }
    /// The open issue about a customer that is due first.
    pub struct NextTask {
        pub id: Id,
        pub title: String,
        pub task: Option<TaskKind>,
        pub due_on: Option<Date>,
        pub due_time: Option<String>,
        pub assignee: Option<Id>,
    }
    pub struct CompanyListInput {
        pub id: Option<Id>,
        /// Words in the name, the domain and the other fields.
        pub text: Option<Short<200>>,
        pub rules: Option<Rules>,
        pub sort: Option<Vec<Sort>>,
        pub owner: Option<Id>,
        /// Nothing happened for so many days.
        #[schemars(range(min = 1, max = 3650))]
        pub quiet_days: Option<u32>,
        pub archived: Option<bool>,
        #[schemars(range(min = 1, max = 100))]
        pub limit: Option<u32>,
        pub cursor: Option<String>,
    }
    /// A field that is left out stays as it is. Null clears it.
    pub struct CompanySaveInput {
        pub id: Id,
        pub expected: Rev,
        /// A new company needs a name.
        pub name: Option<Short<180>>,
        pub domain: Option<Option<Short<253>>>,
        #[schemars(length(max = 20))]
        pub domains: Option<Vec<Short<253>>>,
        pub phone: Option<Option<Short<60>>>,
        pub website: Option<Option<Short<500>>>,
        pub linkedin: Option<Option<Short<500>>>,
        pub industry: Option<Option<Short<160>>>,
        pub size: Option<Option<u32>>,
        pub address: Option<Option<Short<300>>>,
        pub zip: Option<Option<Short<30>>>,
        pub city: Option<Option<Short<160>>>,
        pub country: Option<Option<Short<160>>>,
        pub about: Option<Option<Short<4000>>>,
        pub parent: Option<Option<Id>>,
        pub owner: Option<Option<Id>>,
        pub lifecycle: Option<Option<Lifecycle>>,
        pub lead: Option<Option<LeadStatus>>,
        #[schemars(length(max = 50))]
        pub labels: Option<Vec<Id>>,
        pub fields: Option<FieldPatch>,
        pub scope: Option<Scope>,
        pub archived: Option<bool>,
        /// A person told you to replace what a person wrote by hand.
        pub told: Option<bool>,
    }

    pub struct Deal {
        pub id: Id,
        pub rev: Rev,
        pub name: String,
        pub cents: Option<i64>,
        /// Three letters, like EUR.
        pub currency: String,
        pub pipeline: Id,
        pub stage: Id,
        /// When it is expected to close, or did.
        pub close_on: Option<Date>,
        pub owner: Option<Id>,
        /// The first one is the main one.
        pub companies: Option<Vec<Id>>,
        pub contacts: Option<Vec<Id>>,
        pub priority: Option<Priority>,
        pub kind: Option<DealKind>,
        /// Percent. Without one the stage says it.
        pub probability: Option<u8>,
        pub next: Option<String>,
        pub about: Option<String>,
        pub reason: Option<String>,
        pub project: Option<Id>,
        pub labels: Option<Vec<Id>>,
        pub fields: Option<FieldValues>,
        pub source: Option<String>,
        /// Its place in the stage, set by hand.
        pub position: f64,
        pub stage_since: Time,
        pub closed: Option<Time>,
        pub last: Option<Time>,
        pub contacted: Option<Time>,
        pub scope: Scope,
        pub creator: Id,
        pub created: Time,
        pub archived: bool,
        /// Only in the answer of a save: what its new stage would have set, and a person wrote by
        /// hand. It stayed.
        pub kept: Option<Vec<String>>,
    }
    pub struct DealListInput {
        pub id: Option<Id>,
        pub text: Option<Short<200>>,
        pub rules: Option<Rules>,
        pub sort: Option<Vec<Sort>>,
        pub pipeline: Option<Id>,
        pub stage: Option<Id>,
        /// Open, won or lost.
        pub state: Option<StageKind>,
        pub owner: Option<Id>,
        pub company: Option<Id>,
        pub contact: Option<Id>,
        #[schemars(range(min = 1, max = 3650))]
        pub quiet_days: Option<u32>,
        pub archived: Option<bool>,
        #[schemars(range(min = 1, max = 100))]
        pub limit: Option<u32>,
        pub cursor: Option<String>,
    }
    pub struct DealListOutput {
        pub items: Vec<Deal>,
        pub cursor: Option<String>,
        pub total_count: u32,
        /// Over everything that was asked for, not only this page.
        pub sums: Vec<DealSum>,
    }
    /// One for each stage and currency.
    pub struct DealSum {
        pub stage: Id,
        pub currency: String,
        pub count: u32,
        pub cents: i64,
        /// Each amount times how likely it is.
        pub weighted: i64,
    }
    /// A field that is left out stays as it is. Null clears it.
    pub struct DealSaveInput {
        pub id: Id,
        pub expected: Rev,
        /// A new deal needs a name. It starts in the first stage of the first pipeline.
        pub name: Option<Short<180>>,
        pub cents: Option<Option<i64>>,
        pub currency: Option<Short<3>>,
        pub pipeline: Option<Id>,
        pub stage: Option<Id>,
        pub close_on: Option<Option<Date>>,
        pub owner: Option<Option<Id>>,
        #[schemars(length(max = 50))]
        pub companies: Option<Vec<Id>>,
        #[schemars(length(max = 50))]
        pub contacts: Option<Vec<Id>>,
        pub priority: Option<Option<Priority>>,
        pub kind: Option<Option<DealKind>>,
        #[schemars(range(max = 100))]
        pub probability: Option<Option<u8>>,
        pub next: Option<Option<Short<1000>>>,
        pub about: Option<Option<Short<4000>>>,
        /// Why it was won or lost.
        pub reason: Option<Option<Short<1000>>>,
        pub project: Option<Option<Id>>,
        #[schemars(length(max = 50))]
        pub labels: Option<Vec<Id>>,
        pub fields: Option<FieldPatch>,
        pub position: Option<f64>,
        pub scope: Option<Scope>,
        pub archived: Option<bool>,
        /// A person told you to replace what a person wrote by hand.
        pub told: Option<bool>,
    }

    pub struct Pipeline {
        pub id: Id,
        pub rev: Rev,
        pub name: String,
        pub position: f64,
        /// In their order.
        pub stages: Vec<DealStage>,
        /// What somebody should win in a month.
        pub goals: Option<Vec<Goal>>,
        pub archived: bool,
    }
    pub struct DealStage {
        pub id: Id,
        pub name: Short<80>,
        pub kind: StageKind,
        /// Percent.
        #[schemars(range(max = 100))]
        pub probability: u8,
        /// After so many days a deal stands still here.
        pub stale_days: Option<u32>,
        /// The fields that a deal must have to come here, own ones as `fields.key`.
        #[schemars(length(max = 20))]
        pub needs: Option<Vec<Short<80>>>,
        #[schemars(length(max = 10))]
        pub on_enter: Option<Vec<StageAction>>,
    }
    pub struct Goal {
        pub person: Id,
        pub money: Money,
    }
    /// A field of your own.
    pub struct Field {
        pub id: Id,
        pub rev: Rev,
        pub of: CrmKind,
        /// Its name in `fields`. It never changes.
        pub key: String,
        pub name: String,
        pub r#type: FieldType,
        pub options: Option<Vec<FieldOption>>,
        pub group: Option<String>,
        /// A new record of a person asks for it.
        pub required: Option<bool>,
        pub position: f64,
        pub archived: bool,
    }
    pub struct FieldOption {
        pub key: Short<80>,
        pub name: Short<180>,
    }
    pub struct CrmView {
        pub id: Id,
        pub rev: Rev,
        pub of: CrmKind,
        pub name: String,
        pub layout: CrmLayout,
        pub rules: Option<Rules>,
        /// Fields in their order, own ones as `fields.key`.
        pub columns: Option<Vec<String>>,
        pub sort: Option<Vec<Sort>>,
        pub pipeline: Option<Id>,
        pub position: f64,
        pub visibility: Scope,
        pub owner: Id,
        pub archived: bool,
    }
    /// How a team works with its customers. Its id is the one of the workspace.
    pub struct CrmSettings {
        pub id: Id,
        pub rev: Rev,
        /// What a new deal is counted in.
        pub currency: String,
        /// A contact comes to the company that has the domain of its mail address.
        pub company_by_mail: bool,
        /// A mail that goes to this address as a blind copy lands on the people in it.
        pub mail: Option<String>,
    }

    #[derive(Default)]
    /// Which records. One of `any` has to fit, and in it every rule.
    pub struct Rules {
        #[schemars(length(max = 10))]
        pub any: Vec<RuleGroup>,
    }
    pub struct RuleGroup {
        #[schemars(length(max = 20))]
        pub all: Vec<Rule>,
    }
    pub struct Rule {
        /// The name of a field as in the record, own ones as `fields.key`.
        pub field: Short<100>,
        pub is: Is,
        /// `me` is whoever looks. Two values for `between`.
        pub value: Option<RuleValue>,
        /// Also those that have nothing there.
        pub or_empty: Option<bool>,
    }
    pub struct Sort {
        pub field: Short<100>,
        pub down: Option<bool>,
    }

    pub struct CrmSetupInput {
        /// Only what belongs to these records.
        pub of: Option<CrmKind>,
    }
    pub struct CrmSetupOutput {
        pub settings: CrmSettings,
        pub pipelines: Vec<Pipeline>,
        pub fields: Vec<Field>,
        pub views: Vec<CrmView>,
    }
    /// Exactly one of these.
    pub struct CrmSaveInput {
        pub view: Option<CrmViewEdit>,
        /// The other three are for admins.
        pub field: Option<FieldEdit>,
        pub pipeline: Option<PipelineEdit>,
        pub settings: Option<CrmSettingsEdit>,
    }
    /// The one that was sent.
    pub struct CrmSaveOutput {
        pub view: Option<CrmView>,
        pub field: Option<Field>,
        pub pipeline: Option<Pipeline>,
        pub settings: Option<CrmSettings>,
    }
    pub struct CrmViewEdit {
        pub id: Id,
        pub expected: Rev,
        /// A new view needs this and a name.
        pub of: Option<CrmKind>,
        pub name: Option<Short<180>>,
        pub layout: Option<CrmLayout>,
        pub rules: Option<Option<Rules>>,
        #[schemars(length(max = 50))]
        pub columns: Option<Option<Vec<Short<100>>>>,
        #[schemars(length(max = 5))]
        pub sort: Option<Option<Vec<Sort>>>,
        pub pipeline: Option<Option<Id>>,
        pub position: Option<f64>,
        pub visibility: Option<Scope>,
        pub archived: Option<bool>,
    }
    pub struct FieldEdit {
        pub id: Id,
        pub expected: Rev,
        /// A new field needs this, a key, a name and a type. The first two never change.
        pub of: Option<CrmKind>,
        pub key: Option<Short<80>>,
        pub name: Option<Short<180>>,
        pub r#type: Option<FieldType>,
        #[schemars(length(max = 200))]
        pub options: Option<Option<Vec<FieldOption>>>,
        pub group: Option<Option<Short<80>>>,
        pub required: Option<bool>,
        pub position: Option<f64>,
        /// Hides it. What is in the records stays.
        pub archived: Option<bool>,
    }
    pub struct PipelineEdit {
        pub id: Id,
        pub expected: Rev,
        pub name: Option<Short<180>>,
        pub position: Option<f64>,
        /// All of them in their order. One is won, at least one is lost.
        #[schemars(length(min = 3, max = 30))]
        pub stages: Option<Vec<DealStage>>,
        /// Where the deals of a stage go that is not in `stages` any more.
        pub moved: Option<BTreeMap<Id, Id>>,
        #[schemars(length(max = 200))]
        pub goals: Option<Vec<Goal>>,
        pub archived: Option<bool>,
    }
    pub struct CrmSettingsEdit {
        pub expected: Rev,
        pub currency: Option<Short<3>>,
        pub company_by_mail: Option<bool>,
        /// Another address for mail. What is sent to the old one is dropped from then on.
        pub new_mail: Option<bool>,
    }

    /// Two records of the same kind become one. `keep` stays, gets what it has not, and everything
    /// that belonged to `gone` belongs to it. `event.undo` takes it back.
    pub struct CrmMergeInput {
        pub of: CrmKind,
        pub keep: Id,
        pub expected: Rev,
        pub gone: Id,
        pub gone_expected: Rev,
    }
    pub struct CrmMergeOutput {
        pub contact: Option<Contact>,
        pub company: Option<Company>,
        pub deal: Option<Deal>,
    }

    pub struct NoteListInput {
        /// Exactly one of the four.
        pub id: Option<Id>,
        pub contact: Option<Id>,
        /// Also what happened with its people.
        pub company: Option<Id>,
        pub deal: Option<Id>,
        pub kinds: Option<Vec<NoteKind>>,
        pub text: Option<Short<200>>,
        pub from: Option<Date>,
        pub to: Option<Date>,
        #[schemars(range(min = 1, max = 100))]
        pub limit: Option<u32>,
        pub cursor: Option<String>,
    }
}
pub type CompanyListOutput = List<CompanyDetail>;
pub type CompanySaveOutput = Company;
pub type DealSaveOutput = Deal;
/// Newest first, with pinned ones before all others on the first page.
pub type NoteListOutput = List<ContactNote>;

/// Happens on the server when a deal comes to a stage, once for each move and never in an import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum StageAction {
    /// Makes a task for the owner of the deal, or for `to`.
    Task {
        title: Short<180>,
        /// Due so many days later.
        days: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(transform = never_null)]
        to: Option<Id>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(transform = never_null)]
        task: Option<TaskKind>,
    },
    /// Tells somebody in their inbox.
    Tell {
        who: Id,
    },
    Set {
        field: Short<80>,
        value: FieldValue,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RuleValue {
    Yesno(bool),
    Number(f64),
    Text(Short<1000>),
    Many(#[schemars(length(max = 200))] Vec<RuleValue>),
}

/// Three capital letters.
pub fn is_currency(name: &str) -> bool {
    name.len() == 3 && name.bytes().all(|b| b.is_ascii_uppercase())
}
/// How the key of an own field looks.
pub fn is_field_key(key: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    key.starts_with(|c: char| c.is_ascii_lowercase()) && key.len() <= 80 && key.bytes().all(ok)
}
fn clock(time: &str) -> bool {
    let two = |s: &str, most: u8| s.len() == 2 && s.parse::<u8>().is_ok_and(|n| n <= most);
    time.split_once(':')
        .is_some_and(|(h, m)| two(h, 23) && two(m, 59))
}
fn one_of(given: &[bool]) -> bool {
    given.iter().filter(|g| **g).count() == 1
}
/// Whether every id is there once and none is missing.
fn apart(ids: Option<&Vec<Id>>, most: usize) -> bool {
    ids.is_none_or(|ids| {
        let mut once = ids.clone();
        once.sort_unstable();
        once.dedup();
        ids.len() <= most && once.len() == ids.len()
    })
}
impl About {
    pub fn is_empty(&self) -> bool {
        self.contacts().is_empty() && self.companies().is_empty() && self.deals().is_empty()
    }
    pub fn contacts(&self) -> &[Id] {
        self.contacts.as_deref().unwrap_or_default()
    }
    pub fn companies(&self) -> &[Id] {
        self.companies.as_deref().unwrap_or_default()
    }
    pub fn deals(&self) -> &[Id] {
        self.deals.as_deref().unwrap_or_default()
    }
    pub(crate) fn valid(&self) -> bool {
        [&self.contacts, &self.companies, &self.deals]
            .into_iter()
            .all(|ids| apart(ids.as_ref(), 50))
    }
}
/// What `about`, `task` and `due_time` of an issue have to be.
pub(crate) fn task_valid(about: Option<&About>, time: Option<&Short<5>>) -> bool {
    about.is_none_or(About::valid) && time.is_none_or(|t| t.is_empty() || clock(t))
}
impl Rules {
    pub fn valid(&self) -> bool {
        fn of(value: &RuleValue, deep: bool) -> bool {
            match value {
                RuleValue::Many(all) => {
                    !deep && all.len() <= 200 && all.iter().all(|v| of(v, true))
                }
                RuleValue::Number(n) => n.is_finite(),
                _ => true,
            }
        }
        self.any.len() <= 10
            && self.any.iter().all(|group| {
                group.all.len() <= 20
                    && group.all.iter().all(|rule| {
                        !rule.field.is_empty() && rule.value.as_ref().is_none_or(|v| of(v, false))
                    })
            })
    }
}
fn asks(rules: Option<&Rules>, sort: Option<&Vec<Sort>>, quiet: Option<u32>) -> bool {
    rules.is_none_or(Rules::valid)
        && sort.is_none_or(|s| s.len() <= 5 && s.iter().all(|s| !s.field.is_empty()))
        && quiet.is_none_or(|days| (1..=3650).contains(&days))
}
fn patch(fields: Option<&FieldPatch>) -> bool {
    fields.is_none_or(|all| {
        all.len() <= 300
            && all.iter().all(|(key, value)| {
                is_field_key(key)
                    && match value {
                        Some(FieldValue::Number(n)) => n.is_finite(),
                        Some(FieldValue::Many(all)) => all.len() <= 100,
                        _ => true,
                    }
            })
    })
}
fn named(name: Option<&Short<180>>) -> bool {
    name.is_none_or(|n| !n.is_empty())
}
impl ContactListInput {
    pub(crate) fn valid(&self) -> bool {
        asks(self.rules.as_ref(), self.sort.as_ref(), self.quiet_days)
    }
}
impl CompanyListInput {
    pub(crate) fn valid(&self) -> bool {
        asks(self.rules.as_ref(), self.sort.as_ref(), self.quiet_days)
    }
}
impl DealListInput {
    pub(crate) fn valid(&self) -> bool {
        asks(self.rules.as_ref(), self.sort.as_ref(), self.quiet_days)
    }
}
impl ContactSaveInput {
    pub(crate) fn valid(&self) -> bool {
        patch(self.fields.as_ref())
            && apart(self.companies.as_ref(), 20)
            && apart(self.labels.as_ref(), 50)
            && self.emails.as_ref().is_none_or(|e| e.len() <= 20)
    }
}
impl CompanySaveInput {
    pub(crate) fn valid(&self) -> bool {
        named(self.name.as_ref())
            && patch(self.fields.as_ref())
            && self.domains.as_ref().is_none_or(|d| d.len() <= 20)
            && apart(self.labels.as_ref(), 50)
            && self.parent != Some(Some(self.id))
    }
}
impl DealSaveInput {
    pub(crate) fn valid(&self) -> bool {
        named(self.name.as_ref())
            && patch(self.fields.as_ref())
            && self.currency.as_deref().is_none_or(is_currency)
            && apart(self.companies.as_ref(), 50)
            && apart(self.contacts.as_ref(), 50)
            && apart(self.labels.as_ref(), 50)
            && self.probability.flatten().is_none_or(|p| p <= 100)
            && self.position.is_none_or(f64::is_finite)
    }
}
impl CrmSaveInput {
    pub(crate) fn valid(&self) -> bool {
        one_of(&[
            self.view.is_some(),
            self.field.is_some(),
            self.pipeline.is_some(),
            self.settings.is_some(),
        ]) && self.view.as_ref().is_none_or(|v| {
            named(v.name.as_ref())
                && asks(
                    v.rules.as_ref().and_then(|r| r.as_ref()),
                    v.sort.as_ref().and_then(|s| s.as_ref()),
                    None,
                )
                && v.columns.iter().flatten().all(|c| c.len() <= 50)
                && v.position.is_none_or(f64::is_finite)
        }) && self.field.as_ref().is_none_or(|f| {
            named(f.name.as_ref())
                && f.key.as_deref().is_none_or(is_field_key)
                && f.options.iter().flatten().all(|all| {
                    all.len() <= 200 && all.iter().all(|o| !o.key.is_empty() && !o.name.is_empty())
                })
                && f.position.is_none_or(f64::is_finite)
        }) && self.pipeline.as_ref().is_none_or(PipelineEdit::valid)
            && self
                .settings
                .as_ref()
                .is_none_or(|s| s.currency.as_deref().is_none_or(is_currency))
    }
}
impl PipelineEdit {
    fn valid(&self) -> bool {
        named(self.name.as_ref())
            && self.position.is_none_or(f64::is_finite)
            && self.goals.as_ref().is_none_or(|all| {
                all.len() <= 200
                    && all
                        .iter()
                        .all(|g| g.money.cents >= 0 && is_currency(&g.money.currency))
            })
            && self.stages.as_ref().is_none_or(|all| {
                let kinds = |kind| all.iter().filter(|s| s.kind == kind).count();
                let ids: Vec<Id> = all.iter().map(|s| s.id).collect();
                (3..=30).contains(&all.len())
                    && apart(Some(&ids), 30)
                    && kinds(StageKind::Won) == 1
                    && kinds(StageKind::Lost) >= 1
                    && kinds(StageKind::Open) >= 1
                    && all.iter().all(|s| {
                        !s.name.is_empty()
                            && s.probability <= 100
                            && s.needs.as_ref().is_none_or(|n| n.len() <= 20)
                            && s.on_enter.as_ref().is_none_or(|n| n.len() <= 10)
                    })
            })
    }
}
impl NoteListInput {
    pub(crate) fn valid(&self) -> bool {
        one_of(&[
            self.id.is_some(),
            self.contact.is_some(),
            self.company.is_some(),
            self.deal.is_some(),
        ]) && !matches!((self.from, self.to), (Some(a), Some(b)) if b < a)
    }
}
impl NoteSaveInput {
    pub(crate) fn valid(&self) -> bool {
        let one = |a: &String| !a.trim().is_empty() && a.chars().count() <= 180;
        self.text.as_ref().is_none_or(|t| !t.trim().is_empty())
            && self
                .attendees
                .iter()
                .flatten()
                .all(|all| all.len() <= 50 && all.iter().all(one))
            && self.about.as_ref().is_none_or(About::valid)
            && self.minutes.flatten().is_none_or(|m| m <= 10_000)
            && self.to.iter().flatten().all(|to| to.len() <= 100)
    }
}
