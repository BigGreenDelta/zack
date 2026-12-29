//! Own fields, pipelines and what holds for all customers of a team. Everybody sees it, and only
//! admins change it.
//!
//! A field and a stage are changed in a dialog and saved as a whole. Order, names and goals change
//! where they stand.
use super::crm::{Field, SetUp};
use super::*;
use crate::sync::No;
use rune::KeyEvent;
use zack_proto::{
    DealStage, FieldOption, FieldType, FieldValue, Goal, Money, Short, StageAction, StageKind,
    crm_fields::{self, Holds, Known, Points},
    is_field_key,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Fields,
    Pipelines,
    General,
}
#[derive(Clone, Debug)]
pub enum Do {
    Show(Tab),
    /// The kind of record whose fields are shown.
    Of(CrmKind),
    /// Shows or hides the fields that every team has.
    Builtin,
    /// The dialog of a field, a new one without an ID.
    Field(Option<String>),
    TypeMenu,
    Type(FieldType),
    Required,
    AddOption,
    DropOption(usize),
    MoveOption(usize, isize),
    SaveField,
    /// Switches a field off, or on again. Its values stay.
    OffField(String, bool),

    Pipeline(String),
    NewPipeline,
    /// Puts a pipeline away, or takes it back.
    OffPipeline(String, bool),
    PipelineMenu,
    /// The dialog of a stage, a new one without an ID.
    Stage(Option<Id>),
    Kind(StageKind),
    NeedMenu,
    Need(String),
    ActionMenu,
    AddAction(Doing),
    DropAction(usize),
    /// What a press on a part of an action chooses from.
    PartMenu(usize, Part),
    Part(usize, Value),
    SaveStage,
    /// Takes the stage of the dialog out, and asks first where its deals go.
    DropStage,
    To(Id),
    MoveDeals,

    /// Moves a field or a stage by one place.
    Step(isize),
    /// Drops what is dragged at the place of this one.
    Drop(String, String),

    CurrencyMenu,
    Currency(String),
    ByMail,
}
/// The dialogs of this module. What stands in them is in [`Local`].
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    Field,
    Stage,
    /// Where the deals of a stage go that is taken out.
    Deals,
}
/// What can happen when a deal comes to a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Task,
    Tell,
    Set,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Who does the task or hears about it.
    Who,
    Kind,
    Field,
    Value,
}

#[derive(Clone, Debug, Default)]
pub struct FieldForm {
    pub id: String,
    pub new: bool,
    pub of: Option<CrmKind>,
    pub key: String,
    pub name: TextEdit,
    pub kind: Option<FieldType>,
    /// The key of each option, empty for a new one, and its name.
    pub options: Vec<(String, TextEdit)>,
    pub group: TextEdit,
    pub required: bool,
    pub off: bool,
    /// Records have values in it, so only a type fits that reads them too.
    pub used: bool,
    pub wrong: Option<String>,
}
#[derive(Clone, Debug, Default)]
pub struct StageForm {
    pub id: Id,
    pub new: bool,
    pub name: TextEdit,
    pub kind: Option<StageKind>,
    pub percent: TextEdit,
    pub days: TextEdit,
    pub needs: Vec<String>,
    pub actions: Vec<ActionForm>,
    /// How many deals stand in it, open and closed.
    pub deals: usize,
    /// Where they go when it is taken out.
    pub to: Option<Id>,
    pub wrong: Option<String>,
}
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // a stage has a handful of these
pub enum ActionForm {
    Task {
        title: TextEdit,
        days: TextEdit,
        to: Option<Id>,
        task: TaskKind,
    },
    Tell(Option<Id>),
    Set {
        field: String,
        /// Of a choice, a yes or no, or a person.
        value: Option<FieldValue>,
        /// Of everything that is typed.
        text: TextEdit,
    },
}

/// The pipeline, its name and the goals, as they were filled in.
type Filled = (String, String, Vec<(Id, String)>);

/// What this module remembers.
#[derive(Default)]
pub struct Local {
    pub tab: Tab,
    pub of: Option<CrmKind>,
    pub builtin: bool,
    pub pipeline: Option<String>,
    /// The key of the row under the cursor.
    pub cur: String,
    /// What is dragged, and the row it would land on.
    pub aim: Option<String>,
    pub field: FieldForm,
    pub stage: StageForm,
    /// The name of the pipeline, and what everybody wants to win with it in a month.
    pub name: TextEdit,
    pub goals: Vec<(Id, TextEdit)>,
    /// What those fields were filled with, so that only a change is saved.
    filled: Option<Filled>,
    /// Stands in for a field that is gone while somebody types in it.
    spare: TextEdit,
}
impl Local {
    pub fn of(&self) -> CrmKind {
        self.of.unwrap_or(CrmKind::Contact)
    }
    pub fn option(&mut self, n: usize) -> &mut TextEdit {
        match n < self.field.options.len() {
            true => &mut self.field.options[n].1,
            false => &mut self.spare,
        }
    }
    pub fn goal(&mut self, person: Id) -> &mut TextEdit {
        match self.goals.iter().position(|g| g.0 == person) {
            Some(n) => &mut self.goals[n].1,
            None => &mut self.spare,
        }
    }
    /// The text of an action, or how many days later its task is due.
    pub fn action(&mut self, n: usize, days_: bool) -> &mut TextEdit {
        match self.stage.actions.get_mut(n) {
            Some(ActionForm::Task { days, .. }) if days_ => days,
            Some(ActionForm::Task { title, .. }) => title,
            Some(ActionForm::Set { text, .. }) => text,
            _ => &mut self.spare,
        }
    }
}

/// The words of a field that every team has, by the key of its name.
pub fn word(key: &str) -> &'static str {
    use zack_i18n::{I18N, KEYS, Key};
    match KEYS.contains(&key) {
        true => I18N.text_in(zack_i18n::now(), Key::named(KEYS, key)),
        false => "",
    }
}
pub fn known_name(field: &Known) -> String {
    match field {
        Known::Builtin(b) => word(b.word).into(),
        Known::Own(f) => f.name.clone(),
    }
}
pub fn type_name(of: Holds) -> &'static str {
    match of {
        Holds::Text => t!("crm_day.type_text"),
        Holds::Long => t!("crm_day.type_long"),
        Holds::Number => t!("crm_day.type_number"),
        Holds::Money => t!("crm_rules.amount"),
        Holds::Percent => t!("crm_day.type_percent"),
        Holds::Date => t!("crm_day.type_date"),
        Holds::Moment => t!("crm_day.type_moment"),
        Holds::Yesno => t!("crm_day.type_yesno"),
        Holds::Choice => t!("crm_day.type_choice"),
        Holds::Choices => t!("crm_day.type_choices"),
        Holds::Mail => t!("crm_rules.email"),
        Holds::Phone => t!("crm_rules.phone"),
        Holds::Link => t!("crm_day.type_link"),
        Holds::Texts => t!("crm_day.type_texts"),
        Holds::One(Points::Person) => t!("crm_day.person"),
        Holds::One(_) | Holds::Many(_) => t!("crm_day.type_points"),
    }
}
pub const TYPES: [FieldType; 14] = [
    FieldType::Text,
    FieldType::Long,
    FieldType::Number,
    FieldType::Money,
    FieldType::Percent,
    FieldType::Date,
    FieldType::Moment,
    FieldType::Yesno,
    FieldType::Choice,
    FieldType::Choices,
    FieldType::Mail,
    FieldType::Phone,
    FieldType::Link,
    FieldType::Person,
];
pub fn holds(of: FieldType) -> Holds {
    match of {
        FieldType::Text => Holds::Text,
        FieldType::Long => Holds::Long,
        FieldType::Number => Holds::Number,
        FieldType::Money => Holds::Money,
        FieldType::Percent => Holds::Percent,
        FieldType::Date => Holds::Date,
        FieldType::Moment => Holds::Moment,
        FieldType::Yesno => Holds::Yesno,
        FieldType::Choice => Holds::Choice,
        FieldType::Choices => Holds::Choices,
        FieldType::Mail => Holds::Mail,
        FieldType::Phone => Holds::Phone,
        FieldType::Link => Holds::Link,
        FieldType::Person => Holds::One(Points::Person),
    }
}
fn choice(of: Option<FieldType>) -> bool {
    matches!(of, Some(FieldType::Choice | FieldType::Choices))
}
/// The server keeps values only where the new type reads them as well.
fn alike(from: FieldType, to: FieldType) -> bool {
    use FieldType::*;
    from == to
        || matches!(to, Text | Long) && matches!(from, Text | Long | Mail | Phone | Link)
        || matches!((from, to), (Number, Percent) | (Percent | Money, Number))
}
/// A key out of a name: "Vertrag bis" is `vertrag_bis`. Never one of those that are taken.
fn key_for(name: &str, taken: &[&str]) -> String {
    let mut key = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'ä' => key.push_str("ae"),
            'ö' => key.push_str("oe"),
            'ü' => key.push_str("ue"),
            'ß' => key.push_str("ss"),
            c if c.is_ascii_alphanumeric() => key.push(c),
            _ if key.ends_with('_') => {}
            _ => key.push('_'),
        }
    }
    let key = key.trim_matches('_');
    let mut key: String = key.chars().take(60).collect();
    if !is_field_key(&key) {
        key = format!("f_{key}");
    }
    let key = key.trim_end_matches('_').to_string();
    let free = |k: &str| !taken.contains(&k);
    if free(&key) {
        return key;
    }
    let next = (2..).map(|n| format!("{key}_{n}"));
    next.into_iter().find(|k| free(k)).unwrap_or(key)
}
/// "25.000", "25000", "25,000.50" in cents.
pub fn cents(text: &str) -> Option<i64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (whole, part) = match text.rfind([',', '.']) {
        // Two digits behind the last sign are cents, three are thousands.
        Some(n) if text.len() - n - 1 <= 2 => (&text[..n], &text[n + 1..]),
        _ => (&*text, ""),
    };
    let whole = whole.replace([',', '.'], "");
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(&whole) || !digits(part) || whole.len() > 12 {
        return None;
    }
    let part: i64 = format!("{part:0<2}").parse().ok()?;
    Some(whole.parse::<i64>().ok()? * 100 + part)
}
fn amount(cents: i64) -> String {
    let (group, point) = if zack_i18n::now() == 0 {
        (',', '.')
    } else {
        ('.', ',')
    };
    let digits = (cents / 100).to_string();
    let mut text = String::new();
    for (n, c) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            text.push(group);
        }
        text.push(c);
    }
    match cents % 100 {
        0 => text,
        rest => format!("{text}{point}{rest:02}"),
    }
}

impl State {
    /// Only admins change what holds for everybody.
    pub fn sets_up(&self) -> bool {
        self.db.is_admin()
    }
    /// The pipeline on the page.
    pub fn setup_pipeline(&self) -> Option<&Rec<Pipeline>> {
        let id = self.crm.setup.pipeline.as_ref();
        let found = id.and_then(|id| self.db.pipelines.by_id(id));
        found.or_else(|| self.db.open_pipelines().next())
    }
    /// The fields of a deal that a stage can ask for.
    pub fn stage_needs(&self) -> Vec<(String, String, Holds)> {
        const FIXED: [&str; 5] = ["name", "stage", "pipeline", "currency", "scope"];
        let own: Vec<zack_proto::Field> = self.db.fields.iter().map(|f| f.is.clone()).collect();
        let all = crm_fields::all(CrmKind::Deal, &own);
        let all = all
            .iter()
            .filter(|f| f.edits() && !FIXED.contains(&&*f.name()));
        all.map(|f| (f.name().into_owned(), known_name(f), f.holds()))
            .collect()
    }
    /// Those that it can fill in by itself, as long as a window can ask for the value.
    pub fn stage_sets(&self) -> Vec<(String, String, Holds)> {
        let mut all = self.stage_needs();
        all.retain(|(.., holds)| {
            use Holds::*;
            matches!(
                holds,
                Text | Long | Mail | Phone | Link | Number | Money | Percent | Yesno | Choice
            ) || *holds == One(Points::Person)
        });
        all
    }
    /// What can be chosen for a field of a deal: the value and its name.
    pub fn set_choices(&self, name: &str) -> Vec<(FieldValue, String)> {
        let text = |s: &str| FieldValue::Text(Short::new(s).unwrap_or_default());
        let own: Vec<zack_proto::Field> = self.db.fields.iter().map(|f| f.is.clone()).collect();
        let Some(field) = crm_fields::find(CrmKind::Deal, name, &own) else {
            return vec![];
        };
        match (field.holds(), &field) {
            (Holds::Yesno, _) => vec![
                (FieldValue::Yesno(true), t!("crm_day.yes").into()),
                (FieldValue::Yesno(false), t!("crm_day.no").into()),
            ],
            (Holds::One(Points::Person), _) => self
                .people()
                .map(|w| (text(&self.wire_person(&w.id).to_string()), w.name.clone()))
                .collect(),
            (Holds::Choice, Known::Own(f)) => {
                let all = f.options.iter().flatten();
                all.map(|o| (text(&o.key), o.name.to_string())).collect()
            }
            (Holds::Choice, Known::Builtin(b)) => {
                let all = b.options.iter();
                all.map(|o| (text(o), word(&format!("{}_{o}", b.word)).into()))
                    .collect()
            }
            _ => vec![],
        }
    }
    fn people(&self) -> impl Iterator<Item = &Who> {
        self.db.who.iter().filter(|w| w.human && !w.gone)
    }
    fn wire_person(&self, who: &str) -> Id {
        wire_id(&self.db.lasting_person(who))
    }
    fn deals_in(&self, stage: &Id) -> usize {
        self.db.deals.iter().filter(|d| d.stage == *stage).count()
    }
}

fn open(s: &mut State, sheet: Sheet) {
    s.ov = Some(Overlay::Crm(crm::Sheet::Setup(sheet)));
}
fn to(act: Do) -> Act {
    Act::Crm(CrmAct::Setup(act))
}
fn item(glyph: Glyph, text: &str, on: bool, act: Do) -> MenuItem {
    MenuItem {
        glyph,
        text: text.into(),
        on,
        act: to(act),
    }
}

pub(super) fn act(s: &mut State, act: Do) {
    // Looking around is for everybody.
    match act {
        Do::Show(tab) => {
            commit(s);
            s.crm.setup.tab = tab;
            s.crm.setup.cur.clear();
            return;
        }
        Do::Of(kind) => {
            s.crm.setup.of = Some(kind);
            s.crm.setup.cur.clear();
            return;
        }
        Do::Builtin => {
            s.crm.setup.builtin = !s.crm.setup.builtin;
            return;
        }
        Do::Pipeline(id) => {
            commit(s);
            s.crm.setup.pipeline = Some(id);
            s.crm.setup.cur.clear();
            return fill(s);
        }
        _ if !s.sets_up() => return s.warn(t!("crm_day.only_admins"), ToastAct::None),
        _ => {}
    }
    match act {
        Do::Field(id) => field_form(s, id),
        Do::TypeMenu => {
            let f = &s.crm.setup.field;
            let fits = |t: &FieldType| !f.used || f.kind.is_none_or(|now| alike(now, *t));
            let one = |t: FieldType| {
                let name = type_name(holds(t));
                item(Glyph::None, name, f.kind == Some(t), Do::Type(t))
            };
            let items = TYPES.into_iter().filter(fits).map(one).collect();
            s.menu(About::Nothing, "", "field-type", items);
        }
        Do::Type(kind) => {
            let f = &mut s.crm.setup.field;
            f.kind = Some(kind);
            if choice(f.kind) && f.options.is_empty() {
                f.options = vec![Default::default(), Default::default()];
            }
        }
        Do::Required => s.crm.setup.field.required ^= true,
        Do::AddOption => {
            let all = &mut s.crm.setup.field.options;
            all.push(Default::default());
            s.crm.focus = Some(format!("option-{}", all.len() - 1));
        }
        Do::DropOption(n) => {
            let all = &mut s.crm.setup.field.options;
            if n < all.len() {
                all.remove(n);
            }
        }
        Do::MoveOption(n, by) => {
            let all = &mut s.crm.setup.field.options;
            if let Some(to) = n.checked_add_signed(by).filter(|to| *to < all.len()) {
                all.swap(n, to);
            }
        }
        Do::SaveField => save_field(s),
        Do::OffField(id, off) => off_field(s, &id, off),

        Do::NewPipeline => new_pipeline(s),
        Do::OffPipeline(id, off) => off_pipeline(s, &id, off),
        Do::PipelineMenu => {
            let Some(p) = s.setup_pipeline() else { return };
            let (id, off) = (p.id.clone(), !p.archived);
            let name = match off {
                true => t!("crm_day.put_away"),
                false => t!("crm_day.take_back"),
            };
            let glyph = Glyph::Icon(if off { &icons::ARCHIVE } else { &icons::UNDO });
            let items = vec![item(glyph, name, false, Do::OffPipeline(id, off))];
            s.menu(About::Nothing, "", "pipeline-more", items);
        }
        Do::Stage(id) => stage_form(s, id),
        Do::Kind(kind) => {
            let f = &mut s.crm.setup.stage;
            f.kind = Some(kind);
            if kind == StageKind::Open && f.percent.text.is_empty() {
                f.percent = TextEdit::new("50");
            }
        }
        Do::NeedMenu => {
            let f = &s.crm.setup.stage;
            let all = s.stage_needs().into_iter();
            let one = |(name, words, _): (String, String, Holds)| {
                let on = f.needs.contains(&name);
                item(Glyph::None, &words, on, Do::Need(name))
            };
            let items = all.map(one).collect();
            s.menu(About::Nothing, t!("crm_day.needed"), "stage-need", items);
        }
        Do::Need(name) => {
            let needs = &mut s.crm.setup.stage.needs;
            match needs.iter().position(|n| *n == name) {
                Some(n) => drop(needs.remove(n)),
                None => needs.push(name.clone()),
            }
            // Often there are several, so the menu stays, on the same line.
            let at = s.stage_needs().iter().position(|f| f.0 == name);
            self::act(s, Do::NeedMenu);
            if let (Some(Overlay::Menu(m)), Some(at)) = (&mut s.ov, at) {
                m.sel = at;
            }
        }
        Do::ActionMenu => {
            let items = vec![
                item(
                    Glyph::Icon(&icons::TASK),
                    t!("crm_day.do_task"),
                    false,
                    Do::AddAction(Doing::Task),
                ),
                item(
                    Glyph::Icon(&icons::INBOX),
                    t!("crm_day.do_tell"),
                    false,
                    Do::AddAction(Doing::Tell),
                ),
                item(
                    Glyph::Icon(&icons::PEN),
                    t!("crm_day.do_set"),
                    false,
                    Do::AddAction(Doing::Set),
                ),
            ];
            s.menu(About::Nothing, "", "stage-action", items);
        }
        Do::AddAction(doing) => {
            let new = match doing {
                Doing::Task => ActionForm::Task {
                    title: TextEdit::default(),
                    days: TextEdit::new("1"),
                    to: None,
                    task: TaskKind::Todo,
                },
                Doing::Tell => ActionForm::Tell(s.me_id()),
                Doing::Set => ActionForm::Set {
                    field: String::new(),
                    value: None,
                    text: TextEdit::default(),
                },
            };
            let all = &mut s.crm.setup.stage.actions;
            all.push(new);
            if doing == Doing::Task {
                s.crm.focus = Some(format!("action-{}", all.len() - 1));
            }
        }
        Do::DropAction(n) => {
            let all = &mut s.crm.setup.stage.actions;
            if n < all.len() {
                all.remove(n);
            }
        }
        Do::PartMenu(n, part) => part_menu(s, n, part),
        Do::Part(n, value) => put_part(s, n, &value),
        Do::SaveStage => save_stage(s),
        Do::DropStage => drop_stage(s),
        Do::To(id) => s.crm.setup.stage.to = Some(id),
        Do::MoveDeals => {
            if s.crm.setup.stage.to.is_some() {
                without_stage(s);
            }
        }
        Do::Step(by) => step(s, by),
        Do::Drop(from, on) => {
            s.crm.setup.aim = None;
            put(s, &from, &on);
        }

        Do::CurrencyMenu => {
            let now = s.db.currency().to_string();
            let mut all: Vec<&str> = CURRENCIES.into();
            if !all.contains(&&*now) {
                all.push(&now);
            }
            let one = |c: &str| item(Glyph::None, c, c == now, Do::Currency(c.into()));
            let items = all.into_iter().map(one).collect();
            s.menu(
                About::Nothing,
                t!("crm_rules.currency"),
                "setup-currency",
                items,
            );
        }
        Do::Currency(currency) => {
            let msg = t!("crm_day.currency_is", currency = currency);
            save_settings(s, msg, json!({ "currency": currency }));
        }
        Do::ByMail => {
            let on = !by_mail(s);
            let msg = match on {
                true => t!("crm_day.by_mail_on"),
                false => t!("crm_day.by_mail_off"),
            };
            save_settings(s, msg.into(), json!({ "company_by_mail": on }));
        }
        Do::Show(_) | Do::Of(_) | Do::Builtin | Do::Pipeline(_) => {}
    }
}
/// Those that the servers of most teams see. Any other one stays what it is.
const CURRENCIES: [&str; 12] = [
    "EUR", "USD", "GBP", "CHF", "SEK", "NOK", "DKK", "PLN", "CZK", "CAD", "AUD", "NZD",
];
/// A new contact goes to the company with its mail address by itself.
pub fn by_mail(s: &State) -> bool {
    s.db.crm_settings.first().is_none_or(|c| c.company_by_mail)
}
fn save_settings(s: &mut State, msg: String, patch: Value) {
    let Some(id) = s.db.crm_settings.first().map(|c| c.id.clone()) else {
        return s.warn(t!("crm_day.not_there_yet"), ToastAct::None);
    };
    s.save_setup(msg, SetUp::Settings, &id, patch);
}

// ── Fields ─────────────────────────────────────────────────────────────────

fn field_form(s: &mut State, id: Option<String>) {
    let x = &s.crm.setup;
    let old = id.as_ref().and_then(|id| s.db.fields.by_id(id));
    let form = match old {
        Some(f) => FieldForm {
            id: f.id.clone(),
            new: false,
            of: Some(f.of),
            key: f.key.clone(),
            name: TextEdit::new(&*f.name),
            kind: Some(f.r#type),
            options: f
                .options
                .iter()
                .flatten()
                .map(|o| (o.key.to_string(), TextEdit::new(&*o.name)))
                .collect(),
            group: TextEdit::new(f.group.clone().unwrap_or_default()),
            required: f.required == Some(true),
            off: f.archived,
            used: match f.of {
                CrmKind::Contact => s.db.contacts.iter().any(|c| c.fields.contains_key(&f.key)),
                kind => {
                    let has =
                        |all: Option<&FieldValues>| all.is_some_and(|all| all.contains_key(&f.key));
                    match kind {
                        CrmKind::Company => s.db.companies.iter().any(|c| has(c.fields.as_ref())),
                        _ => s.db.deals.iter().any(|d| has(d.fields.as_ref())),
                    }
                }
            },
            wrong: None,
        },
        None => FieldForm {
            id: uuid::Uuid::new_v4().to_string(),
            new: true,
            of: Some(x.of()),
            kind: Some(FieldType::Text),
            ..FieldForm::default()
        },
    };
    s.crm.setup.field = form;
    s.crm.focus = Some("field-name".into());
    open(s, Sheet::Field);
}
fn save_field(s: &mut State) {
    let f = &s.crm.setup.field;
    let (of, name) = (
        f.of.unwrap_or(CrmKind::Contact),
        f.name.text.trim().to_string(),
    );
    let Some(kind) = f.kind else { return };
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let others = || s.db.fields.iter().filter(|x| x.of == of && x.id != f.id);
    let mut keys: Vec<String> = vec![];
    let mut options = vec![];
    if choice(f.kind) {
        for (key, name) in &f.options {
            let name = name.text.trim();
            if name.is_empty() {
                continue;
            }
            let taken: Vec<&str> = keys.iter().map(|k| &**k).collect();
            let old = f.options.iter().map(|o| &*o.0).filter(|k| !k.is_empty());
            let taken: Vec<&str> = taken.into_iter().chain(old).collect();
            let key = match key.is_empty() {
                true => key_for(name, &taken),
                false => key.clone(),
            };
            options.push(json!(FieldOption {
                key: Short::new(&key).unwrap_or_default(),
                name: Short::new(name).unwrap_or_default(),
            }));
            keys.push(key);
        }
    }
    let wrong = if name.is_empty() {
        Some(t!("crm_day.needs_a_name"))
    } else if others().any(|x| !x.archived && same(&x.name, &name)) {
        Some(t!("crm_day.name_is_taken"))
    } else if choice(f.kind) && options.is_empty() {
        Some(t!("crm_day.needs_an_option"))
    } else {
        None
    };
    if let Some(wrong) = wrong {
        s.crm.setup.field.wrong = Some(wrong.into());
        return;
    }
    let group = f.group.text.trim();
    let mut patch = json!({"name": name, "type": kind, "required": f.required,
        "group": (!group.is_empty()).then_some(group)});
    if choice(f.kind) {
        patch["options"] = json!(options);
    }
    let (id, new) = (f.id.clone(), f.new);
    if new {
        let taken: Vec<&str> = others().map(|x| &*x.key).collect();
        let last = others().map(|x| x.position).fold(0.0, f64::max);
        patch["of"] = json!(of);
        patch["key"] = json!(key_for(&name, &taken));
        patch["position"] = json!(last + 1000.0);
    }
    let msg = match new {
        true => t!("crm_day.field_added", name = name),
        false => t!("crm_day.saved", name = name),
    };
    s.ov = None;
    s.crm.setup.cur = format!("field-{id}");
    s.save_setup(msg, SetUp::Field, &id, patch);
}
fn off_field(s: &mut State, id: &str, off: bool) {
    let Some(f) = s.db.fields.by_id(id) else {
        return;
    };
    let need = format!("fields.{}", f.key);
    let asks = |x: &&DealStage| x.needs.iter().flatten().any(|n| **n == *need);
    let stage = s.db.pipelines.iter().flat_map(|p| &p.stages).find(asks);
    let name = f.name.clone();
    if let Some(stage) = stage.filter(|_| off && f.of == CrmKind::Deal) {
        let why = t!("crm_day.stage_needs_it", stage = &*stage.name, name = name);
        s.crm.setup.field.wrong = Some(why.clone());
        if s.ov.is_none() {
            s.warn(why, ToastAct::None);
        }
        return;
    }
    let msg = match off {
        true => t!("crm_day.field_off", name = name),
        false => t!("crm_day.field_on", name = name),
    };
    s.ov = None;
    s.save_setup(msg, SetUp::Field, id, json!({ "archived": off }));
}

// ── Pipelines ──────────────────────────────────────────────────────────────

/// Shows the name and the goals of the pipeline on the page.
fn fill(s: &mut State) {
    let Some(p) = s.setup_pipeline() else {
        s.crm.setup.filled = None;
        return;
    };
    let currency = s.db.currency();
    let of = |person: Id| {
        let mut all = p.goals.iter().flatten();
        let goal = all.find(|g| g.person == person && g.money.currency == currency);
        goal.map_or(String::new(), |g| amount(g.money.cents))
    };
    // Whoever left and still has a goal stays in the list until somebody takes it away.
    let mut people: Vec<Id> = s.people().map(|w| s.wire_person(&w.id)).collect();
    for g in p.goals.iter().flatten() {
        if !people.contains(&g.person) {
            people.push(g.person);
        }
    }
    let goals: Vec<(Id, String)> = people.into_iter().map(|id| (id, of(id))).collect();
    let filled = (p.id.clone(), p.name.clone(), goals);
    let x = &mut s.crm.setup;
    if x.filled.as_ref() == Some(&filled) {
        return;
    }
    // A field that somebody types in keeps its words.
    let was = x.filled.take().filter(|w| w.0 == filled.0);
    let begun = was.as_ref().is_some_and(|w| x.name.text != w.1);
    if !begun {
        x.name = TextEdit::new(&*filled.1);
    }
    let old = std::mem::take(&mut x.goals);
    x.goals = filled
        .2
        .iter()
        .map(|(id, text)| {
            let had = was.as_ref().and_then(|w| w.2.iter().find(|g| g.0 == *id));
            let typed = old.iter().find(|g| g.0 == *id);
            match (typed, had) {
                (Some((_, edit)), Some((_, had))) if edit.text != *had || edit.text == *text => {
                    (*id, edit.clone())
                }
                _ => (*id, TextEdit::new(&**text)),
            }
        })
        .collect();
    x.filled = Some(filled);
}
fn save_pipeline(s: &mut State, msg: String, id: &str, patch: Value) {
    s.save_setup(msg, SetUp::Pipeline, id, patch);
    fill(s);
}
fn new_pipeline(s: &mut State) {
    commit(s);
    let stage = |name: &str, kind: StageKind, probability: u8| json!({"id": uuid::Uuid::new_v4(), "name": name, "kind": kind, "probability": probability});
    // The same stages as the one on the page, without what happens there.
    let stages: Vec<Value> = match s.setup_pipeline() {
        Some(p) => {
            let all = p.stages.iter();
            all.map(|x| stage(&x.name, x.kind, x.probability)).collect()
        }
        None => vec![
            stage(t!("crm_rules.state_open"), StageKind::Open, 50),
            stage(t!("crm_rules.state_won"), StageKind::Won, 100),
            stage(t!("crm_rules.state_lost"), StageKind::Lost, 0),
        ],
    };
    let taken = |name: &str| s.db.pipelines.iter().any(|p| p.name == name);
    let base = t!("crm_day.new_pipeline");
    let mut names = std::iter::once(base.to_string()).chain((2..).map(|n| format!("{base} {n}")));
    let name = names.find(|n| !taken(n)).unwrap_or_default();
    let last =
        s.db.pipelines
            .iter()
            .map(|p| p.position)
            .fold(0.0, f64::max);
    let id = uuid::Uuid::new_v4().to_string();
    let patch = json!({"name": name, "stages": stages, "position": last + 1000.0});
    s.crm.setup.pipeline = Some(id.clone());
    s.crm.focus = Some("pipeline-name".into());
    save_pipeline(s, t!("crm_day.pipeline_added").into(), &id, patch);
}
fn off_pipeline(s: &mut State, id: &str, off: bool) {
    let Some(p) = s.db.pipelines.by_id(id) else {
        return;
    };
    let open = |d: &&Arc<Rec<zack_proto::Deal>>| {
        let stage = s.db.deal_stage(d);
        d.pipeline == p.is.id && stage.is_some_and(|x| x.kind == StageKind::Open)
    };
    if off && !s.db.open_pipelines().any(|x| x.id != p.id) {
        return s.warn(t!("crm_day.only_pipeline"), ToastAct::None);
    }
    let count = s.db.deals.iter().filter(open).count();
    if off && count > 0 {
        return s.warn(tn!("crm_day.pipeline_has_deals", count), ToastAct::None);
    }
    let msg = match off {
        true => t!("crm_day.was_put_away", name = p.name),
        false => t!("crm_day.was_taken_back", name = p.name),
    };
    if off {
        s.crm.setup.pipeline = None;
    }
    save_pipeline(s, msg, id, json!({ "archived": off }));
}

fn stage_form(s: &mut State, id: Option<Id>) {
    let Some(p) = s.setup_pipeline() else { return };
    let text = |n: Option<u32>| TextEdit::new(n.map_or(String::new(), |n| n.to_string()));
    let old = p.stages.iter().find(|x| Some(x.id) == id);
    let form = match old {
        Some(x) => StageForm {
            id: x.id,
            new: false,
            name: TextEdit::new(&*x.name),
            kind: Some(x.kind),
            percent: text(Some(x.probability.into())),
            days: text(x.stale_days),
            needs: x.needs.iter().flatten().map(|n| n.to_string()).collect(),
            actions: x
                .on_enter
                .iter()
                .flatten()
                .map(|a| read_action(s, a))
                .collect(),
            deals: s.deals_in(&x.id),
            to: None,
            wrong: None,
        },
        None => StageForm {
            id: uuid::Uuid::new_v4(),
            new: true,
            kind: Some(StageKind::Open),
            percent: TextEdit::new("50"),
            ..StageForm::default()
        },
    };
    s.crm.setup.stage = form;
    s.crm.focus = Some("stage-name".into());
    open(s, Sheet::Stage);
}
fn read_action(s: &State, action: &StageAction) -> ActionForm {
    match action {
        StageAction::Task {
            title,
            days,
            to,
            task,
        } => ActionForm::Task {
            title: TextEdit::new(&**title),
            days: TextEdit::new(days.to_string()),
            to: *to,
            task: task.unwrap_or(TaskKind::Todo),
        },
        StageAction::Tell { who } => ActionForm::Tell(Some(*who)),
        StageAction::Set { field, value } => {
            let holds = s.stage_sets().into_iter().find(|f| *f.0 == **field);
            let money = holds.is_some_and(|f| f.2 == Holds::Money);
            let text = match value {
                FieldValue::Number(n) if money => amount(*n as i64),
                FieldValue::Number(n) => n.to_string(),
                FieldValue::Text(t) => t.to_string(),
                _ => String::new(),
            };
            ActionForm::Set {
                field: field.to_string(),
                value: Some(value.clone()),
                text: TextEdit::new(text),
            }
        }
    }
}
/// The action as the server takes it, or what is missing in it.
fn write_action(s: &State, action: &ActionForm) -> Result<StageAction, String> {
    let whole = |edit: &TextEdit| edit.text.trim().parse::<u32>().ok();
    match action {
        ActionForm::Task {
            title,
            days,
            to,
            task,
        } => {
            let title = Short::new(title.text.trim()).filter(|t| !t.is_empty());
            Ok(StageAction::Task {
                title: title.ok_or(t!("crm_day.task_needs_title"))?,
                days: whole(days)
                    .filter(|n| *n <= 3650)
                    .ok_or(t!("crm_day.days_are_whole"))?,
                to: *to,
                task: Some(*task),
            })
        }
        ActionForm::Tell(who) => Ok(StageAction::Tell {
            who: who.ok_or(t!("crm_day.choose_who"))?,
        }),
        ActionForm::Set { field, value, text } => {
            let (name, words, holds) = s
                .stage_sets()
                .into_iter()
                .find(|f| f.0 == *field)
                .ok_or(t!("crm_day.choose_a_field"))?;
            let typed = text.text.trim();
            let number = || typed.replace(',', ".").parse::<f64>().ok();
            let value = match holds {
                Holds::Yesno | Holds::Choice | Holds::One(_) => value.clone(),
                Holds::Money => cents(typed).map(|c| FieldValue::Number(c as f64)),
                Holds::Number | Holds::Percent => number().map(FieldValue::Number),
                _ => Short::new(typed)
                    .filter(|t| !t.is_empty())
                    .map(FieldValue::Text),
            };
            Ok(StageAction::Set {
                field: Short::new(&name).unwrap_or_default(),
                value: value.ok_or_else(|| t!("crm_day.value_missing", name = words))?,
            })
        }
    }
}
fn part_menu(s: &mut State, n: usize, part: Part) {
    let Some(action) = s.crm.setup.stage.actions.get(n) else {
        return;
    };
    let pick = |value: Value| Do::Part(n, value);
    let mut items = vec![];
    match (part, action) {
        (Part::Who, ActionForm::Task { to: now, .. } | ActionForm::Tell(now)) => {
            if matches!(action, ActionForm::Task { .. }) {
                let glyph = Glyph::Icon(&icons::DEAL);
                let name = t!("crm_day.owner_of_deal");
                items.push(item(glyph, name, now.is_none(), pick(Value::Null)));
            }
            for w in s.people() {
                let id = s.wire_person(&w.id);
                let glyph = Glyph::Badge(w.id.clone());
                items.push(item(glyph, &w.name, *now == Some(id), pick(json!(id))));
            }
        }
        (Part::Kind, ActionForm::Task { task, .. }) => {
            for kind in [TaskKind::Call, TaskKind::Email, TaskKind::Todo] {
                let glyph = Glyph::Icon(crm_tasks::kind_icon(kind));
                let name = crm_tasks::kind_name(kind);
                items.push(item(glyph, name, *task == kind, pick(json!(kind))));
            }
        }
        (Part::Field, ActionForm::Set { field, .. }) => {
            for (name, words, _) in s.stage_sets() {
                let on = name == *field;
                items.push(item(
                    Glyph::None,
                    &words,
                    on,
                    pick(json!({ "field": name })),
                ));
            }
        }
        (Part::Value, ActionForm::Set { field, value, .. }) => {
            for (choice, words) in s.set_choices(field) {
                let on = value.as_ref() == Some(&choice);
                items.push(item(
                    Glyph::None,
                    &words,
                    on,
                    pick(json!({ "value": choice })),
                ));
            }
        }
        _ => {}
    }
    if !items.is_empty() {
        s.menu(About::Nothing, "", &format!("part-{n}-{part:?}"), items);
    }
}
fn put_part(s: &mut State, n: usize, new: &Value) {
    let Some(action) = s.crm.setup.stage.actions.get_mut(n) else {
        return;
    };
    let read = |v: &Value| serde_json::from_value(v.clone()).ok();
    match action {
        ActionForm::Tell(who) => *who = read(new),
        ActionForm::Task { to, task, .. } => match serde_json::from_value(new.clone()) {
            Ok(kind) => *task = kind,
            Err(_) => *to = serde_json::from_value(new.clone()).ok(),
        },
        ActionForm::Set { field, value, text } => {
            if let Some(name) = new["field"].as_str() {
                (*field, *value, *text) = (name.into(), None, TextEdit::default());
                s.crm.focus = Some(format!("action-{n}"));
            } else {
                *value = serde_json::from_value(new["value"].clone()).ok();
            }
        }
    }
}
fn save_stage(s: &mut State) {
    let Some(p) = s.setup_pipeline() else { return };
    let (pipeline, mut stages) = (p.id.clone(), p.stages.clone());
    let f = &s.crm.setup.stage;
    let kind = f.kind.unwrap_or(StageKind::Open);
    let name = f.name.text.trim().to_string();
    let (percent, days) = (f.percent.text.trim(), f.days.text.trim());
    let made = || -> Result<DealStage, String> {
        let same = |x: &DealStage| x.id != f.id && x.name.to_lowercase() == name.to_lowercase();
        let short = Short::new(&name).filter(|n| !n.is_empty());
        let short = short.ok_or(t!("crm_day.needs_a_name"))?;
        if stages.iter().any(same) {
            return Err(t!("crm_day.name_is_taken").into());
        }
        let probability = match kind {
            StageKind::Won => 100,
            StageKind::Lost => 0,
            StageKind::Open => {
                let percent = percent.trim_end_matches('%').trim().parse::<u8>().ok();
                let percent = percent.filter(|p| *p <= 100);
                percent.ok_or(t!("crm_day.percent_range"))?
            }
        };
        let stale_days = match days {
            "" => None,
            _ if kind != StageKind::Open => None,
            text => {
                let days = text.parse::<u32>().ok().filter(|d| (1..=3650).contains(d));
                Some(days.ok_or(t!("crm_day.stale_range"))?)
            }
        };
        let actions: Result<Vec<_>, _> = f.actions.iter().map(|a| write_action(s, a)).collect();
        let actions = actions?;
        let needs: Vec<Short<80>> = f.needs.iter().filter_map(|n| Short::new(n)).collect();
        Ok(DealStage {
            id: f.id,
            name: short,
            kind,
            probability,
            stale_days,
            needs: (!needs.is_empty()).then_some(needs),
            on_enter: (!actions.is_empty()).then_some(actions),
        })
    };
    let stage = match made() {
        Ok(stage) => stage,
        Err(wrong) => {
            s.crm.setup.stage.wrong = Some(wrong);
            return;
        }
    };
    let msg = match f.new {
        true => t!("crm_day.stage_added", name = name),
        false => t!("crm_day.saved", name = name),
    };
    match stages.iter().position(|x| x.id == stage.id) {
        Some(n) => stages[n] = stage,
        // A new one stands before those where a deal ends, a lost one at the very end.
        None => {
            let end = stages.iter().position(|x| x.kind != StageKind::Open);
            let at = end.filter(|_| stage.kind == StageKind::Open);
            let at = at.unwrap_or(stages.len());
            stages.insert(at, stage);
        }
    }
    s.ov = None;
    save_pipeline(s, msg, &pipeline, json!({ "stages": stages }));
}
/// Why this stage has to stay, whoever asks.
pub fn stage_stays(s: &State) -> Option<&'static str> {
    let f = &s.crm.setup.stage;
    let all = &s.setup_pipeline()?.stages;
    let kind = all.iter().find(|x| x.id == f.id)?.kind;
    let alone = all.iter().filter(|x| x.kind == kind).count() < 2;
    match kind {
        _ if !alone => None,
        StageKind::Open => Some(t!("crm_day.last_open_stays")),
        StageKind::Won => Some(t!("crm_day.won_stays")),
        StageKind::Lost => Some(t!("crm_day.last_lost_stays")),
    }
}
fn drop_stage(s: &mut State) {
    if let Some(why) = stage_stays(s) {
        s.crm.setup.stage.wrong = Some(why.into());
        return;
    }
    if s.crm.setup.stage.deals == 0 {
        return without_stage(s);
    }
    // The one before it is the usual answer.
    s.crm.setup.stage.to = stage_homes(s).first().map(|x| x.0);
    open(s, Sheet::Deals);
}
/// The stages that take the deals of the one that goes: of the same kind, the nearest first.
pub fn stage_homes(s: &State) -> Vec<(Id, String)> {
    let f = &s.crm.setup.stage;
    let Some(p) = s.setup_pipeline() else {
        return vec![];
    };
    let Some(at) = p.stages.iter().position(|x| x.id == f.id) else {
        return vec![];
    };
    let kind = p.stages[at].kind;
    let all = p.stages.iter().enumerate();
    let mut all: Vec<_> = all.filter(|(n, x)| *n != at && x.kind == kind).collect();
    all.sort_by_key(|(n, _)| (n.abs_diff(at), *n));
    all.into_iter()
        .map(|(_, x)| (x.id, x.name.to_string()))
        .collect()
}
fn without_stage(s: &mut State) {
    let Some(p) = s.setup_pipeline() else { return };
    let (id, gone, home) = (p.id.clone(), s.crm.setup.stage.id, s.crm.setup.stage.to);
    let mut stages = p.stages.clone();
    let name = stages
        .iter()
        .find(|x| x.id == gone)
        .map(|x| x.name.to_string());
    stages.retain(|x| x.id != gone);
    let msg = t!("crm_day.stage_gone", name = name.unwrap_or_default());
    s.ov = None;
    let mut patch = json!({ "stages": stages });
    if let Some(home) = home {
        patch["moved"] = json!({ gone.to_string(): home });
    }
    crm_tasks::together(s, msg, |s| {
        // The server moves the deals with the same save. Until it answers they stand there as well.
        if let Some(home) = home {
            s.change("", |db| {
                for d in db.deals.iter_mut().filter(|d| d.stage == gone) {
                    Arc::make_mut(d).is.stage = home;
                }
            });
        }
        save_pipeline(s, String::new(), &id, patch);
    });
}

// ── Order ──────────────────────────────────────────────────────────────────

/// The rows that can be moved, in their order.
pub fn order(s: &State) -> Vec<String> {
    let x = &s.crm.setup;
    match x.tab {
        Tab::Fields => own_fields(s)
            .filter(|f| !f.archived)
            .map(|f| format!("field-{}", f.id))
            .collect(),
        Tab::Pipelines => {
            let all = s.setup_pipeline().map(|p| p.stages.iter());
            let all = all.into_iter().flatten();
            all.map(|x| format!("stage-{}", x.id)).collect()
        }
        Tab::General => vec![],
    }
}
/// The own fields of the kind on the page, in their order, those that are switched off too.
pub fn own_fields(s: &State) -> impl Iterator<Item = &Rec<zack_proto::Field>> {
    let of = s.crm.setup.of();
    let mut all: Vec<_> = s.db.fields.iter().filter(|f| f.of == of).collect();
    all.sort_by(|a, b| a.position.total_cmp(&b.position));
    all.into_iter()
}
/// Puts one row where another one stands.
fn put(s: &mut State, from: &str, on: &str) {
    let mut all = order(s);
    let place = |key: &str| all.iter().position(|k| k == key);
    let (Some(a), Some(b)) = (place(from), place(on)) else {
        return;
    };
    if a == b {
        return;
    }
    let key = all.remove(a);
    all.insert(b, key);
    s.crm.setup.cur = from.into();
    if let Some(id) = from.strip_prefix("field-") {
        let at = |n: usize| {
            let id = all.get(n)?.strip_prefix("field-")?;
            Some(s.db.fields.by_id(id)?.position)
        };
        let (before, after) = (b.checked_sub(1).and_then(&at), at(b + 1));
        let position = match (before, after) {
            (Some(x), Some(y)) => (x + y) / 2.0,
            (Some(x), None) => x + 1000.0,
            (None, Some(y)) => y - 1000.0,
            (None, None) => return,
        };
        let id = id.to_string();
        let msg = t!("crm_day.order_changed");
        return s.save_setup(msg, SetUp::Field, &id, json!({ "position": position }));
    }
    let Some(p) = s.setup_pipeline() else { return };
    let (id, mut stages) = (p.id.clone(), p.stages.clone());
    stages.sort_by_key(|x| {
        let key = format!("stage-{}", x.id);
        all.iter().position(|k| *k == key)
    });
    save_pipeline(
        s,
        t!("crm_day.order_changed").into(),
        &id,
        json!({ "stages": stages }),
    );
}
fn step(s: &mut State, by: isize) {
    let (all, cur) = (order(s), s.crm.setup.cur.clone());
    let at = all.iter().position(|k| *k == cur);
    let to = at.and_then(|at| all.get(at.checked_add_signed(by)?));
    if let Some(to) = to.cloned() {
        put(s, &cur, &to);
    }
}

// ── The window asks ────────────────────────────────────────────────────────

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    s.crm.setup.cur.clear();
    s.crm.setup.filled = None;
    fill(s);
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if s.screen == Screen::CrmSetup {
        fill(s);
    }
}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    use rune::Key;
    if typing || e.mods.cmd || e.mods.ctrl {
        return false;
    }
    let by = match &e.key {
        Key::Down => 1,
        Key::Up => -1,
        Key::Text(t) if t == "j" => 1,
        Key::Text(t) if t == "k" => -1,
        _ => 0,
    };
    let run = |s: &mut State, act: Do, tx: &mut Tx| {
        s.pointer = false;
        tx.instant();
        s.run(to(act), tx);
        true
    };
    let cur = s.crm.setup.cur.clone();
    if by != 0 {
        if e.mods.alt {
            return run(s, Do::Step(by), tx);
        }
        let all = order(s);
        let at = all.iter().position(|k| *k == cur);
        let last = all.len().saturating_sub(1);
        let at = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        s.pointer = false;
        tx.instant();
        if let Some(key) = all.get(at) {
            s.crm.setup.cur.clone_from(key);
            tx.scroll_into_view(key.clone());
        }
        return true;
    }
    let tab = s.crm.setup.tab;
    match &e.key {
        Key::Enter if !cur.is_empty() => {
            if let Some(id) = cur.strip_prefix("field-") {
                return run(s, Do::Field(Some(id.into())), tx);
            }
            let id = cur.strip_prefix("stage-").and_then(|id| id.parse().ok());
            id.is_some() && run(s, Do::Stage(id), tx)
        }
        Key::Text(t) if t == "n" && s.sets_up() => match tab {
            Tab::Fields => run(s, Do::Field(None), tx),
            Tab::Pipelines => run(s, Do::Stage(None), tx),
            Tab::General => false,
        },
        _ => false,
    }
}
/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(s: &mut State, sheet: &Sheet, e: &KeyEvent, tx: &mut Tx) -> bool {
    let enter = matches!(e.key, rune::Key::Enter);
    let chord = e.mods.cmd || e.mods.ctrl;
    // Enter in a field goes to that field, and on a button it presses the button. A dialog that just
    // opened has the focus itself.
    let button = tx.focused().is_some_and(|key| key != "dialog");
    if !enter || !chord && (tx.text_focused() || button) {
        return false;
    }
    let act = match sheet {
        Sheet::Field => Do::SaveField,
        Sheet::Stage => Do::SaveStage,
        Sheet::Deals => Do::MoveDeals,
    };
    s.pointer = false;
    tx.instant();
    s.run(to(act), tx);
    true
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(s: &State, sheet: &Sheet) -> bool {
    let x = &s.crm.setup;
    match sheet {
        Sheet::Field => {
            let f = &x.field;
            let options = f.options.iter().any(|o| o.1.focused);
            f.name.focused || f.group.focused || options
        }
        Sheet::Stage => {
            let f = &x.stage;
            let actions = f.actions.iter().any(|a| match a {
                ActionForm::Task { title, days, .. } => title.focused || days.focused,
                ActionForm::Set { text, .. } => text.focused,
                ActionForm::Tell(_) => false,
            });
            f.name.focused || f.percent.focused || f.days.focused || actions
        }
        Sheet::Deals => false,
    }
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let x = &s.crm.setup;
    let on = x.filled.as_ref().map_or("", |f| &*f.0);
    if x.tab != Tab::Pipelines {
        return vec![];
    }
    let goal = x.goals.iter().any(|g| g.1.focused);
    vec![
        ("pipeline-name", on, x.name.focused),
        ("pipeline-goal", on, goal),
    ]
}
/// Somebody leaves a field that is edited in place: it saves what was typed.
pub(super) fn commit(s: &mut State) {
    let Some((id, name, goals)) = s.crm.setup.filled.clone() else {
        return;
    };
    let Some(p) = s.db.pipelines.by_id(&id).filter(|_| s.sets_up()) else {
        return;
    };
    let x = &s.crm.setup;
    let new = x.name.text.trim().to_string();
    if new != name && !new.is_empty() {
        let msg = t!("crm_day.saved", name = new);
        save_pipeline(s, msg, &id, json!({ "name": new }));
        return commit(s);
    }
    let currency = s.db.currency().to_string();
    let mut all: Vec<Goal> = p.goals.iter().flatten().cloned().collect();
    let (mut changed, mut wrong) = (false, false);
    for (person, edit) in &x.goals {
        let was = goals.iter().find(|g| g.0 == *person).map(|g| &*g.1);
        let text = edit.text.trim();
        if was.is_none_or(|was| was == text) {
            continue;
        }
        let money = match text {
            "" => None,
            text => match cents(text) {
                Some(cents) => (cents > 0).then_some(cents),
                None => {
                    wrong = true;
                    continue;
                }
            },
        };
        changed = true;
        all.retain(|g| g.person != *person || g.money.currency != currency);
        all.extend(money.map(|cents| Goal {
            person: *person,
            money: Money {
                currency: currency.clone(),
                cents,
            },
        }));
    }
    if wrong {
        s.warn(t!("crm_day.goal_is_amount"), ToastAct::None);
    }
    if changed {
        // Fields that say the same in another way show it as it is kept now.
        s.crm.setup.filled = None;
        save_pipeline(
            s,
            t!("crm_day.goals_saved").into(),
            &id,
            json!({ "goals": all }),
        );
    }
}
/// Text that is typed and not saved. Null for none.
pub(super) fn draft(_: &State) -> Value {
    Value::Null
}
/// The same text in the next window.
pub(super) fn bring_back(_: &mut State, _: Value) {}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(_: &mut State, _key: &str, _: Result<Value, No>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_makes_a_key_that_is_free() {
        assert_eq!(key_for("Vertrag bis", &[]), "vertrag_bis");
        assert_eq!(key_for("  Größe (cm) ", &[]), "groesse_cm");
        assert_eq!(key_for("3 Läden", &[]), "f_3_laeden");
        assert_eq!(key_for("Till", &["till", "till_2"]), "till_3");
        assert_eq!(key_for("日本", &[]), "f");
        for name in ["Vertrag bis", "3 Läden", "日本", "_x"] {
            assert!(is_field_key(&key_for(name, &[])), "{name}");
        }
    }
    #[test]
    fn an_amount_reads_as_people_write_it() {
        let all = [
            ("25000", Some(2_500_000)),
            ("25.000", Some(2_500_000)),
            ("25,000.50", Some(2_500_050)),
            ("25.000,5", Some(2_500_050)),
            ("12 500", Some(1_250_000)),
            ("0", Some(0)),
            ("", None),
            ("many", None),
            ("-5", None),
        ];
        for (text, is) in all {
            assert_eq!(cents(text), is, "{text}");
        }
        // What the page shows reads as the same again.
        for n in [0, 5, 99_900, 100_000, 2_500_050, 123_456_789] {
            assert_eq!(cents(&amount(n)), Some(n), "{}", amount(n));
        }
    }
}
