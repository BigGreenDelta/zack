//! What narrows the customers, and what a team changes where it stands: its stages and its pipelines.
//! The chips, the views and all they do are the ones of the issues.
use super::crm::SetUp;
use super::crm_field::stage_glyph;
use super::crm_lists::{Do, Tab, word_of};
use super::lists::{Group, Part, flip};
use super::*;
use crate::model::{Customer, Filter, wire_id};
use zack_proto::crm_fields::{self, Known};
use zack_proto::{Customers, FieldType, FieldValue, Me, NextStep, Short, Whose};

/// The parts of the filter by their names on the wire. The own fields of the team come after them.
const PARTS: [&str; 5] = ["stages", "owners", "projects", "labels", "step"];

impl Filter {
    /// Nothing but these customers.
    pub fn customers(list: Customers) -> Self {
        Filter {
            list: Some(list),
            ..Default::default()
        }
    }
    /// The values of one part, as on the wire.
    fn held(&self, part: &str) -> Vec<Value> {
        let all = json!(self.list);
        match all.get(part).unwrap_or(&all["fields"][part]) {
            Value::Null => vec![],
            Value::Array(all) => all.clone(),
            one => vec![one.clone()],
        }
    }
    /// The same filter with these values in one part.
    fn with(&self, part: &str, values: Vec<Value>) -> Self {
        let mut all = json!(self.list.clone().unwrap_or_default());
        let new = match (part, &values[..]) {
            (_, []) => Value::Null,
            ("step", [.., one]) => one.clone(),
            _ => json!(values),
        };
        let known = PARTS.contains(&part);
        let into = if known { &mut all } else { &mut all["fields"] };
        if into.is_null() {
            *into = json!({});
        }
        if let Some(into) = into.as_object_mut() {
            into.insert(part.into(), new);
            into.retain(|_, v| !v.is_null());
        }
        if all["fields"] == json!({}) {
            all["fields"] = Value::Null;
        }
        Filter::customers(serde_json::from_value(all).unwrap_or_default())
    }
}
impl Tab {
    /// What a tab asks for, as a view says it.
    fn asks(self) -> Customers {
        let (mut owners, mut step) = (None, None);
        match self {
            Tab::Mine => owners = Some(vec![Whose::Me(Me::Me)]),
            Tab::Unplanned => step = Some(NextStep::None),
            Tab::All | Tab::Archive => {}
        }
        Customers {
            owners,
            step,
            ..Default::default()
        }
    }
}

impl State {
    /// The filter of the list on screen.
    pub fn asked(&self) -> &Filter {
        match self.on_customers() {
            true => &self.crm.lists.filter,
            false => &self.filter,
        }
    }
    /// A tab of its own, or a saved view with its filter.
    pub(super) fn show_customers(&mut self, tab: Tab, view: Option<SavedView>) {
        self.crm.lists.tab = tab;
        self.crm.lists.view = view.as_ref().map(|v| v.id.clone()).unwrap_or_default();
        if let Some(v) = &view {
            self.lists.customers_view = v.shape.clone();
        }
        self.narrow_customers(view.map(|v| v.filter).unwrap_or_default());
    }
    pub(super) fn narrow_customers(&mut self, f: Filter) {
        let here = &mut self.crm.lists;
        here.turn += 1;
        here.filter = match f.is_empty() {
            true => Filter::customers(Customers::default()),
            false => f,
        };
        self.sel.clear();
        if !self.ids().contains(&&*self.cur) {
            self.cur = self.first();
        }
    }
    /// The filter as a view saves it, with what the tab asks for.
    pub(super) fn with_tab(&self) -> Filter {
        let mut all = self.asked().clone();
        let tab = self.crm_tab().asks();
        if let Some(list) = &mut all.list {
            list.owners = tab.owners.or(list.owners.take());
            list.step = tab.step.or(list.step.take());
        }
        all
    }
    /// Whether the list has them, with this tab and this filter.
    pub(super) fn has_place(&self, c: &Customer, tab: Tab, f: &Filter) -> bool {
        let list = f.list.iter();
        list.chain([&tab.asks()]).all(|f| self.fits_in(c, f))
    }
    fn fits_in(&self, c: &Customer, f: &Customers) -> bool {
        let db = &self.db;
        let any = |all: &Option<Vec<Id>>, now: &dyn Fn() -> Vec<Id>| {
            let all = all.as_deref().unwrap_or_default();
            all.is_empty() || now().iter().any(|id| all.contains(id))
        };
        let project = || match c.project(db) {
            p if p.is_empty() => vec![],
            p => vec![wire_id(&db.lasting_project(&p))],
        };
        let labels = || self.labels_of(c).iter().map(|l| wire_id(&l.id)).collect();
        let owner = c.owner(db);
        let whose = |w: &Whose| match w {
            Whose::Me(_) => db.is_mine(&owner),
            Whose::Person(id) => !owner.is_empty() && wire_id(&db.lasting_person(&owner)) == *id,
        };
        let step = |x: NextStep| {
            let open = c.stage.is_none_or(|x| x.kind == StageKind::Open);
            let due = c.steps(db);
            let due = due.first().map(|i| i.due.as_ref().map(|d| d.day));
            match x {
                NextStep::None => open && due.is_none(),
                NextStep::Late => due.flatten().is_some_and(|d| d < db.timeline.today),
            }
        };
        any(&f.stages, &|| c.stage.iter().map(|x| x.id).collect())
            && any(&f.projects, &project)
            && any(&f.labels, &labels)
            && f.owners.iter().all(|all| all.iter().any(whose))
            && f.step.is_none_or(step)
            && f.fields.iter().flatten().all(|(id, values)| {
                let field = db.fields.iter().find(|x| x.is.id == *id);
                let now = field.map(|x| said(c, &x.key)).unwrap_or_default();
                now.iter().any(|now| match now {
                    FieldValue::Many(all) => {
                        let one = |v: &FieldValue| matches!(v, FieldValue::Text(t) if all.iter().any(|x| **x == **t));
                        values.iter().any(one)
                    }
                    now => values.contains(now),
                })
            })
    }
    /// How many a view has, for the page with all of them.
    pub fn customers_in(&self, f: &Filter) -> usize {
        self.work_out(None, Tab::All, f).rows.len()
    }

    // ── The menus and the chips of the filter ──────────────────────────────

    fn part_names(&self) -> Vec<(String, String)> {
        let words = [
            t!("crm_rules.stage"),
            word_of("owner"),
            word_of("project"),
            word_of("labels"),
            t!("crm_rules.next_step"),
        ];
        let known = PARTS
            .iter()
            .zip(words)
            .map(|(p, w)| ((*p).into(), w.into()));
        let own = self.db.fields.iter().filter(|f| !f.archived);
        let own = own.map(|f| (f.is.id.to_string(), f.name.to_string()));
        known.chain(own).collect()
    }
    /// What one part can be. A text or a number of the team's own is offered as somebody wrote it.
    fn part_values(&self, part: &str) -> Vec<(Glyph, String, Value)> {
        let known = match part {
            "stages" => {
                let line = self.crm_line().into_iter().flat_map(|p| &p.is.stages);
                let one =
                    |x: &DealStage| (stage_glyph(&self.db, x), x.name.to_string(), json!(x.id));
                return line.map(one).collect();
            }
            "step" => {
                let icon = || Glyph::Icon(&icons::CALENDAR);
                let one = |text: &str, x| (icon(), text.to_owned(), json!(x));
                return vec![
                    one(t!("crm_table.no_next_step"), NextStep::None),
                    one(t!("lists.overdue"), NextStep::Late),
                ];
            }
            "owners" | "projects" => crm_fields::find(CrmKind::Deal, &part[..part.len() - 1], &[]),
            "labels" => crm_fields::find(CrmKind::Deal, part, &[]),
            id => {
                let mut all = self.db.fields.iter();
                all.find(|f| f.is.id.to_string() == id)
                    .map(|f| Known::Own(&f.is))
            }
        };
        let Some(known) = known else { return vec![] };
        let all = self.field_choices(&known, &Value::Null, false);
        let all: Vec<_> = all
            .into_iter()
            .map(|c| (c.glyph, c.text, c.value))
            .collect();
        let Known::Own(f) = known else { return all };
        if !all.is_empty() {
            return all;
        }
        let rows = self.db.deals.iter().map(|d| &d.fields);
        let rows = rows.chain(self.db.companies.iter().map(|c| &c.fields));
        let rows = rows
            .flatten()
            .chain(self.db.contacts.iter().map(|c| &c.fields));
        let mut seen: Vec<(Glyph, String, Value)> = vec![];
        for v in rows.filter_map(|all| all.get(&*f.key)) {
            let text = self.field_said(&known, &json!(v), &Value::Null);
            if seen.len() < 50 && !seen.iter().any(|x| x.1 == text) {
                seen.push((Glyph::None, text, json!(v)));
            }
        }
        seen.sort_by_key(|x| x.1.to_lowercase());
        seen
    }
    pub(super) fn customer_filters(&self) -> Vec<MenuItem> {
        let all = self.part_names().into_iter().zip(0..);
        let item = |((_, text), n)| MenuItem::new(Glyph::None, text, Act::FilterBy(n));
        all.map(item).collect()
    }
    /// The name of one part and its values. Each goes on or off.
    pub(super) fn customer_filter(&self, n: u8) -> Option<(String, Vec<MenuItem>)> {
        let (part, title) = self.part_names().into_iter().nth(n.into())?;
        let now = self.asked().held(&part);
        let items = self.part_values(&part).into_iter();
        let items = items.map(|(glyph, text, v)| {
            let on = now.contains(&v);
            let mut new = match &*part {
                "step" if !on => vec![],
                _ => now.clone(),
            };
            flip(&mut new, v);
            let act = Act::SetFilter(self.asked().with(&part, new).into());
            MenuItem::new(glyph, text, act).on(on)
        });
        Some((title, items.collect()))
    }
    pub(super) fn customer_parts(&self, f: &Filter) -> Vec<Part> {
        let all = self.part_names().into_iter().zip(0..);
        let chip = |((part, title), menu): ((String, String), u8)| {
            let held = f.held(&part);
            let known = self.part_values(&part);
            let name = |v: &Value| {
                if *v == json!(Me::Me) {
                    return t!("access.you").to_owned();
                }
                let x = known.iter().find(|x| x.2 == *v);
                let gone = || t!("customer.not_visible").into();
                x.map_or_else(gone, |x| x.1.clone())
            };
            let names: Vec<_> = held.iter().map(name).collect();
            (!held.is_empty()).then(|| Part {
                menu,
                name: match &*part {
                    "step" => names.join(", "),
                    _ => format!("{title}: {}", names.join(", ")),
                },
                rest: f.with(&part, vec![]),
            })
        };
        all.filter_map(chip).collect()
    }

    // ── Pipelines and their stages ─────────────────────────────────────────

    /// The pipeline whose stages divide the list: the one somebody chose, or the one the filter needs.
    pub fn crm_line(&self) -> Option<&Rec<Pipeline>> {
        let here = &self.crm.lists;
        let asked = here
            .filter
            .list
            .as_ref()
            .and_then(|f| f.stages.as_ref()?.first());
        let has = |p: &&Rec<Pipeline>| p.stages.iter().any(|x| Some(&x.id) == asked);
        let chosen = |p: &&Rec<Pipeline>| Some(p.is.id) == here.line;
        let all = || self.db.open_pipelines();
        all()
            .find(has)
            .or_else(|| all().find(chosen))
            .or_else(|| all().next())
    }
    /// A stage without customers still stands in the whole list: somebody just made it, or wants to
    /// put the first one there.
    pub fn stays_empty(&self, g: &Group) -> bool {
        let Group::Stage(id) = g else { return false };
        let whole = self.crm_tab() == Tab::All && self.asked().is_empty();
        let named = self.crm.lists.naming.as_ref();
        let stage = self.db.stage(id).filter(|_| self.crm_project().is_none());
        named.is_some_and(|(x, _)| x.to_string() == *id)
            || whole && stage.is_some_and(|x| x.kind == StageKind::Open)
    }
    /// What can be changed about a stage, for the head of its group.
    pub fn stage_rows(&self, stage: &str) -> Vec<MenuItem> {
        let line = |p: &&Rec<Pipeline>| p.stages.iter().any(|x| x.id.to_string() == stage);
        let line = self.db.open_pipelines().find(line);
        let Some((line, x)) = line
            .zip(self.db.stage(stage))
            .filter(|_| self.db.is_admin())
        else {
            return vec![];
        };
        let mut out = vec![MenuItem::new(
            &icons::PEN,
            t!("crm_stage.rename"),
            Do::Name(x.id),
        )];
        if x.kind == StageKind::Open {
            out.push(MenuItem::new(
                &icons::PLUS,
                t!("crm_stage.before"),
                Do::Stage(x.id, 0),
            ));
            out.push(MenuItem::new(
                &icons::PLUS,
                t!("crm_stage.after"),
                Do::Stage(x.id, 1),
            ));
        }
        // A pipeline always needs one that is open, the one that is won and one that is lost.
        if line.stages.iter().filter(|y| y.kind == x.kind).count() > 1 {
            out.push(MenuItem::new(
                &icons::X,
                t!("crm_stage.remove"),
                Do::Drop(x.id, None),
            ));
        }
        out
    }
    fn save_stages(
        &mut self,
        msg: String,
        of: Id,
        change: impl FnOnce(&mut Vec<DealStage>),
        to: Option<(Id, Id)>,
    ) {
        let has = |p: &&Rec<Pipeline>| p.stages.iter().any(|x| x.id == of);
        let Some(line) = self.db.open_pipelines().find(has) else {
            return;
        };
        let (id, mut stages) = (line.is.id.to_string(), line.stages.to_vec());
        change(&mut stages);
        if stages == *line.stages {
            return;
        }
        let mut patch = json!({ "stages": stages });
        if let Some((from, to)) = to {
            patch["moved"] = json!({ from.to_string(): to });
        }
        self.save_setup(msg, SetUp::Pipeline, &id, patch);
    }
    pub(super) fn stage_act(&mut self, act: Do) {
        match act {
            Do::Line(None) => {
                let now = self.crm_line().map(|p| p.is.id);
                let all = self.db.open_pipelines();
                let items: Vec<_> = all
                    .map(|p| {
                        MenuItem::new(Glyph::None, p.name.to_string(), Do::Line(Some(p.is.id)))
                            .on(now == Some(p.is.id))
                    })
                    .collect();
                self.menu(
                    About::Nothing,
                    t!("crm_rules.pipeline"),
                    "crm-pipeline",
                    items,
                );
            }
            Do::Line(to) => {
                self.crm.lists.line = to;
                let kept = self.crm.lists.filter.with("stages", vec![]);
                self.narrow_customers(kept);
            }
            Do::Name(id) => {
                let name = self.db.stage(&id.to_string()).map(|x| x.name.to_string());
                let Some(name) = name else { return };
                self.crm.lists.naming = Some((id, TextEdit::new(name)));
                self.crm.focus = Some("crm-stage".into());
            }
            Do::Named => {
                let Some((id, edit)) = self.crm.lists.naming.take() else {
                    return;
                };
                let name: String = edit.text.trim().chars().take(60).collect();
                let Some(name) = Short::new(&name).filter(|x| !x.is_empty()) else {
                    return;
                };
                let msg = t!("crm_stage.renamed", name = name.to_string());
                let new = |all: &mut Vec<DealStage>| {
                    for x in all.iter_mut().filter(|x| x.id == id) {
                        x.name.clone_from(&name);
                    }
                };
                self.save_stages(msg, id, new, None);
            }
            Do::Stage(beside, after) => {
                let id = uuid::Uuid::new_v4();
                let new = DealStage {
                    id,
                    name: Short::new(t!("crm_stage.new")).unwrap_or_default(),
                    kind: StageKind::Open,
                };
                let put = |all: &mut Vec<DealStage>| {
                    if let Some(n) = all.iter().position(|x| x.id == beside) {
                        all.insert(n + after, new);
                    }
                };
                self.save_stages(t!("crm_stage.added").into(), beside, put, None);
                // Without a name of its own it keeps the one it has.
                self.stage_act(Do::Name(id));
                if let Some((_, edit)) = &mut self.crm.lists.naming {
                    *edit = TextEdit::default();
                }
            }
            Do::Drop(id, to) => {
                let old = self.db.stage(&id.to_string());
                let Some(old) = old.map(|x| x.name.to_string()) else {
                    return;
                };
                let filled = self.db.deals.iter().any(|d| d.stage == id);
                if filled && to.is_none() {
                    let all = self.db.pipelines.iter().map(|p| &p.is.stages);
                    let all = all.filter(|all| all.iter().any(|x| x.id == id));
                    let items: Vec<_> = all
                        .flatten()
                        .filter(|x| x.id != id)
                        .map(|x| {
                            MenuItem::new(
                                stage_glyph(&self.db, x),
                                x.name.to_string(),
                                Do::Drop(id, Some(x.id)),
                            )
                        })
                        .collect();
                    let at = if self.is_board() { "col" } else { "group" };
                    let group = format!("{at}-{}", Group::Stage(id.to_string()).key());
                    let title = t!("crm_stage.where_to", name = old);
                    return self.menu(About::Nothing, &title, &group, items);
                }
                let msg = t!("crm_stage.removed", name = old);
                self.save_stages(
                    msg,
                    id,
                    |all| all.retain(|x| x.id != id),
                    to.map(|to| (id, to)),
                );
            }
            _ => {}
        }
    }

    /// A field that everybody has from now on. "Till: counter, tablet" says what there is to choose,
    /// and of every other name it is asked what it holds.
    pub(super) fn new_field(&mut self, on: &RecordId, typed: &str) {
        let (name, list) = typed.split_once(':').unwrap_or((typed, ""));
        let name = name.trim();
        let options = list.split(',').map(str::trim).filter(|x| !x.is_empty());
        let options: Vec<String> = options.map(Into::into).collect();
        if !options.is_empty() {
            return self.make_field(on, name, FieldType::Choice, &options);
        }
        let types = [
            (FieldType::Text, t!("crm_field.text")),
            (FieldType::Number, t!("crm_field.number")),
            (FieldType::Date, t!("crm_field.date")),
            (FieldType::Yesno, t!("crm_field.yesno")),
            (FieldType::Choice, t!("crm_field.choice")),
        ];
        let items = types.map(|(of, text)| {
            MenuItem::new(
                Glyph::None,
                text,
                crm_record::Do::Field(on.clone(), name.into(), of),
            )
        });
        let title = t!("crm_field.holds", name = name);
        self.menu(About::Nothing, &title, "prop-more", items.into());
    }
    pub(super) fn make_field(
        &mut self,
        on: &RecordId,
        name: &str,
        of: FieldType,
        options: &[String],
    ) {
        let key = zack_proto::crm_columns::key;
        let taken = |k: &String| {
            self.db
                .fields
                .iter()
                .any(|f| f.of == on.kind && *f.key == **k)
        };
        let Some(new) = key(name).filter(|k| !taken(k)) else {
            return self.warn(t!("crm_field.taken"), ToastAct::None);
        };
        let options = options
            .iter()
            .filter_map(|x| Some(json!({"key": key(x)?, "name": x})));
        let options: Vec<Value> = options.collect();
        let last = self
            .db
            .fields
            .iter()
            .map(|f| f.position)
            .fold(0.0, f64::max);
        let mut field = json!({"of": on.kind, "key": new, "name": name, "type": of,
            "position": last + 1.0, "archived": false});
        if !options.is_empty() {
            field["options"] = json!(options);
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.save_setup(t!("crm_field.added", name = name), SetUp::Field, &id, field);
        let edit = crm_record::Do::Edit(on.clone(), format!("fields.{new}"));
        self.apply(edit.into());
    }

    // ── What stands behind the three dots, and the archive ─────────────────

    pub(super) fn customers_menu(&mut self) {
        let mut items = vec![MenuItem::new(
            &icons::ARROWDOWN,
            t!("crm_bring.import"),
            Act::Go(Screen::CrmImport),
        )];
        if self.crm_mail().is_some() {
            items.push(MenuItem::new(
                &icons::COPY,
                t!("crm_table.send_mails_along"),
                Do::Mail,
            ));
        }
        items.push(MenuItem::new(
            &icons::ARCHIVE,
            t!("projects.archive"),
            Do::Tab(Tab::Archive),
        ));
        self.menu(About::Nothing, t!("crm_app.customers"), "crm-more", items);
    }
    /// The address that puts a mail to its customer.
    pub(super) fn crm_mail(&self) -> Option<String> {
        self.db.crm_settings.first().and_then(|x| x.mail.clone())
    }
    /// Whoever is away, one for each customer: with a firm come its people and its deals.
    pub fn customers_away(&self) -> Vec<(RecordId, String)> {
        let away = &self.db.customers_away;
        let gone = |id: &str| away.iter().any(|x| x.at.id == id);
        let alone = |x: &&Away| !x.with.iter().any(|id| gone(id));
        away.iter()
            .filter(alone)
            .map(|x| (x.at.clone(), x.name.clone()))
            .collect()
    }
    pub(super) fn bring_customer_back(&mut self, id: &str) {
        let away = &self.db.customers_away;
        let all = away
            .iter()
            .filter(|x| x.at.id == id || x.with.iter().any(|w| w == id));
        let all: Vec<Away> = all.cloned().collect();
        let Some(name) = all.iter().find(|x| x.at.id == id).map(|x| x.name.clone()) else {
            return;
        };
        self.bring_records_back(t!("crm_table.is_back", name = name), all);
    }
}
/// What a customer says in an own field: the deal, the firm and the people each have some.
fn said<'a>(c: &'a Customer, key: &str) -> Vec<&'a FieldValue> {
    let deal = c.deal.and_then(|d| d.fields.as_ref());
    let firm = c.firm.and_then(|f| f.fields.as_ref());
    let people = c.people.iter().map(|p| &p.fields);
    let all = deal.into_iter().chain(firm).chain(people);
    all.filter_map(|x| x.get(key)).collect()
}
