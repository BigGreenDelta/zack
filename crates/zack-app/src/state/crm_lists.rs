//! The customers of a team by stage, as a list and as a board, and the one line that adds one.
use super::crm::Field;
use super::crm_field::{is_empty, name as field_name, patch, stage_glyph, value as value_of};
use super::crm_merge::plain_company;
use super::*;
use crate::table::Memo;
use rune::{Key, KeyEvent};
use serde::{Deserialize, Serialize};
use zack_proto::crm_fields::{self, Holds, Known};
use zack_proto::rules::fold;

#[derive(Clone, Debug)]
pub enum Do {
    /// Shows them as cards, or as a list.
    Board(bool),
    /// A menu with the values of a field, for one record or several.
    Ask(&'static str, Vec<RecordId>),
    Set(&'static str, Vec<RecordId>, Value),
    Add,
    /// Although somebody with this name is there.
    AddAnyway,
    /// A deal was dropped on a stage.
    Drop(String, String),
    /// The card under the cursor goes this many columns on.
    Step(i32),
    Fold(String),
}
fn act_of(act: Do) -> Act {
    Act::Crm(CrmAct::Lists(act))
}
/// How somebody looks at the customers, remembered on this computer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    board: bool,
    /// Groups that are not as they are at first: what is over, and what has no stage, stands folded.
    turned: BTreeSet<String>,
}
/// What this module remembers.
#[derive(Default)]
pub struct Local {
    kept: Kept,
    list: Memo<Vec<Group>>,
    pub add: TextEdit,
    /// Who the typed line would add once more. True: beyond doubt.
    pub already: Option<(RecordId, bool)>,
    /// The ID of the row under the cursor, and its place for when it goes away.
    cur: String,
    place: usize,
    /// The stage a card is held over.
    pub aim: Option<String>,
}
/// Everybody in one stage. The key is empty for those that have none.
pub struct Group {
    pub key: String,
    pub rows: Vec<RecordId>,
}
/// The open task about a record that is due first.
pub fn next_task<'a>(db: &'a Db, id: &str) -> Option<&'a Issue> {
    let open = |i: &&Issue| !matches!(i.stored, Stored::Done | Stored::Canceled);
    db.tasks_of(id).into_iter().find(open)
}

// ── What a list shows ──────────────────────────────────────────────────────

impl State {
    /// Every open deal in its stage. Then the companies without a deal, and the people without either.
    /// Worked out again only when something of it changed.
    pub fn crm_list(&self) -> Arc<Vec<Group>> {
        let db = &self.db;
        let project = self.crm_project().map_or(0, |p| {
            let mut h = std::hash::DefaultHasher::new();
            std::hash::Hash::hash(p, &mut h);
            std::hash::Hasher::finish(&h)
        });
        let turns = [
            db.contacts.turn(),
            db.companies.turn(),
            db.deals.turn(),
            db.pipelines.turn(),
            db.issues.turn(),
            project,
        ];
        self.crm.lists.list.get(turns, || self.work_out())
    }
    fn work_out(&self) -> Vec<Group> {
        let db = &self.db;
        let here = |own: Option<crate::model::Id>, people: &[&Contact]| match self.crm_project() {
            None => true,
            Some(p) => {
                own.is_some_and(|id| wire_id(&db.lasting_project(p)) == id)
                    || people.iter().any(|c| c.project == p)
            }
        };
        let stages = db.open_pipelines().flat_map(|p| &p.is.stages);
        let mut all: Vec<(String, Vec<(&str, RecordId)>)> =
            stages.map(|x| (x.id.to_string(), vec![])).collect();
        all.push((String::new(), vec![]));
        for d in db.deals.iter() {
            let people = d.contacts.iter().flatten();
            let people: Vec<_> = people.filter_map(|c| db.contact(&c.to_string())).collect();
            if here(d.is.project, &people) {
                let stage = d.stage.to_string();
                let at = all.iter().position(|g| g.0 == stage);
                let at = at.unwrap_or(all.len() - 1);
                all[at]
                    .1
                    .push((&*d.name, RecordId::new(CrmKind::Deal, &*d.id)));
            }
        }
        let without = &mut all.last_mut().expect("the last group has no stage").1;
        for c in db
            .companies
            .iter()
            .filter(|c| db.deals_of(&c.id).is_empty())
        {
            if here(None, &db.people_of(&c.id)) {
                without.push((&c.name, RecordId::new(CrmKind::Company, &*c.id)));
            }
        }
        for c in db.contacts.iter() {
            // Whoever is in a company one can see stands there with it.
            if c.companies.iter().any(|id| db.company(id).is_some()) {
                continue;
            }
            if here(None, &[c]) && db.deals_of(&c.id).is_empty() {
                without.push((&c.name, RecordId::new(CrmKind::Contact, &*c.id)));
            }
        }
        // What is due first stands first, and what nobody has planned anything for stands last.
        let next = |r: &RecordId| match next_task(db, &r.id) {
            Some(i) => i.due.as_ref().map_or(i32::MAX - 1, |d| d.day),
            None => i32::MAX,
        };
        let group = |(key, mut rows): (String, Vec<(&str, RecordId)>)| {
            rows.sort_by_cached_key(|(name, r)| (next(r), name.to_lowercase()));
            let rows = rows.into_iter().map(|r| r.1).collect();
            Group { key, rows }
        };
        let mut all: Vec<_> = all.into_iter().map(group).collect();
        all.pop_if(|g| g.rows.is_empty());
        all
    }
    pub fn crm_stage(&self, key: &str) -> Option<&DealStage> {
        let mut all = self.db.pipelines.iter().flat_map(|p| &p.is.stages);
        all.find(|x| x.id.to_string() == key)
    }
    pub fn crm_board(&self) -> bool {
        self.crm.lists.kept.board
    }
    pub fn crm_folded(&self, key: &str) -> bool {
        let turned = self.crm.lists.kept.turned.contains(key);
        let folds = match self.crm_stage(key) {
            Some(x) => x.kind != StageKind::Open,
            // Where nobody has a deal, this is the whole list.
            None => self
                .crm_list()
                .iter()
                .any(|g| !g.key.is_empty() && !g.rows.is_empty()),
        };
        folds != turned
    }
    pub fn crm_cur(&self) -> &str {
        &self.crm.lists.cur
    }
    /// The cursor goes to a row, by the pointer or by a key.
    pub(crate) fn crm_go_to(&mut self, id: &str) {
        self.crm.lists.cur = id.into();
    }
    /// This one opens. If it has a row, the cursor goes along, and so it stays in sight.
    pub(super) fn crm_shows(&mut self, r: &RecordId) {
        if self.crm_rows().contains(r) {
            self.crm_go_to(&r.id);
        }
    }
    /// The rows one can see, as they stand on screen.
    fn crm_rows(&self) -> Vec<RecordId> {
        let list = self.crm_list();
        let open = list.iter().filter(|g| !self.crm_folded(&g.key));
        open.flat_map(|g| &g.rows).cloned().collect()
    }
    /// One word for the file with what this computer remembers.
    pub(super) fn crm_lists_word(&self) -> Option<String> {
        let kept = &self.crm.lists.kept;
        let some = kept.board || !kept.turned.is_empty();
        let text = serde_json::to_string(kept).ok().filter(|_| some)?;
        Some(format!("crm-lists:{text}"))
    }
    pub(super) fn read_crm_lists(&mut self, word: &str) {
        self.crm.lists.kept = serde_json::from_str(word).unwrap_or_default();
    }
}

// ── What somebody does ─────────────────────────────────────────────────────

pub(super) fn act(s: &mut State, act: Do) {
    match act {
        Do::Board(board) => {
            s.crm.lists.kept.board = board;
            s.save_prefs();
        }
        Do::Ask(field, all) => {
            let items = value_items(s, field, &all);
            let own = all.first().map(|r| r.kind).unwrap_or(CrmKind::Contact);
            let title = crm_fields::find(own, field, &[]);
            let mut title = title.map_or("", |f| field_name(&f)).to_owned();
            let about = match &all[..] {
                [one] => {
                    let name = s.db.record_name(one).unwrap_or_default();
                    title = format!("{title}, {name}");
                    About::Record(one.clone(), field)
                }
                _ => About::Nothing,
            };
            let anchor = row(s).unwrap_or_default();
            s.menu(about, &title, &anchor, items);
        }
        Do::Set(field, all, value) => set(s, field, all, value),
        Do::Add => add_typed(s, false),
        Do::AddAnyway => add_typed(s, true),
        Do::Drop(id, stage) => drop_on(s, &id, &stage),
        Do::Step(by) => {
            let list = s.crm_list();
            let at = list
                .iter()
                .position(|g| g.rows.iter().any(|r| r.id == s.crm_cur()));
            let to = at.and_then(|at| list.get(at.checked_add_signed(by as isize)?));
            if let Some(to) = to.filter(|_| s.crm_board()) {
                let cur = s.crm_cur().to_owned();
                drop_on(s, &cur, &to.key);
            }
        }
        Do::Fold(key) => {
            let turned = &mut s.crm.lists.kept.turned;
            if !turned.remove(&key) {
                turned.insert(key);
            }
            s.save_prefs();
            follow(s);
        }
    }
}
fn drop_on(s: &mut State, id: &str, stage: &str) {
    s.crm.lists.aim = None;
    let r = RecordId::new(CrmKind::Deal, id);
    let to = s.crm_stage(stage).map(|x| (x.id, x.kind));
    let Some((to, kind)) = to.filter(|to| s.db.deal(id).is_some_and(|d| d.stage != to.0)) else {
        return;
    };
    s.to_stage(&r, to);
    if kind != StageKind::Won && s.db.deal(id).is_some_and(|d| d.stage == to) {
        s.sound(Sound::Drop);
    }
    follow(s);
}
fn value_items(s: &State, field: &'static str, all: &[RecordId]) -> Vec<MenuItem> {
    let Some(first) = all.first() else {
        return vec![];
    };
    if field == "stage" {
        // Deals stay in their pipeline. Another one is a field of its own.
        let d = s.db.deal(&first.id);
        let line = d.and_then(|d| s.db.pipeline(&d.pipeline));
        let item = |x: &DealStage| MenuItem {
            glyph: stage_glyph(x.kind, x.probability),
            text: x.name.to_string(),
            on: d.is_some_and(|d| d.stage == x.id),
            act: act_of(Do::Set(field, all.to_vec(), json!(x.id))),
        };
        let all = line.into_iter().flat_map(|p| &p.is.stages);
        return all.map(item).collect();
    }
    let Some(known) = crm_fields::find(first.kind, field, &[]) else {
        return vec![];
    };
    let now: Vec<Value> = all
        .iter()
        .map(|r| value_of(&s.record_data(r).unwrap_or_default(), field).clone())
        .collect();
    let has = |v: &Value, now: &Value| match now {
        Value::Array(all) => all.contains(v),
        now => now == v,
    };
    // Something to take away is offered only if there is something.
    let some = now.iter().find(|v| !is_empty(v)).cloned();
    let private = all.iter().any(|r| s.is_private(r));
    let offers = s.field_choices(&known, &some.unwrap_or_default(), private);
    let item = |c: crm_field::Choice| MenuItem {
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
    let Some(of) = all.first().map(|r| r.kind) else {
        return;
    };
    if field == "stage" {
        if let ([one], Ok(to)) = (&all[..], serde_json::from_value(value)) {
            s.to_stage(one, to);
        }
        return;
    }
    let Some(known) = crm_fields::find(of, field, &[]) else {
        return;
    };
    let msg = changed_words(s, &known, &all);
    let now = |r: &RecordId| value_of(&s.record_data(r).unwrap_or_default(), field).clone();
    let list = |v: Value| v.as_array().cloned().unwrap_or_default();
    // One of several comes to all of them, unless all have it. Then it goes.
    let plural = matches!(known.holds(), Holds::Many(_) | Holds::Choices) && !value.is_array();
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

// ── A new one ──────────────────────────────────────────────────────────────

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
    /// What a typed line makes: first the company it names, if nobody knows it yet, then the person.
    /// `made` are the companies of the lines before this one: their names and IDs.
    fn read_new(
        &self,
        line: &str,
        made: &mut Vec<(String, String)>,
    ) -> Option<Vec<(CrmKind, Value)>> {
        let owner = self.me_id();
        let mut all = vec![];
        let l = contacts::read_line(line);
        if l.name.trim().is_empty() {
            return None;
        }
        let some = |t: &str| (!t.is_empty()).then(|| t.to_owned());
        let host = l.email.split_once('@').map(|m| m.1.to_lowercase());
        let at_work = host.as_deref().and_then(|h| self.company_at(h));
        let known = made.iter().find(|m| m.0 == plain_company(&l.company));
        let company = match (known, self.company_called(&l.company)) {
            _ if l.company.is_empty() => at_work.map(|c| c.id.clone()),
            (Some(m), _) => Some(m.1.clone()),
            (_, Some(c)) => Some(c.id.clone()),
            _ => {
                let id = uuid::Uuid::new_v4().to_string();
                made.push((plain_company(&l.company), id.clone()));
                let host = host.filter(|h| !is_free_mail(h) && at_work.is_none());
                let new = json!({"id": id, "name": l.company, "domain": host, "owner": owner});
                all.push((CrmKind::Company, new));
                Some(id)
            }
        };
        let data = json!({"name": l.name, "email": some(&l.email), "companies": company.map(|c| [c]),
            "phone": some(&l.phone), "role": some(&l.rest.join(", ")), "owner": owner});
        all.push((CrmKind::Contact, data));
        Some(all)
    }
    /// Whoever the typed line means is there already. True: beyond doubt, by the address.
    fn known_already(&self, line: &str) -> Option<(RecordId, bool)> {
        let line = line.trim();
        if line.is_empty() || line.contains('\n') {
            return None;
        }
        let l = contacts::read_line(line);
        let mail = |c: &Contact| {
            let mut all = std::iter::once(&c.email).chain(&c.emails);
            !l.email.is_empty() && all.any(|m| m.eq_ignore_ascii_case(&l.email))
        };
        let named = fold(&l.name);
        // Somebody with another address is another person.
        let name =
            |c: &Contact| (l.email.is_empty() || c.email.is_empty()) && fold(&c.name) == named;
        let all = || self.db.contacts.iter();
        let found = all().find(|c| mail(c)).map(|c| (c, true));
        let found = found.or_else(|| Some((all().find(|c| name(c))?, false)));
        found.map(|(c, sure)| (RecordId::new(CrmKind::Contact, &*c.id), sure))
    }
    pub(crate) fn crm_add_typed(&mut self) {
        self.crm.lists.already = self.known_already(&self.crm.lists.add.text);
    }
}
fn add_typed(s: &mut State, anyway: bool) {
    let project = s.crm_project().map(|p| s.db.lasting_project(p));
    if let Some((on, _)) = s.crm.lists.already.clone().filter(|_| !anyway) {
        s.crm.lists.add = TextEdit::default();
        s.crm.lists.already = None;
        // Somebody of the whole list, who belongs to no project yet, comes into this one.
        let free = s.db.contact(&on.id).filter(|c| c.project.is_empty());
        if let Some(name) = free.map(|c| contacts::brief(&c.name))
            && let Some(project) = project
        {
            let msg = t!("contacts.added", name = name);
            s.save_record(msg, &on, json!({ "project": project }), None);
        }
        return s.crm(CrmAct::Open(on));
    }
    let text = s.crm.lists.add.text.clone();
    let mut made = vec![];
    let mut all: Vec<(CrmKind, Value)> = vec![];
    for line in text.lines() {
        all.extend(s.read_new(line, &mut made).into_iter().flatten());
    }
    s.crm.focus = Some("crm-line".into());
    let people = all.iter_mut().filter(|n| n.0 == CrmKind::Contact);
    let mut names = vec![];
    for (_, data) in people {
        data["project"] = json!(project);
        names.push(data["name"].as_str().unwrap_or_default().to_owned());
    }
    if names.is_empty() {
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
    let msg = match &names[..] {
        [name] => t!("contacts.added", name = contacts::brief(name)),
        names => tn!("crm_table.added_many", names.len()),
    };
    let new = s.new_records(msg, all);
    // Somebody new is seen, also in a group that was folded.
    let list = s.crm_list();
    let of = |r: &RecordId| match s.db.contact(&r.id).and_then(|c| c.companies.first()) {
        Some(c) => c.to_string(),
        None => r.id.to_string(),
    };
    let row = new.last().map(of).unwrap_or_default();
    let group = list.iter().find(|g| g.rows.iter().any(|r| r.id == row));
    if let Some(key) = group.map(|g| &g.key).filter(|key| s.crm_folded(key)) {
        act(s, Do::Fold(key.clone()));
    }
    s.crm_go_to(&row);
    follow(s);
}

// ── What the frame asks ────────────────────────────────────────────────────

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    follow(s);
}
/// What else can be done with these records, for Cmd K, a right-click and the keys.
pub(crate) fn rows(all: &[RecordId]) -> Vec<actions::Row> {
    let Some(of) = all.first().map(|r| r.kind).filter(|k| *k != CrmKind::Task) else {
        return vec![];
    };
    let row = |icon, keys, field| {
        let known = crm_fields::find(of, field, &[])?;
        Some(actions::Row {
            glyph: Glyph::Icon(icon),
            name: field_name(&known).into(),
            keys,
            also: "",
            group: 1,
            act: act_of(Do::Ask(field, all.to_vec())),
        })
    };
    let all = [
        row(&icons::DEAL, "S", "stage"),
        row(&icons::USER, "A", "owner"),
        row(&icons::TAG, "L", "labels"),
        row(&icons::PROJECT, "", "project"),
        row(&icons::LOCK, "", "scope"),
    ];
    all.into_iter().flatten().collect()
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if s.crm_screen() != Screen::Customers {
        return;
    }
    let gone = |r: &RecordId| s.db.record_name(r).is_none();
    if s.crm.lists.already.as_ref().is_some_and(|(r, _)| gone(r)) {
        s.crm.lists.already = None;
    }
    // A cursor whose row went away stays at its place in the list.
    let order = s.crm_rows();
    match order.iter().position(|r| r.id == s.crm_cur()) {
        Some(at) => s.crm.lists.place = at,
        None => {
            let at = s.crm.lists.place.min(order.len().saturating_sub(1));
            let id = order.get(at).map_or(String::new(), |r| r.id.to_string());
            s.crm_go_to(&id);
        }
    }
}
/// The key of the row under the cursor, so that it stays in sight.
pub(super) fn row(s: &State) -> Option<String> {
    let cur = s.crm_cur();
    (!cur.is_empty()).then(|| format!("crm-{cur}"))
}
/// What a command is about: the row under the cursor.
pub(super) fn meant(s: &State) -> Option<On> {
    let all = s.crm_rows().into_iter();
    let one = all.into_iter().find(|r| r.id == s.crm_cur())?;
    Some(On::Records(vec![one]))
}
/// The scroll panes around that row, from the outside in.
pub(super) fn panes(s: &State) -> Vec<String> {
    if !s.crm_board() {
        return vec!["crm-list".into()];
    }
    let list = s.crm_list();
    let mine = |g: &&Group| g.rows.iter().any(|r| r.id == s.crm_cur());
    let mine = list.iter().find(mine);
    let mine = mine.map(|g| format!("crm-cards-{}", g.key));
    std::iter::once("crm-board".into()).chain(mine).collect()
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    vec![("crm-line", "", s.crm.lists.add.focused)]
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
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    if typing {
        let down = matches!(e.key, Key::Down) && !e.mods.shift;
        if down && s.crm.lists.add.focused {
            tx.instant();
            tx.blur();
            return true;
        }
        return false;
    }
    let order = s.crm_rows();
    let place = |id: &str| order.iter().position(|r| r.id == id);
    // What is open goes on from where it is, wherever the pointer went meanwhile.
    let open = s.record().and_then(|r| place(&r.id));
    let at = open.or_else(|| place(s.crm_cur()));
    let step = |by: i32| {
        let next = at.map_or(0, |n| n as i32 + by);
        order.get(next.clamp(0, (order.len() as i32 - 1).max(0)) as usize)
    };
    let beside = s.record().is_some();
    let to = match &e.key {
        Key::Down => step(1),
        Key::Up => step(-1),
        Key::Text(t) if matches!(&**t, "j" | "J") => step(1),
        Key::Text(t) if matches!(&**t, "k" | "K") => step(-1),
        Key::Left | Key::Right if s.crm_board() => {
            let list = s.crm_list();
            let open = list
                .iter()
                .filter(|g| !s.crm_folded(&g.key) && !g.rows.is_empty());
            let open: Vec<_> = open.collect();
            let has = |g: &&Group| g.rows.iter().any(|r| r.id == s.crm_cur());
            let by = if e.key == Key::Left { -1 } else { 1 };
            let at = open.iter().position(has).unwrap_or(0);
            let to = at.checked_add_signed(by).and_then(|n| open.get(n));
            let to = to.map(|g| g.rows[0].clone());
            return to.is_none_or(|to| go_on(s, to, beside, tx));
        }
        Key::Text(t) if matches!(&**t, "n" | "N") => {
            s.pointer = false;
            tx.instant();
            s.run(Act::Crm(CrmAct::Add), tx);
            return true;
        }
        Key::Enter if !beside => {
            let Some(on) = at.map(|at| order[at].clone()) else {
                return true;
            };
            s.row_key(tx, |s, tx| s.run(Act::Crm(CrmAct::Open(on)), tx));
            return true;
        }
        _ => return false,
    };
    to.cloned().is_none_or(|to| go_on(s, to, beside, tx))
}
/// The cursor goes there. What is open beside the list goes with it.
fn go_on(s: &mut State, to: RecordId, open: bool, tx: &mut Tx) -> bool {
    s.pointer = false;
    s.crm_go_to(&to.id);
    follow(s);
    tx.scroll_into_view(format!("crm-{}", to.id));
    if open {
        s.run(Act::Crm(CrmAct::Open(to)), tx);
    }
    tx.instant();
    true
}
