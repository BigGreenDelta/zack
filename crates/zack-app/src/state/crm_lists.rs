//! The customers as rows of the one list there is: which of them stand in which stage, what can be
//! chosen for them, and the one line that adds one.
use super::contacts::brief;
use super::crm::Field;
use super::crm_field::{is_empty, name as field_name, patch, stage_glyph, value as value_of};
use super::crm_merge::plain_company;
use super::lists::Group;
use super::*;
use crate::model::{Customer, Db, Filter, Label};
use crate::table::Memo;
use std::hash::{DefaultHasher, Hash, Hasher};
use zack_proto::crm_fields::{self, Holds, Known};
use zack_proto::rules::fold;

/// Which customers the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    All,
    Mine,
    /// Nobody has planned anything for them.
    Unplanned,
    /// Whoever was archived. It stands among the tabs only while it is on.
    Archive,
}
impl Tab {
    pub const ALL: [Tab; 3] = [Tab::All, Tab::Mine, Tab::Unplanned];
    pub fn name(self) -> &'static str {
        match self {
            Tab::All => t!("crm_table.all"),
            Tab::Mine => t!("crm_table.mine"),
            Tab::Unplanned => t!("crm_table.unplanned"),
            Tab::Archive => t!("projects.archive"),
        }
    }
}
#[derive(Clone, Debug)]
pub enum Do {
    Tab(Tab),
    /// A menu with the values of a field, for one row or several.
    Ask(&'static str, Vec<String>),
    Set(&'static str, Vec<String>, Value),
    Add,
    /// Although somebody with this name is there.
    AddAnyway,
    /// What stands behind the three dots of the page.
    More,
    /// The address that puts a mail into the history goes to the clipboard.
    Mail,
    /// Another pipeline, or the menu with all of them.
    Line(Option<Id>),
    /// A stage gets another name where it stands.
    Name(Id),
    Named,
    /// A new stage before this one, or so many places behind it.
    Stage(Id, usize),
    /// A stage goes, and its customers go to that one.
    Drop(Id, Option<Id>),
    Back(String),
}
impl From<Do> for Act {
    fn from(act: Do) -> Self {
        Act::Crm(CrmAct::Lists(act))
    }
}
/// What this module remembers.
#[derive(Default)]
pub struct Local {
    pub tab: Tab,
    /// The saved view that is on, and what narrows the list. Another one has another turn.
    pub view: String,
    pub filter: Filter,
    pub turn: u64,
    pub line: Option<Id>,
    /// The stage that gets another name.
    pub naming: Option<(Id, TextEdit)>,
    list: Memo<Deck>,
    pub add: TextEdit,
    /// Somebody types in it, so the board has a card for it.
    pub adding: bool,
    /// The row that was asked for from elsewhere, until the list has gone there.
    pub(super) show: Option<String>,
    /// Who the typed line would add once more. True: beyond doubt.
    pub already: Option<(RecordId, bool)>,
    /// The row a customer had before their first deal, by that deal. Undo takes the deal away again.
    before: HashMap<String, String>,
}
/// All rows by their stage. A row is a place in the table of its kind.
#[derive(Default)]
pub struct Deck {
    pub groups: Vec<(Group, Vec<usize>)>,
    pub(super) rows: Vec<(CrmKind, usize)>,
}
impl Deck {
    pub fn id<'a>(&self, db: &'a Db, n: usize) -> Option<&'a str> {
        let (kind, at) = *self.rows.get(n)?;
        Some(match kind {
            CrmKind::Deal => &db.deals.get(at)?.id,
            CrmKind::Company => &db.companies.get(at)?.id,
            _ => &db.contacts.get(at)?.id,
        })
    }
    pub fn any_stage(&self) -> bool {
        let staged = |(g, all): &(Group, Vec<usize>)| !g.id().is_empty() && !all.is_empty();
        self.groups.iter().any(staged)
    }
}

// ── What the list shows ────────────────────────────────────────────────────

impl State {
    /// Every deal in its stage. Then the companies without a deal, and the people without either.
    /// Worked out again only when something of it changed.
    pub fn crm_deck(&self) -> Arc<Deck> {
        let db = &self.db;
        let mut asked = DefaultHasher::new();
        (self.crm_project(), self.crm_tab(), &db.me).hash(&mut asked);
        let here = &self.crm.lists;
        (here.turn, here.line, db.timeline.today).hash(&mut asked);
        let turns = [
            db.contacts.turn(),
            db.companies.turn(),
            db.deals.turn(),
            db.pipelines.turn(),
            db.issues.turn(),
            asked.finish(),
        ];
        let (project, tab) = (self.crm_project(), self.crm_tab());
        let none = Filter::default();
        let filter = match project {
            Some(_) => &none,
            None => &here.filter,
        };
        here.list.get(turns, || self.work_out(project, tab, filter))
    }
    /// A project shows all of its customers.
    pub fn crm_tab(&self) -> Tab {
        match self.crm_project() {
            Some(_) => Tab::All,
            None => self.crm.lists.tab,
        }
    }
    pub(super) fn work_out(&self, project: Option<&str>, tab: Tab, filter: &Filter) -> Deck {
        let db = &self.db;
        // A project has no place to choose a pipeline, so it shows the stages of all.
        let line = self.crm_line().filter(|_| project.is_none());
        let lines = db.open_pipelines();
        let lines = lines.filter(|p| line.is_none_or(|x| x.is.id == p.is.id));
        let stages = lines.flat_map(|p| &p.is.stages);
        let stages = stages.map(|x| (x.id.to_string(), vec![]));
        let mut stages: Vec<(String, Vec<_>)> = stages.collect();
        stages.push((String::new(), vec![]));
        let mut rows = vec![];
        let mut add = |kind, at: usize, id: &str| {
            let Some(c) = db.customer_at(id) else { return };
            let steps = c.steps(db);
            let here = project
                .is_none_or(|p| c.project(db) == p || c.people.iter().any(|c| c.project == p));
            if !here || !self.has_place(&c, tab, filter) {
                return;
            }
            // What is due first stands first, and what nobody has planned anything for stands last.
            let next = steps
                .first()
                .map_or(i32::MAX, |i| i.due.as_ref().map_or(i32::MAX - 1, |d| d.day));
            let stage = c.stage();
            let at_stage = stages.iter_mut().find(|g| g.0 == stage);
            if let Some((_, all)) = at_stage {
                all.push((next, c.name().to_lowercase(), rows.len()));
                rows.push((kind, at));
            }
        };
        for (n, d) in db.deals.iter().enumerate() {
            add(CrmKind::Deal, n, &d.id);
        }
        let free = |id: &str| db.deals_of(id).is_empty();
        for (n, c) in db.companies.iter().enumerate().filter(|c| free(&c.1.id)) {
            add(CrmKind::Company, n, &c.id);
        }
        for (n, c) in db.contacts.iter().enumerate() {
            // Whoever is in a company one can see stands there with it.
            let firm = c.companies.iter().any(|id| db.company(id).is_some());
            if !firm && free(&c.id) {
                add(CrmKind::Contact, n, &c.id);
            }
        }
        let group = |(id, mut all): (String, Vec<(i32, String, usize)>)| {
            all.sort();
            (
                Group::Stage(id),
                all.into_iter().map(|r| r.2).collect::<Vec<_>>(),
            )
        };
        let mut groups: Vec<_> = stages.into_iter().map(group).collect();
        groups.pop_if(|g| g.1.is_empty());
        Deck { groups, rows }
    }
    /// There is a customer at all, in this tab or not. A project counts its own.
    pub fn has_customers(&self) -> bool {
        let db = &self.db;
        if self.crm_project().is_some() {
            return !self.crm_deck().rows.is_empty();
        }
        !(db.deals.is_empty() && db.companies.is_empty() && db.contacts.is_empty())
    }
    /// Together what the deals of a stage are worth. Nothing as long as one of them has no amount.
    pub fn crm_sum(&self, ids: &[usize]) -> Option<String> {
        let deck = self.crm_deck();
        let mut sum = 0;
        let mut currency: Option<&str> = None;
        for n in ids {
            let d = self.db.deal(deck.id(&self.db, *n)?)?;
            sum += d.cents?;
            if *currency.get_or_insert(&d.currency) != d.currency {
                return None;
            }
        }
        Some(crm_field::cash(sum, currency?))
    }
    /// The IDs of the rows of customers, and not of issues.
    pub fn are_customers(&self, ids: &[String]) -> bool {
        let first = ids.first().filter(|_| self.has_crm());
        first.is_some_and(|id| self.db.issue(id).is_none() && self.db.customer_at(id).is_some())
    }
    /// The first ones of the labels of a customer.
    pub fn labels_of(&self, c: &Customer) -> Vec<&Label> {
        let data = self.record_data(&c.main()).unwrap_or_default();
        let ids = data["labels"].as_array().cloned().unwrap_or_default();
        let all = self.db.labels.iter();
        all.filter(|l| ids.contains(&json!(crate::model::wire_id(&l.id))))
            .collect()
    }
    /// What a menu about a row depends on.
    pub(super) fn crm_stand(&self, p: Prop, id: &str) -> Option<String> {
        self.db.customer_at(id)?;
        Some(self.field_now(field_of(p)?, id).to_string())
    }
    /// What a field of a customer says now.
    fn field_now(&self, field: &str, id: &str) -> Value {
        let Some(c) = self.db.customer_at(id) else {
            return Value::Null;
        };
        if field == "project" {
            let project = c.project(&self.db);
            let id = crate::model::wire_id(&self.db.lasting_project(&project));
            return json!((!project.is_empty()).then_some(id));
        }
        value_of(&self.record_data(&c.main()).unwrap_or_default(), field).clone()
    }
    /// What was dropped goes to a stage or to a project.
    pub(super) fn crm_put(&mut self, ids: Vec<String>, to: &[Group]) {
        for g in to {
            match g {
                Group::Stage(x) => set(self, "stage", &ids, json!(x)),
                Group::Project(p) => {
                    let id = crate::model::wire_id(&self.db.lasting_project(p));
                    set(self, "project", &ids, json!(id));
                }
                _ => {}
            }
        }
    }
}
/// The field behind an entry that issues and customers share.
pub(super) fn field_of(p: Prop) -> Option<&'static str> {
    match p {
        Prop::Status => Some("stage"),
        Prop::Who => Some("owner"),
        Prop::Project => Some("project"),
        _ => None,
    }
}

// ── What somebody does ─────────────────────────────────────────────────────

pub(super) fn act(s: &mut State, act: Do) {
    match act {
        Do::Tab(tab) => {
            s.show_customers(tab, None);
        }
        Do::Ask(field, ids) => {
            let items = value_items(s, field, &ids);
            let [first, more @ ..] = &ids[..] else { return };
            let title = match field {
                "stage" => t!("crm_rules.stage"),
                field => word_of(field),
            };
            let what = match more {
                [] => s.customer_named(first),
                _ => tn!("crm_table.several", ids.len()),
            };
            let prop = [Prop::Status, Prop::Who, Prop::Project];
            let prop = prop.iter().find(|p| field_of(**p) == Some(field));
            let bulk = prop.map_or("bulk-more".into(), |p| format!("bulk-{p:?}"));
            let anchor = match s.open.as_ref() == Some(first) {
                true => prop.map_or("record-more".into(), |p| format!("prop-{p:?}")),
                false if s.sel.contains(first) => bulk,
                false => format!("row-{first}"),
            };
            let about = match prop {
                Some(p) => About::Issues(*p, ids.clone()),
                None => About::Nothing,
            };
            s.menu(about, &format!("{title}, {what}"), &anchor, items);
        }
        Do::Set(field, ids, value) => set(s, field, &ids, value),
        Do::Add => add_typed(s, false),
        Do::AddAnyway => add_typed(s, true),
        Do::More => s.customers_menu(),
        Do::Mail => s.say(t!("crm_bring.copied"), ToastAct::None),
        Do::Back(id) => s.bring_customer_back(&id),
        act => s.stage_act(act),
    }
}
pub(super) fn word_of(field: &str) -> &'static str {
    let known = crm_fields::find(CrmKind::Deal, field, &[]);
    match known {
        Some(Known::Builtin(b)) => crm_field::word(b.word),
        _ => "",
    }
}
/// What there is to choose for these rows.
pub(super) fn value_items(s: &State, field: &'static str, ids: &[String]) -> Vec<MenuItem> {
    let now: Vec<Value> = ids.iter().map(|id| s.field_now(field, id)).collect();
    let has = |v: &Value| {
        let one = |now: &Value| match now {
            Value::Array(all) => all.contains(v),
            now => now == v,
        };
        now.iter().all(one)
    };
    let item = |glyph, text: String, value: Value| {
        let on = has(&value);
        MenuItem::new(glyph, text, Do::Set(field, ids.to_vec(), value)).on(on)
    };
    let Some(first) = ids.first().and_then(|id| s.db.customer_at(id)) else {
        return vec![];
    };
    if field == "stage" {
        // Deals stay in their pipeline.
        let own = first.deal.and_then(|d| s.db.pipeline(&d.pipeline));
        let line = own.or_else(|| s.db.open_pipelines().next());
        let all = line.into_iter().flat_map(|p| &p.is.stages);
        let stage = |x: &DealStage| item(stage_glyph(&s.db, x), x.name.to_string(), json!(x.id));
        return all.map(stage).collect();
    }
    let Some(known) = crm_fields::find(CrmKind::Deal, field, &[]) else {
        return vec![];
    };
    // Something to take away is offered only if there is something.
    let some = now.iter().find(|v| !is_empty(v)).cloned();
    let private = ids.iter().filter_map(|id| s.db.customer_at(id));
    let private = private
        .into_iter()
        .any(|c| s.db.is_private_customer(&c.main()));
    let offers = s.field_choices(&known, &some.unwrap_or_default(), private);
    let offers = offers.into_iter();
    offers.map(|c| item(c.glyph, c.text, c.value)).collect()
}
/// The same as entries below an action, for a right-click.
pub(super) fn choices(s: &State, act: &Do) -> Vec<MenuItem> {
    match act {
        Do::Ask(field, ids) => value_items(s, field, ids),
        _ => vec![],
    }
}
fn set(s: &mut State, field: &str, ids: &[String], value: Value) {
    if field == "stage" {
        let stage = value.as_str().and_then(|id| s.db.stage(id)).cloned();
        if let Some(stage) = stage {
            s.to_stage(ids, &stage);
        }
        return;
    }
    let Some(known) = crm_fields::find(CrmKind::Deal, field, &[]) else {
        return;
    };
    let title = field_name(&known);
    let msg = match ids {
        [one] => {
            let name = brief(&s.customer_named(one));
            t!("crm_table.changed", field = title, name = name)
        }
        ids => tn!("crm_table.changed_many", ids.len(), field = title),
    };
    let list = |v: Value| v.as_array().cloned().unwrap_or_default();
    // One of several comes to all of them, unless all have it. Then it goes.
    let plural = matches!(known.holds(), Holds::Many(_) | Holds::Choices) && !value.is_array();
    let away = plural
        && ids
            .iter()
            .all(|id| list(s.field_now(field, id)).contains(&value));
    let mut changes = vec![];
    for id in ids {
        let now = s.field_now(field, id);
        let new = match plural {
            false => value.clone(),
            true => {
                let mut has = list(now.clone());
                has.retain(|v| *v != value);
                has.extend((!away).then(|| value.clone()));
                json!(has)
            }
        };
        let Some(c) = s.db.customer_at(id).filter(|_| new != now) else {
            continue;
        };
        let main = c.main();
        // A company has no project. The one of its people counts, and it must not disagree.
        if field == "project" {
            let others = c.people.iter().filter(|p| {
                let mine = !p.project.is_empty() || c.deal.is_none();
                mine && p.id != main.id
            });
            changes.extend(others.map(|p| {
                let one = RecordId::new(CrmKind::Contact, &*p.id);
                (one, patch(field, new.clone()))
            }));
        }
        if field != "project" || main.kind != CrmKind::Company {
            changes.push((main, patch(field, new)));
        }
    }
    s.save_records(msg, changes);
    follow(s);
}
impl State {
    /// Whoever was looked for or added is seen: behind another tab or filter, in another pipeline, and
    /// in a group that was folded.
    pub(super) fn bring_into_view(&mut self, row: String) {
        let listed = |s: &State| {
            let deck = s.crm_deck();
            let mut all = (0..deck.rows.len()).filter_map(|n| deck.id(&s.db, n));
            all.any(|id| id == row)
        };
        if !listed(self) && self.crm_project().is_none() {
            self.crm.lists.line = self.db.deal(&row).map(|d| d.pipeline);
            self.show_customers(Tab::All, None);
        }
        if let Some(g) = self.group_at(&row).filter(|g| self.folded(g)) {
            self.apply(Act::Fold(g));
        }
        self.crm.lists.show = Some(format!("row-{row}"));
        self.go_to(row);
    }
    pub(crate) fn customer_named(&self, id: &str) -> String {
        let c = self.db.customer_at(id);
        c.map_or(String::new(), |c| c.name().to_owned())
    }
    /// Moves customers to a stage. Whoever has no deal yet gets one there.
    pub fn to_stage(&mut self, ids: &[String], to: &DealStage) {
        let has = |p: &&Rec<Pipeline>| p.stages.iter().any(|x| x.id == to.id);
        let line = self.db.open_pipelines().find(has).map(|p| p.is.id);
        let Some(line) = line else {
            return;
        };
        let (mut moves, mut new) = (vec![], vec![]);
        for id in ids {
            let Some(c) = self.db.customer_at(id) else {
                continue;
            };
            match c.deal {
                Some(d) if d.stage == to.id => {}
                Some(d) => {
                    let mut patch = json!({ "stage": to.id });
                    if d.pipeline != line {
                        patch["pipeline"] = json!(line);
                    }
                    moves.push((c.main(), patch));
                }
                None => {
                    let mut deal = self.deal_for(&c);
                    deal["pipeline"] = json!(line);
                    deal["stage"] = json!(to.id);
                    new.push((id.clone(), deal));
                }
            }
        }
        let msg = match ids {
            [one] => {
                let name = brief(&self.customer_named(one));
                t!(
                    "contacts.moved_to",
                    name = name,
                    name2 = to.name.to_string()
                )
            }
            ids => {
                let stage = t!("crm_rules.stage");
                tn!("crm_table.changed_many", ids.len(), field = stage)
            }
        };
        let any = !moves.is_empty() || !new.is_empty();
        self.one_step(|s| {
            if !moves.is_empty() {
                s.save_records(msg.clone(), moves);
            }
            if !new.is_empty() {
                let (old, data): (Vec<_>, Vec<_>) = new.into_iter().unzip();
                let data = data.into_iter().map(|d| (CrmKind::Deal, d)).collect();
                let made = s.new_records(msg, data);
                for (old, made) in old.iter().zip(made) {
                    s.crm_renamed(old, &made.id);
                }
            }
        });
        if any && to.kind == StageKind::Won {
            self.sound(Sound::Won);
        }
        follow(self);
    }
    /// A first or a further deal of a customer, in the first stage.
    pub(super) fn deal_for(&self, c: &Customer) -> Value {
        let id = |id: &str| crate::model::wire_id(id);
        let main = self.record_data(&c.main()).unwrap_or_default();
        let project = c.project(&self.db);
        let project = (!project.is_empty()).then(|| id(&self.db.lasting_project(&project)));
        let people = c.people.first().map(|p| [id(&p.id)]);
        json!({"name": c.name(), "companies": c.firm.map(|f| [id(&f.id)]), "contacts": people,
            "owner": main["owner"], "scope": main["scope"], "project": project})
    }
    /// The row of a customer has another ID now, because it got its first deal or lost its last one.
    fn crm_renamed(&mut self, old: &str, new: &str) {
        self.crm.lists.before.insert(new.into(), old.into());
        if let Some((id, _)) = self.landing.as_mut().filter(|x| x.0 == old) {
            *id = new.into();
        }
        for id in [&mut self.cur, &mut self.from, &mut self.comment_on] {
            if id == old {
                *id = new.into();
            }
        }
        if self.sel.remove(old) {
            self.sel.insert(new.into());
        }
        if self.open.as_deref() == Some(old) {
            self.open = Some(new.into());
            crm_record::renamed(self, new);
        }
    }
}

// ── A new one ──────────────────────────────────────────────────────────────

/// Addresses that say nothing about where somebody works.
fn is_free_mail(host: &str) -> bool {
    const FREE: &[&str] = &[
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
/// What one typed or pasted line says about a customer.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    pub firm: String,
    pub person: String,
    pub email: String,
    pub phone: String,
    /// What stands behind the names.
    pub role: String,
}
/// Reads "Example GmbH, Anna Berg, anna@example.com, 030 5550199". An address and a number say what
/// they are, wherever they stand. Of the names the first is the company and the second the person. One
/// name alone is the person if the address is theirs, and `person` says that no company comes first.
pub fn read_line(text: &str, person: bool) -> Line {
    let (mut out, mut names) = (Line::default(), vec![]);
    for part in text.split([',', ';', '|', '\t', '<', '>']) {
        let mut left = vec![];
        for w in part.split_whitespace() {
            let mail = w.trim_start_matches("mailto:");
            let mail = mail.trim_matches(['(', ')', '"', '.', ':']);
            if out.email.is_empty() && contacts::is_email(mail) {
                out.email = mail.into();
            } else {
                left.push(w);
            }
        }
        let words = left.join(" ");
        match contacts::phone(&words) {
            Some(p) if out.phone.is_empty() => out.phone = p.into(),
            _ if words.is_empty() => {}
            _ => names.push(words),
        }
    }
    // "Example, Inc." is one name.
    let form = |w: &String| {
        let bare = w.replace('.', "").to_lowercase();
        ["inc", "llc", "ltd", "gmbh", "ag", "kg"].contains(&&*bare)
    };
    if let Some(n) = (1..names.len()).find(|n| form(&names[*n])) {
        let form = names.remove(n);
        names[n - 1] = format!("{}, {form}", names[n - 1]);
    }
    let user = out
        .email
        .split_once('@')
        .map(|m| (fold(m.0), is_free_mail(m.1)));
    let theirs = |name: &str| {
        let name = fold(name);
        let mut words = name.split_whitespace();
        let (user, free) = user.as_ref()?;
        Some(*free || words.any(|w| w.chars().count() > 2 && user.contains(w)))
    };
    let mut names = names.into_iter();
    let first = names.next().unwrap_or_default();
    let alone = names.len() == 0 && theirs(&first) == Some(true);
    if person || alone {
        out.person = first;
    } else {
        out.firm = first;
        out.person = names.next().unwrap_or_default();
    }
    out.role = names.collect::<Vec<_>>().join(", ");
    if out.person.is_empty() {
        out.person.clone_from(&out.email);
    }
    out
}
impl State {
    fn company_called(&self, name: &str) -> Option<&Rec<Company>> {
        let want = plain_company(name);
        let mut all = self.db.companies.iter().map(|c| &**c);
        all.find(|c| !want.is_empty() && plain_company(&c.name) == want)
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
    /// What a typed line makes: the company if nobody knows it yet, the person, and a deal in the
    /// first stage unless there is an open one. `made` are the companies of the lines before this one.
    fn read_new(&self, line: &str, made: &mut Vec<(String, String)>) -> Vec<(CrmKind, Value)> {
        let l = read_line(line, false);
        let mut all = vec![];
        if l.firm.is_empty() && l.person.is_empty() {
            return all;
        }
        let new_id = || uuid::Uuid::new_v4().to_string();
        let owner = self.me_id();
        let project = self.crm_project();
        let project = project.map(|p| crate::model::wire_id(&self.db.lasting_project(p)));
        let some = |t: &str| (!t.is_empty()).then(|| t.to_owned());
        let host = l.email.split_once('@').map(|m| m.1.to_lowercase());
        let at_work = host.as_deref().and_then(|h| self.company_at(h));
        let plain = plain_company(&l.firm);
        let before = made.iter().find(|m| m.0 == plain).map(|m| m.1.clone());
        let known = match l.firm.is_empty() {
            true => at_work,
            false => self.company_called(&l.firm),
        };
        let firm = match (before.clone(), known) {
            (Some(id), _) => Some(id),
            (_, Some(c)) => Some(c.id.clone()),
            _ if l.firm.is_empty() => None,
            _ => {
                let id = new_id();
                made.push((plain, id.clone()));
                let host = host.filter(|h| !is_free_mail(h) && at_work.is_none());
                let phone = some(&l.phone).filter(|_| l.person.is_empty());
                all.push((
                    CrmKind::Company,
                    json!({"id": id, "name": l.firm, "domain": host, "phone": phone, "owner": owner}),
                ));
                Some(id)
            }
        };
        let person = (!l.person.is_empty()).then(new_id);
        if let Some(id) = &person {
            all.push((
                CrmKind::Contact,
                json!({"id": id, "name": l.person, "email": some(&l.email), "phone": some(&l.phone),
                    "role": some(&l.role), "companies": firm.as_ref().map(|c| [c]),
                    "owner": owner, "project": project}),
            ));
        }
        let open = known.filter(|_| before.is_none()).is_some_and(|c| {
            let mut all = self.db.deals_of(&c.id).into_iter();
            all.any(|d| {
                let stage = self.db.deal_stage(d);
                stage.is_some_and(|x| x.kind == StageKind::Open)
            })
        });
        if !open && before.is_none() && self.db.open_pipelines().next().is_some() {
            let name = known.map(|c| &c.name).filter(|_| l.firm.is_empty());
            let name = name.or(some(&l.firm).as_ref()).unwrap_or(&l.person).clone();
            all.push((
                CrmKind::Deal,
                json!({"name": name, "companies": firm.map(|c| [c]),
                    "contacts": person.map(|c| [c]), "owner": owner, "project": project}),
            ));
        }
        all
    }
    /// Whoever the typed line means is there already. True: beyond doubt, by the address, or because
    /// it says nothing but the name of a company.
    fn known_already(&self, line: &str) -> Option<(RecordId, bool)> {
        let line = line.trim();
        if line.is_empty() || line.contains('\n') {
            return None;
        }
        let l = read_line(line, false);
        let firm = self.company_called(&l.firm);
        if l.person.is_empty() {
            return Some((RecordId::new(CrmKind::Company, &*firm?.id), true));
        }
        let mail = |c: &&Arc<Contact>| {
            let mut all = std::iter::once(&c.email).chain(&c.emails);
            !l.email.is_empty() && all.any(|m| m.eq_ignore_ascii_case(&l.email))
        };
        // Somebody with another address or in another company is another person.
        let named = |c: &&Arc<Contact>| {
            let mail = l.email.is_empty() || c.email.is_empty();
            let there = l.firm.is_empty() || firm.is_some_and(|f| c.companies.contains(&f.id));
            mail && there && fold(&c.name) == fold(&l.person)
        };
        let all = || self.db.contacts.iter();
        let found = all().find(mail).map(|c| (c, true));
        let found = found.or_else(|| Some((all().find(named)?, false)));
        found.map(|(c, sure)| (RecordId::new(CrmKind::Contact, &*c.id), sure))
    }
    pub(crate) fn crm_add_typed(&mut self) {
        self.crm.lists.already = self.known_already(&self.crm.lists.add.text);
    }
}
fn add_typed(s: &mut State, anyway: bool) {
    if let Some((on, _)) = s.crm.lists.already.clone().filter(|_| !anyway) {
        s.crm.lists.add = TextEdit::default();
        s.crm.lists.already = None;
        // Somebody without a project comes into the one that is open.
        let row = s.db.row_of(&on).map_or(on.id.clone(), |r| r.id);
        let free =
            s.db.customer_at(&row)
                .is_some_and(|c| c.project(&s.db).is_empty());
        if let Some(p) = s.crm_project().filter(|_| free).map(String::from) {
            s.crm_put(vec![row], &[Group::Project(p)]);
        }
        return s.crm(CrmAct::Open(on));
    }
    let text = s.crm.lists.add.text.clone();
    s.crm.focus = Some("crm-line".into());
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() > 100 {
        return s.warn(t!("crm_table.too_many_lines"), ToastAct::None);
    }
    let mut made = vec![];
    let mut all: Vec<(CrmKind, Value)> = vec![];
    for line in &lines {
        all.extend(s.read_new(line, &mut made));
    }
    let name = |n: &(CrmKind, Value)| n.1["name"].as_str().unwrap_or_default().to_owned();
    // The server takes no longer ones, and nobody has them.
    if all.iter().any(|n| name(n).chars().count() > 180) {
        let what = t!("contacts.line");
        return s.warn(t!("contacts.that_is_too_long", what = what), ToastAct::None);
    }
    let Some(first) = all.first().map(name) else {
        return;
    };
    s.crm.lists.add = TextEdit::default();
    let msg = match lines.len() {
        1 => t!("contacts.added", name = brief(&first)),
        n => tn!("crm_table.added_many", n),
    };
    let new = s.new_records(msg, all);
    // Somebody new is seen, also in a group that was folded and behind another tab.
    let row = new.last().and_then(|r| s.db.row_of(r)).map(|r| r.id);
    s.bring_into_view(row.unwrap_or_default());
}

// ── What the frame asks ────────────────────────────────────────────────────

/// What else can be done with these rows, for Cmd K, a right-click and the keys.
pub(crate) fn rows(ids: &[String]) -> Vec<actions::Row> {
    let row = |icon, keys, field, name: &str| actions::Row {
        glyph: Glyph::Icon(icon),
        name: name.into(),
        keys,
        also: "",
        group: 1,
        act: Do::Ask(field, ids.to_vec()).into(),
    };
    vec![
        row(&icons::RING_BACKLOG, "S", "stage", t!("crm_rules.stage")),
        row(&icons::USER, "A", "owner", word_of("owner")),
        row(&icons::PROJECT, "", "project", word_of("project")),
        row(&icons::TAG, "L", "labels", word_of("labels")),
    ]
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if !s.has_crm() {
        return;
    }
    // Somebody else gave a company its first deal, or took its last one away.
    let ids: BTreeSet<String> = [Some(&s.cur), s.open.as_ref()]
        .into_iter()
        .flatten()
        .chain(&s.sel)
        .filter(|id| s.db.issue(id).is_none())
        .cloned()
        .collect();
    for old in ids {
        let now = s.db.customer_at(&old);
        let before = s.crm.lists.before.get(&old);
        let now = now.or_else(|| s.db.customer_at(before?));
        let main = now.map(|c| c.main());
        let row = main.and_then(|r| s.db.row_of(&r)).map(|r| r.id);
        if let Some(new) = row.filter(|new| *new != old) {
            s.crm_renamed(&old, &new);
        }
    }
    let gone = |r: &RecordId| s.db.record_name(r).is_none();
    if s.crm.lists.already.as_ref().is_some_and(|(r, _)| gone(r)) {
        s.crm.lists.already = None;
    }
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let naming = s.crm.lists.naming.as_ref();
    let line = ("crm-line", "", s.crm.lists.add.focused);
    let naming = naming.map(|(_, edit)| ("crm-stage", "", edit.focused));
    std::iter::once(line).chain(naming).collect()
}
/// Text that is typed and not saved. Null for none.
pub(super) fn draft(s: &State) -> Value {
    let add = s.crm.lists.add.text.trim();
    match add.is_empty() {
        true => Value::Null,
        false => json!({ "add": add }),
    }
}
/// The same text in the next window.
pub(super) fn bring_back(s: &mut State, v: Value) {
    s.crm.lists.add = TextEdit::new(v["add"].as_str().unwrap_or_default());
    s.crm_add_typed();
}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &rune::KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    let down = matches!(e.key, rune::Key::Down) && !e.mods.shift;
    if typing {
        if matches!(e.key, rune::Key::Escape) && s.crm.lists.naming.take().is_some() {
            tx.instant();
            tx.blur();
            return true;
        }
        if down && s.crm.lists.add.focused {
            tx.instant();
            tx.blur();
            return true;
        }
        return false;
    }
    let plain = e.mods == rune::Mods::default();
    if plain
        && s.open.is_none()
        && matches!(&e.key, rune::Key::Text(t) if matches!(&**t, "n" | "N"))
    {
        s.pointer = false;
        tx.instant();
        s.run(Act::Crm(CrmAct::Add), tx);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_who_somebody_is() {
        let read = |text, person| {
            let l = read_line(text, person);
            [l.firm, l.person, l.email, l.phone, l.role]
        };
        for (text, want) in [
            (
                "Example GmbH, Anna Berg, anna@example.com, 030 5550199",
                [
                    "Example GmbH",
                    "Anna Berg",
                    "anna@example.com",
                    "030 5550199",
                    "",
                ],
            ),
            (
                "Example, Inc., Tom Reed, Buyer",
                ["Example, Inc.", "Tom Reed", "", "", "Buyer"],
            ),
            ("Example GmbH", ["Example GmbH", "", "", "", ""]),
            (
                "Example GmbH, +49 30 5550199",
                ["Example GmbH", "", "", "+49 30 5550199", ""],
            ),
            // One name and an address: whose it is says who is meant.
            (
                "Anna Berg <anna.berg@example.com>",
                ["", "Anna Berg", "anna.berg@example.com", "", ""],
            ),
            (
                "Anna Berg, ab81@gmail.com",
                ["", "Anna Berg", "ab81@gmail.com", "", ""],
            ),
            (
                "Example, info@example.com",
                ["Example", "info@example.com", "info@example.com", "", ""],
            ),
            ("  ,, ", ["", "", "", "", ""]),
        ] {
            assert_eq!(read(text, false), want, "{text}");
        }
        assert_eq!(
            read("Anna Berg, Buyer, 030 5550199", true),
            ["", "Anna Berg", "", "030 5550199", "Buyer"]
        );
    }
}
