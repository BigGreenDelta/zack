//! The frame around everything about customers: its screens, what they share, and the one place where
//! the window hands something to the module of a screen. Every module has the same few functions, so
//! nobody has to touch this file to fill a screen.
use super::*;
use crate::store::replacement;
use crate::sync::{No, Seen};
use rune::KeyEvent;
use zack_proto::Time as At;

pub(crate) type Field<'a> = (&'static str, &'a str, bool);
pub(crate) type Hit<'a> = &'a dyn Fn(&str) -> bool;

#[derive(Clone, Debug)]
pub enum CrmAct {
    /// Folds the group in the sidebar.
    Fold,
    /// What can be added, below the plus of that group.
    Menu,
    /// Goes to the list of this kind and starts a new one there.
    New(CrmKind),
    /// The page of a record. A task opens as the issue it is.
    Open(RecordId),
    /// The same beside the list.
    Peek(RecordId),
    /// Closes what is beside the list, or goes back from the page to where somebody came from.
    Close,
    /// Takes records away. They can come back with undo.
    Archive(Vec<RecordId>),
    Record(crm_record::Do),
    Lists(crm_lists::Do),
    Rules(crm_rules::Do),
    Tasks(crm_tasks::Do),
    Report(crm_report::Do),
    Setup(crm_setup::Do),
    Import(crm_import::Do),
    Merge(crm_merge::Do),
}
/// A dialog of one of the modules.
#[derive(Clone, Debug)]
pub enum Sheet {
    Record(crm_record::Sheet),
    Lists(crm_lists::Sheet),
    Rules(crm_rules::Sheet),
    Tasks(crm_tasks::Sheet),
    Report(crm_report::Sheet),
    Setup(crm_setup::Sheet),
    Import(crm_import::Sheet),
    Merge(crm_merge::Sheet),
}
/// The module that asked the server for something and gets the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    Record,
    Lists,
    Tasks,
    Report,
    Setup,
    Import,
    Merge,
}
/// What a team sets up for everybody. All four go to the server as one operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetUp {
    View,
    Field,
    Pipeline,
    Settings,
}
impl SetUp {
    pub fn op(self) -> &'static str {
        match self {
            SetUp::View => "crm.view",
            SetUp::Field => "crm.field",
            SetUp::Pipeline => "crm.pipeline",
            SetUp::Settings => "crm.settings",
        }
    }
}

/// What the screens about customers remember. Each module keeps its own part.
#[derive(Default)]
pub struct Crm {
    /// The group in the sidebar is closed.
    pub fold: bool,
    /// The record beside the list.
    pub peek: Option<RecordId>,
    /// The record that has the page.
    pub on: Option<RecordId>,
    /// The screen that page was opened from.
    from: Option<Screen>,
    /// The project, when it was opened from the contacts of one.
    from_project: Option<String>,
    /// The field that gets the caret after this step, by its key.
    pub focus: Option<String>,
    asked: HashMap<String, Asker>,
    pub record: crm_record::Local,
    pub lists: crm_lists::Local,
    pub rules: crm_rules::Local,
    pub tasks: crm_tasks::Local,
    pub report: crm_report::Local,
    pub setup: crm_setup::Local,
    pub import: crm_import::Local,
    pub merge: crm_merge::Local,
}

impl Screen {
    /// The screens about customers. Without that part of Zack none of them is there.
    pub fn crm(self) -> bool {
        matches!(
            self,
            Screen::Contacts
                | Screen::Companies
                | Screen::Deals
                | Screen::Tasks
                | Screen::Reports
                | Screen::Record
                | Screen::CrmSetup
                | Screen::CrmImport
                | Screen::CrmMerge
        )
    }
    /// The kind of record that a list shows.
    pub fn kind(self) -> Option<CrmKind> {
        Some(match self {
            Screen::Contacts => CrmKind::Contact,
            Screen::Companies => CrmKind::Company,
            Screen::Deals => CrmKind::Deal,
            Screen::Tasks => CrmKind::Task,
            _ => return None,
        })
    }
    pub fn list_of(kind: CrmKind) -> Self {
        match kind {
            CrmKind::Contact => Screen::Contacts,
            CrmKind::Company => Screen::Companies,
            CrmKind::Deal => Screen::Deals,
            CrmKind::Task => Screen::Tasks,
        }
    }
}

fn save_op(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => "contact.save",
        CrmKind::Company => "company.save",
        CrmKind::Deal => "deal.save",
        CrmKind::Task => "issue.update",
    }
}
fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl State {
    // ── Where somebody is ──────────────────────────────────────────────────

    /// The team uses this part, and the server knows it.
    pub fn has_crm(&self) -> bool {
        self.db.crm && !self.off(Part::Contacts)
    }
    /// The screen about customers that is shown. The contacts of a project are the list of contacts.
    pub fn crm_screen(&self) -> Screen {
        match self.on_contacts() && self.has_crm() {
            true => Screen::Contacts,
            false => self.screen,
        }
    }
    /// The project whose contacts are on screen.
    pub fn crm_project(&self) -> Option<&str> {
        let on = self.on_contacts() && self.has_crm();
        self.proj.as_deref().filter(|_| on)
    }
    pub fn on_crm(&self) -> bool {
        self.crm_screen().crm() && !self.team && !self.wall
    }
    /// The record beside the list, if a list is on screen.
    pub fn peeked(&self) -> Option<&RecordId> {
        let peek = self.crm.peek.as_ref()?;
        (self.on_crm() && self.crm_screen().kind().is_some()).then_some(peek)
    }
    /// The record on screen that a command is about: the one on its page, or beside the list.
    pub fn record(&self) -> Option<&RecordId> {
        match self.screen {
            Screen::Record => self.crm.on.as_ref(),
            _ => self.peeked(),
        }
    }
    /// A screen opened, by whatever way.
    pub(super) fn crm_went(&mut self) {
        if self.screen != Screen::Record {
            (self.crm.on, self.crm.from, self.crm.from_project) = (None, None, None);
        }
        self.crm.peek = None;
        match self.crm_screen() {
            Screen::Contacts | Screen::Companies | Screen::Deals => crm_lists::opened(self),
            Screen::Tasks => crm_tasks::opened(self),
            Screen::Reports => crm_report::opened(self),
            Screen::Record => crm_record::opened(self),
            Screen::CrmSetup => crm_setup::opened(self),
            Screen::CrmImport => crm_import::opened(self),
            Screen::CrmMerge => crm_merge::opened(self),
            _ => {}
        }
    }
    /// Why these screens cannot open. `None` when they can.
    pub(super) fn crm_shut(&self) -> Option<&'static str> {
        if self.off(Part::Contacts) {
            Some(t!("company.contacts_are_off"))
        } else {
            (!self.db.crm).then(|| t!("company.server_is_older"))
        }
    }

    pub(super) fn crm(&mut self, act: CrmAct) {
        match act {
            CrmAct::Fold => {
                self.crm.fold = !self.crm.fold;
                self.save_prefs();
            }
            CrmAct::Menu => {
                let new = |kind, glyph, text: &str| MenuItem {
                    glyph: Glyph::Icon(glyph),
                    text: text.into(),
                    on: false,
                    act: Act::Crm(CrmAct::New(kind)),
                };
                let items = vec![
                    new(CrmKind::Contact, &icons::USERS, t!("crm_app.new_contact")),
                    new(CrmKind::Company, &icons::COMPANY, t!("crm_app.new_company")),
                    new(CrmKind::Deal, &icons::DEAL, t!("crm_app.new_deal")),
                    new(CrmKind::Task, &icons::TASK, t!("crm_app.new_task")),
                ];
                self.menu(About::Nothing, "", "crm-add", items);
            }
            CrmAct::New(kind) => {
                let to = Screen::list_of(kind);
                if self.crm_screen() != to {
                    self.apply(Act::Go(to));
                }
                // The part is off, or the server does not know it.
                if self.crm_screen() != to {
                    return;
                }
                match kind {
                    CrmKind::Task => crm_tasks::add(self),
                    kind => crm_lists::add(self, kind),
                }
            }
            CrmAct::Open(r) if r.kind == CrmKind::Task => self.apply(Act::Open(r.id)),
            CrmAct::Open(r) => {
                if self.db.record_name(&r).is_none() {
                    return self.warn(t!("crm_app.it_is_gone"), ToastAct::None);
                }
                if self.crm_shut().is_some() {
                    return self.apply(Act::Go(Screen::Record));
                }
                // What was typed belongs to the record that was here until now.
                self.commit_inspector();
                // From one page to the next it still goes back to the list.
                if self.screen != Screen::Record {
                    self.crm.from = Some(self.screen);
                    self.crm.from_project = self.crm_project().map(String::from);
                }
                self.crm.on = Some(r);
                self.apply(Act::Go(Screen::Record));
            }
            CrmAct::Peek(r) => {
                if self.db.record_name(&r).is_some() {
                    self.commit_inspector();
                    self.open = None;
                    self.crm.peek = Some(r);
                    crm_record::opened(self);
                }
            }
            CrmAct::Close => {
                self.commit_inspector();
                if self.screen == Screen::Record {
                    let on = self.crm.on.clone();
                    let list = on.map_or(Screen::Contacts, |r| Screen::list_of(r.kind));
                    let (from, project) = (self.crm.from, self.crm.from_project.take());
                    match project.filter(|p| self.db.project(p).is_some()) {
                        Some(p) => {
                            self.apply(Act::OpenProject(p));
                            self.contact(ContactAct::Tab(true));
                        }
                        None => self.apply(Act::Go(from.unwrap_or(list))),
                    }
                } else {
                    self.crm.peek = None;
                }
            }
            CrmAct::Archive(all) => {
                let msg = match &all[..] {
                    [one] => {
                        let name = self.db.record_name(one).unwrap_or_default();
                        t!("contacts.removed", name = contacts::brief(name))
                    }
                    all => tn!("crm_app.records_removed", all.len()),
                };
                let gone = |r: &RecordId| all.contains(r);
                let left = self.screen == Screen::Record && self.crm.on.as_ref().is_some_and(gone);
                let away = json!({"archived": true});
                let all = all.iter().map(|r| (r.clone(), away.clone())).collect();
                self.save_records(msg, all);
                if left {
                    self.crm(CrmAct::Close);
                }
                self.crm_follow();
            }
            CrmAct::Record(act) => crm_record::act(self, act),
            CrmAct::Lists(act) => crm_lists::act(self, act),
            CrmAct::Rules(act) => crm_rules::act(self, act),
            CrmAct::Tasks(act) => crm_tasks::act(self, act),
            CrmAct::Report(act) => crm_report::act(self, act),
            CrmAct::Setup(act) => crm_setup::act(self, act),
            CrmAct::Import(act) => crm_import::act(self, act),
            CrmAct::Merge(act) => crm_merge::act(self, act),
        }
    }

    // ── What the window asks the modules ───────────────────────────────────

    /// A key on a screen about customers. True: it is used up. While somebody types in a field, only
    /// `typing` keys get here, before the field has them.
    pub(crate) fn crm_key(&mut self, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
        // What is open beside a list or on its page comes before the list.
        if self.record().is_some() && crm_record::key(self, e, typing, tx) {
            return true;
        }
        if crm_rules::key(self, e, typing, tx) {
            return true;
        }
        match self.crm_screen() {
            Screen::Contacts | Screen::Companies | Screen::Deals => {
                crm_lists::key(self, e, typing, tx)
            }
            Screen::Tasks => crm_tasks::key(self, e, typing, tx),
            Screen::Reports => crm_report::key(self, e, typing, tx),
            Screen::CrmSetup => crm_setup::key(self, e, typing, tx),
            Screen::CrmImport => crm_import::key(self, e, typing, tx),
            Screen::CrmMerge => crm_merge::key(self, e, typing, tx),
            _ => false,
        }
    }
    /// A key in a dialog of a module.
    pub(crate) fn sheet_key(&mut self, sheet: &Sheet, e: &KeyEvent, tx: &mut Tx) -> bool {
        match sheet {
            Sheet::Record(x) => crm_record::sheet_key(self, x, e, tx),
            Sheet::Lists(x) => crm_lists::sheet_key(self, x, e, tx),
            Sheet::Rules(x) => crm_rules::sheet_key(self, x, e, tx),
            Sheet::Tasks(x) => crm_tasks::sheet_key(self, x, e, tx),
            Sheet::Report(x) => crm_report::sheet_key(self, x, e, tx),
            Sheet::Setup(x) => crm_setup::sheet_key(self, x, e, tx),
            Sheet::Import(x) => crm_import::sheet_key(self, x, e, tx),
            Sheet::Merge(x) => crm_merge::sheet_key(self, x, e, tx),
        }
    }
    /// The text fields on screen, for the caret: a name, what it belongs to, and whether it is there.
    pub(super) fn crm_fields(&self) -> Vec<Field<'_>> {
        if !self.on_crm() {
            return vec![];
        }
        let mut all = match self.record() {
            Some(_) => crm_record::fields(self),
            None => vec![],
        };
        all.extend(crm_rules::fields(self));
        all.extend(match self.crm_screen() {
            Screen::Contacts | Screen::Companies | Screen::Deals => crm_lists::fields(self),
            Screen::Tasks => crm_tasks::fields(self),
            Screen::Reports => crm_report::fields(self),
            Screen::CrmSetup => crm_setup::fields(self),
            Screen::CrmImport => crm_import::fields(self),
            Screen::CrmMerge => crm_merge::fields(self),
            _ => vec![],
        });
        all
    }
    /// The caret stands in a field of the open dialog of a module.
    pub(super) fn sheet_writes(&self, sheet: &Sheet) -> bool {
        match sheet {
            Sheet::Record(x) => crm_record::writes(self, x),
            Sheet::Lists(x) => crm_lists::writes(self, x),
            Sheet::Rules(x) => crm_rules::writes(self, x),
            Sheet::Tasks(x) => crm_tasks::writes(self, x),
            Sheet::Report(x) => crm_report::writes(self, x),
            Sheet::Setup(x) => crm_setup::writes(self, x),
            Sheet::Import(x) => crm_import::writes(self, x),
            Sheet::Merge(x) => crm_merge::writes(self, x),
        }
    }
    /// Somebody leaves what they typed in: a field that is edited in place saves now.
    pub(super) fn crm_commit(&mut self) {
        if self.on_crm() {
            crm_record::commit(self);
            crm_lists::commit(self);
            crm_tasks::commit(self);
            crm_setup::commit(self);
        }
    }
    /// The key of the row under the cursor.
    pub(super) fn crm_row(&self) -> Option<String> {
        match self.crm_screen() {
            _ if !self.on_crm() => None,
            Screen::Contacts | Screen::Companies | Screen::Deals => crm_lists::row(self),
            Screen::Tasks => crm_tasks::row(self),
            _ => None,
        }
    }
    /// What a command is about: the record on screen, else what is selected or under the cursor.
    pub(crate) fn crm_meant(&self) -> Option<On> {
        if let Some(r) = self.record() {
            return Some(On::Records(vec![r.clone()]));
        }
        match self.crm_screen() {
            Screen::Contacts | Screen::Companies | Screen::Deals => crm_lists::meant(self),
            Screen::Tasks => crm_tasks::meant(self),
            _ => None,
        }
    }
    /// The scroll panes around that row, from the outside in.
    pub(super) fn crm_panes(&self) -> Vec<String> {
        match self.crm_screen() {
            Screen::Contacts | Screen::Companies | Screen::Deals => crm_lists::panes(self),
            Screen::Tasks => crm_tasks::panes(self),
            _ => vec![],
        }
    }
    /// A record with the names of the protocol. `None`: it is gone.
    pub fn record_data(&self, r: &RecordId) -> Option<Value> {
        let id = &r.id;
        Some(match r.kind {
            CrmKind::Contact => json!(self.db.contact(id)?.wire(&self.db)),
            CrmKind::Company => json!(self.db.company(id)?.is),
            CrmKind::Deal => json!(self.db.deal(id)?.is),
            CrmKind::Task => {
                let i = self.db.issue(id)?;
                let due = i.due.as_ref().map(|d| d.day);
                json!({"title": i.title, "assignee": i.who, "due_on": due, "task": i.task,
                    "due_time": i.due_time, "about": about(&i.about), "status": i.stored.wire()})
            }
        })
    }
    /// What a field of a record says now, for a menu that is about it.
    pub(super) fn record_field(&self, r: &RecordId, field: &str) -> Option<String> {
        let all = self.record_data(r)?;
        Some(crm_field::value(&all, field).to_string())
    }
    /// After a change here or news from the server: nobody stays on something that is gone, and every
    /// module looks at what it shows.
    pub(super) fn crm_follow(&mut self) {
        if self.screen.crm() && self.crm_shut().is_some() {
            // The words in a field wait with the drafts until the part is there again.
            return self.apply(Act::Go(Screen::Inbox));
        }
        let here = |db: &Db, r: &RecordId| db.record_name(r).is_some();
        let db = &self.db;
        self.crm.peek.take_if(|r| !here(db, r));
        if self.screen == Screen::Record && self.crm.on.as_ref().is_none_or(|r| !here(db, r)) {
            self.crm(CrmAct::Close);
        }
        crm_record::follow(self);
        crm_lists::follow(self);
        crm_rules::follow(self);
        crm_tasks::follow(self);
        crm_report::follow(self);
        crm_setup::follow(self);
        crm_import::follow(self);
        crm_merge::follow(self);
    }
    /// Text that is typed and not saved, by the module that has it. It outlives the window.
    pub(super) fn crm_drafts(&self) -> Value {
        let mut all = json!({
            "record": crm_record::draft(self),
            "lists": crm_lists::draft(self),
            "tasks": crm_tasks::draft(self),
            "setup": crm_setup::draft(self),
        });
        if let Some(all) = all.as_object_mut() {
            all.retain(|_, v| !v.is_null());
        }
        all
    }
    pub(super) fn crm_bring_back(&mut self, all: &Value) {
        let some = |v: &Value| (!v.is_null()).then(|| v.clone());
        if let Some(v) = some(&all["record"]) {
            crm_record::bring_back(self, v);
        }
        if let Some(v) = some(&all["lists"]) {
            crm_lists::bring_back(self, v);
        }
        if let Some(v) = some(&all["tasks"]) {
            crm_tasks::bring_back(self, v);
        }
        if let Some(v) = some(&all["setup"]) {
            crm_setup::bring_back(self, v);
        }
    }
    /// Companies and deals that match, the ones called `q` first. People have a group of their own.
    pub(super) fn crm_results(&self, q: &str, hit: Hit) -> Vec<(&'static str, Vec<PalItem>)> {
        if !self.has_crm() {
            return vec![];
        }
        let item = |kind, icon, id: &str, text: String| PalItem {
            glyph: Glyph::Icon(icon),
            text,
            number: String::new(),
            draft: false,
            keys: "",
            act: Act::Crm(CrmAct::Open(RecordId::new(kind, id))),
        };
        let first = |name: &str| !name.to_lowercase().starts_with(q);
        let mut companies: Vec<_> = self.db.companies.iter().collect();
        companies.retain(|c| hit(&c.name) || c.domain.as_ref().is_some_and(|d| hit(d)));
        companies.sort_by_cached_key(|c| first(&c.name));
        let companies = companies.into_iter().take(6);
        let companies = companies
            .map(|c| item(CrmKind::Company, &icons::COMPANY, &c.id, c.name.clone()))
            .collect();
        let mut deals: Vec<_> = self.db.deals.iter().filter(|d| hit(&d.name)).collect();
        deals.sort_by_cached_key(|d| first(&d.name));
        let deals = deals.into_iter().take(6);
        let deals = deals
            .map(|d| item(CrmKind::Deal, &icons::DEAL, &d.id, d.name.clone()))
            .collect();
        vec![
            (t!("crm_app.companies"), companies),
            (t!("crm_app.deals"), deals),
        ]
    }

    // ── Asking the server ──────────────────────────────────────────────────

    /// Asks the server something that no replica has. The answer comes to `answered` of the module,
    /// with the key that this returns. The sample has no server: there is nothing to wait for.
    pub fn crm_ask(&mut self, who: Asker, op: &'static str, input: Value) -> Option<String> {
        self.crm_ask_again(who, op, input, new_id())
    }
    /// The same with a key of before. A write that got no answer may have worked, and the same key
    /// never does it twice.
    pub fn crm_ask_again(
        &mut self,
        who: Asker,
        op: &'static str,
        input: Value,
        key: String,
    ) -> Option<String> {
        self.live.as_ref()?.ask(key.clone(), op, input);
        self.crm.asked.insert(key.clone(), who);
        Some(key)
    }
    pub(super) fn crm_answered(&mut self, key: &str, said: Result<Value, No>) {
        match self.crm.asked.remove(key) {
            Some(Asker::Record) => crm_record::answered(self, key, said),
            Some(Asker::Lists) => crm_lists::answered(self, key, said),
            Some(Asker::Tasks) => crm_tasks::answered(self, key, said),
            Some(Asker::Report) => crm_report::answered(self, key, said),
            Some(Asker::Setup) => crm_setup::answered(self, key, said),
            Some(Asker::Import) => crm_import::answered(self, key, said),
            Some(Asker::Merge) => crm_merge::answered(self, key, said),
            // Nobody waits for it any more.
            None => {}
        }
    }

    // ── Writing ────────────────────────────────────────────────────────────

    /// What the server knows of a record.
    fn record_known(&self, r: &RecordId) -> Remote {
        let rec = |id: &str, rev: &str| Remote {
            id: id.into(),
            rev: rev.into(),
        };
        let known = match r.kind {
            CrmKind::Contact => self.db.contact(&r.id).and_then(|c| c.remote.clone()),
            CrmKind::Company => self.db.company(&r.id).map(|c| rec(&c.id, &c.rev)),
            CrmKind::Deal => self.db.deal(&r.id).map(|d| rec(&d.id, &d.rev)),
            CrmKind::Task => self.db.issue(&r.id).and_then(|i| i.remote.clone()),
        };
        known.unwrap_or_else(|| rec(&r.id, "0"))
    }
    /// What an editor shows when somebody starts to type in it. Given to [`State::save_record`], a
    /// change of somebody else meanwhile is asked about and never written over.
    pub fn record_seen(&self, r: &RecordId) -> Option<Seen> {
        let id = &self.record_known(r).id;
        self.live.as_ref().map(|h| h.seen(save_op(r.kind), id))
    }
    /// Changes one record. `patch` holds only the fields that change, as the protocol names them.
    pub fn save_record(
        &mut self,
        msg: impl Into<String>,
        r: &RecordId,
        patch: Value,
        seen: Option<Seen>,
    ) {
        self.save_all(msg, vec![(r.clone(), patch, seen)]);
    }
    /// Changes several records, as one step to undo.
    pub fn save_records(&mut self, msg: impl Into<String>, all: Vec<(RecordId, Value)>) {
        let all = all.into_iter().map(|(r, patch)| (r, patch, None));
        self.save_all(msg, all.collect());
    }
    pub(super) fn save_all(
        &mut self,
        msg: impl Into<String>,
        all: Vec<(RecordId, Value, Option<Seen>)>,
    ) {
        let mut all = all;
        all.retain(|(r, patch, _)| {
            let some = patch.as_object().is_some_and(|p| !p.is_empty());
            some && self.db.record_name(r).is_some()
        });
        if all.is_empty() {
            return;
        }
        let now = self.now();
        // What the server knows of them is asked first: one that is archived is gone after the change.
        let known: Vec<Remote> = all.iter().map(|(r, ..)| self.record_known(r)).collect();
        self.change(msg, |db| {
            for (r, patch, _) in &all {
                patch_record(db, r, patch, now);
            }
        });
        for ((r, patch, seen), known) in all.into_iter().zip(known) {
            let known = Some(known).filter(|k| !k.id.is_empty());
            let patch = match r.kind {
                CrmKind::Task => json!({ "patch": patch }),
                _ => patch,
            };
            self.send_seen(save_op(r.kind), known, patch, seen);
        }
    }
    /// Makes records from the fields of the protocol, as one step to undo. A new contact and a new
    /// company belong to nobody unless `owner` says so. A deal starts in the first stage. One that
    /// another one of them points at brings its `id`.
    pub fn new_records(
        &mut self,
        msg: impl Into<String>,
        all: Vec<(CrmKind, Value)>,
    ) -> Vec<RecordId> {
        let now = self.now();
        let mut made = vec![];
        for (kind, mut data) in all.into_iter().filter(|n| n.0 != CrmKind::Task) {
            if kind == CrmKind::Deal {
                let first = self.db.open_pipelines().next();
                if data["pipeline"].is_null() {
                    data["pipeline"] = json!(first.map(|p| p.is.id));
                }
                let of = first.filter(|p| data["pipeline"] == json!(p.is.id));
                if data["stage"].is_null()
                    && let Some(stage) = of.and_then(|p| p.stages.first())
                {
                    data["stage"] = json!(stage.id);
                }
                if data["currency"].is_null() {
                    data["currency"] = json!(self.db.currency());
                }
            }
            data["archived"] = json!(false);
            if data["scope"].is_null() {
                data["scope"] = json!("workspace");
            }
            if let Some(data) = data.as_object_mut() {
                data.retain(|_, v| !v.is_null());
            }
            let id = data["id"].as_str().map_or_else(new_id, str::to_owned);
            if let Some(data) = data.as_object_mut() {
                data.remove("id");
            }
            made.push((RecordId::new(kind, id), data));
        }
        self.change(msg, |db| {
            for (r, data) in &made {
                add_record(db, r, data, now);
            }
        });
        for (r, data) in &made {
            let (id, rev) = (r.id.clone(), "0".into());
            self.send(save_op(r.kind), Some(Remote { id, rev }), data.clone());
        }
        made.into_iter().map(|m| m.0).collect()
    }
    /// Writes down what happened: a note, a call, a mail or a meeting. Without `at` it happened now.
    pub fn new_activity(&mut self, msg: impl Into<String>, mut note: Note, at: Option<At>) {
        note.id = new_id();
        note.who.clone_from(&self.db.me);
        note.at = at.unwrap_or_else(|| self.now());
        let about = about(&note.about);
        let text = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        let many = |all: &[String]| (!all.is_empty()).then(|| all.to_vec());
        let mut input = json!({"id": note.id, "expected": "0", "archived": false, "kind": note.kind,
            "contact": about.contacts().first(), "about": about, "at": at,
            "title": text(&note.title), "text": text(&note.text), "outcome": text(&note.outcome),
            "direction": note.direction, "minutes": note.minutes, "from": text(&note.from),
            "to": many(&note.to), "attendees": many(&note.with),
            "pinned": note.pinned.then_some(true)});
        if let Some(input) = input.as_object_mut() {
            input.retain(|_, v| !v.is_null());
        }
        let (now, note) = (self.now(), Arc::new(note));
        self.change(msg, |db| {
            for r in &note.about {
                touch(db, r, &note, now);
            }
            db.notes.push(note);
        });
        self.send("note.save", None, input);
    }
    /// Changes something that was written down.
    pub fn save_activity(
        &mut self,
        msg: impl Into<String>,
        id: &str,
        patch: Value,
        seen: Option<Seen>,
    ) {
        let Some(old) = self.db.notes.by_id(id).cloned() else {
            return;
        };
        let gone = patch["archived"] == true;
        self.change(msg, |db| {
            if gone {
                return db.notes.retain(|n| n.id != id);
            }
            if let Some(n) = db.notes.row(|n| n.id == id) {
                *n = Arc::new(n.patched(&patch));
            }
        });
        let known = Remote {
            id: old.id.clone(),
            rev: old.rev.clone(),
        };
        self.send_seen("note.save", Some(known), patch, seen);
    }
    /// A new task is an issue that needs no project. `task` says what it is, what it is about, who
    /// does it and when.
    pub fn new_task(&mut self, msg: impl Into<String>, task: Issue) -> String {
        self.seq += 1;
        let (id, known) = self.new_issue_id();
        let remote = known.as_ref().map(|r| r.id.clone());
        let day = task.due.as_ref().map(|d| self.db.timeline.date(d.day));
        let mut input = json!({"title": task.title, "about": about(&task.about),
            "task": task.task.unwrap_or(TaskKind::Todo), "assignee": self.person_id(&task.who),
            "scope": if task.private { "private" } else { "workspace" },
            "project": self.project_id(&task.project), "due_on": day,
            "due_time": (!task.due_time.is_empty()).then_some(&task.due_time),
            "body": (!task.desc.is_empty()).then_some(&task.desc)});
        if task.about.is_empty() {
            input["about"] = Value::Null;
        }
        if let Some(input) = input.as_object_mut() {
            input.retain(|_, v| !v.is_null());
        }
        let issue = Issue {
            id: id.clone(),
            remote: known,
            up: "now".into(),
            creator: self.db.me.clone(),
            task: task.task.or(Some(TaskKind::Todo)),
            ..task
        };
        self.change(msg, |db| db.issues.insert(0, issue.into()));
        let input = json!({"id": remote, "mode": "commit", "fields": input});
        self.send("issue.create", None, input);
        id
    }
    /// Changes what the team set up, or makes a new part of it when `id` is new.
    pub fn save_setup(&mut self, msg: impl Into<String>, what: SetUp, id: &str, patch: Value) {
        let (kind, now) = (replacement(what.op()).unwrap_or_default(), self.now());
        let me = self.me_id();
        fn put<T>(
            all: &mut crate::table::Table<Rec<T>>,
            (kind, id): (&str, &str),
            patch: &Value,
            me: Option<Id>,
            now: At,
        ) -> String
        where
            T: Clone + serde::Serialize + serde::de::DeserializeOwned,
        {
            if let Some(row) = all.row(|r| r.id == id) {
                let rev = row.rev.clone();
                if let Some(new) = row.patched(patch) {
                    *row = new;
                }
                return rev;
            }
            all.extend(crate::model::read([kind, id, "0"], patch, me, now));
            "0".into()
        }
        let mut rev = String::new();
        self.change(msg, |db| {
            let on = (kind, id);
            rev = match what {
                SetUp::View => put(&mut db.crm_views, on, &patch, me, now),
                SetUp::Field => put(&mut db.fields, on, &patch, me, now),
                SetUp::Pipeline => put(&mut db.pipelines, on, &patch, me, now),
                SetUp::Settings => put(&mut db.crm_settings, on, &patch, me, now),
            };
        });
        let id = id.into();
        self.send(what.op(), Some(Remote { id, rev }), patch);
    }
    /// The own ID as the protocol has it.
    pub fn me_id(&self) -> Option<Id> {
        let me = &self.db.me;
        (!me.is_empty()).then(|| wire_id(&self.db.lasting_person(me)))
    }
}

/// The same change that the server makes, so nothing jumps when its answer comes.
fn patch_record(db: &mut Db, r: &RecordId, patch: &Value, now: At) {
    let away = patch["archived"] == true;
    let id = &r.id;
    match r.kind {
        CrmKind::Contact if away => db.contacts.retain(|c| c.id != *id),
        CrmKind::Company if away => db.companies.retain(|c| c.id != *id),
        CrmKind::Deal if away => db.deals.retain(|d| d.id != *id),
        CrmKind::Task if away => {
            let id = db.lasting_issue(id);
            db.archive_issues(|i| i.is(&id));
        }
        CrmKind::Contact => {
            let new = db.contact(id).map(|c| c.patched(db, patch));
            if let Some(new) = new
                && let Some(c) = db.contact_mut(id)
            {
                *c = new;
            }
        }
        CrmKind::Company => {
            let new = db.company(id).and_then(|c| c.patched(patch));
            if let Some(new) = new
                && let Some(c) = db.companies.row(|c| c.id == *id)
            {
                *c = Arc::new(new);
            }
        }
        CrmKind::Deal => {
            let Some(new) = db.deal(id).and_then(|d| d.patched(patch)) else {
                return;
            };
            let same = db.deal(id).is_some_and(|d| d.stage == new.stage);
            let mut data = json!(new.is);
            if !same {
                let ends = db.deal_stage(&new).map(|s| json!(s.kind));
                let ends = ends.as_ref().and_then(Value::as_str);
                crate::model::moved(&mut data, ends, patch, now, db.days);
            }
            let Some(new) = new.patched(&data) else {
                return;
            };
            if let Some(d) = db.deals.row(|d| d.id == *id) {
                *d = Arc::new(new);
            }
        }
        CrmKind::Task => {
            let day = patch.get("due_on").map(|d| {
                let day = d.as_str()?.parse::<chrono::NaiveDate>().ok()?;
                Some(db.due(day))
            });
            let who = patch.get("assignee").map(|w| db.person_called(w));
            let Some(i) = db.issue_mut(id) else { return };
            if let Some(title) = patch["title"].as_str() {
                i.title = title.into();
            }
            if let Some(body) = patch.get("body") {
                i.desc = body.as_str().unwrap_or_default().into();
            }
            if let Some(about) = patch.get("about") {
                i.about = read_about(about);
            }
            if let Some(task) = patch.get("task") {
                i.task = serde_json::from_value(task.clone()).ok();
            }
            if let Some(time) = patch.get("due_time") {
                i.due_time = time.as_str().unwrap_or_default().into();
            }
            if let Some(due) = day {
                i.due = due;
            }
            if let Some(who) = who {
                i.who = who;
            }
        }
    }
}
fn add_record(db: &mut Db, r: &RecordId, data: &Value, now: At) {
    let me = (!db.me.is_empty()).then(|| wire_id(&db.lasting_person(&db.me)));
    match r.kind {
        CrmKind::Contact => {
            let mut c = Contact::new(&r.id, "").patched(db, data);
            c.creator.clone_from(&db.me);
            c.created = Some(now);
            db.contacts.push(c.into());
        }
        CrmKind::Company => {
            let new = crate::model::read(["company", &r.id, "0"], data, me, now);
            db.companies.extend(new.map(Arc::new));
        }
        CrmKind::Deal => {
            let new = crate::model::read(["deal", &r.id, "0"], data, me, now);
            db.deals.extend(new.map(Arc::new));
        }
        CrmKind::Task => {}
    }
}
/// Something happened with a record, so its last day moves. A plan for later is not the last one.
fn touch(db: &mut Db, r: &RecordId, note: &Note, now: At) {
    if note.at > now {
        return;
    }
    let spoke = note.kind != NoteKind::Note;
    let later = |old: &mut Option<At>| *old = (*old).max(Some(note.at));
    let set = |last: &mut Option<At>, contacted: &mut Option<At>| {
        later(last);
        if spoke {
            later(contacted);
        }
    };
    match r.kind {
        CrmKind::Contact => {
            if let Some(c) = db.contact_mut(&r.id) {
                set(&mut c.last, &mut c.contacted);
            }
        }
        CrmKind::Company => {
            if let Some(c) = db.companies.row(|c| c.id == r.id) {
                let c = &mut Arc::make_mut(c).is;
                set(&mut c.last, &mut c.contacted);
            }
        }
        CrmKind::Deal => {
            if let Some(d) = db.deals.row(|d| d.id == r.id) {
                let d = &mut Arc::make_mut(d).is;
                set(&mut d.last, &mut d.contacted);
            }
        }
        CrmKind::Task => {}
    }
}
