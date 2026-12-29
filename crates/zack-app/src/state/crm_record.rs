//! The page of one record, and the same beside a list: its fields, everything that happened with it,
//! and what belongs to it.
use super::contacts::{brief, read_line, read_step};
use super::crm::{Asker, CrmAct, Field};
use super::crm_field::{self as field, read_moment, read_time};
use super::*;
use crate::model::{self, Direction, Id, Names, Note, NoteKind, StageKind, TaskKind};
use crate::sync::{No, Seen};
use crate::table::Memo;
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use rune::{Key, KeyEvent};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use zack_proto::Scope;
use zack_proto::crm_fields::{self, Holds, Known, Points};

/// What the line of everything that happened shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Notes,
    Mails,
    Calls,
    Meetings,
    Tasks,
}
impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::All,
        Tab::Notes,
        Tab::Mails,
        Tab::Calls,
        Tab::Meetings,
        Tab::Tasks,
    ];
    fn shows(self, kind: NoteKind) -> bool {
        match self {
            Tab::All => true,
            Tab::Notes => kind == NoteKind::Note,
            Tab::Mails => kind == NoteKind::Email,
            Tab::Calls => kind == NoteKind::Call,
            Tab::Meetings => kind == NoteKind::Meeting,
            Tab::Tasks => false,
        }
    }
}
/// What somebody writes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Write {
    #[default]
    Note,
    Call,
    Mail,
    Meeting,
    Task,
}
impl Write {
    pub const ALL: [Write; 5] = [
        Write::Note,
        Write::Call,
        Write::Mail,
        Write::Meeting,
        Write::Task,
    ];
    /// `None` for a task, which is an issue.
    pub fn kind(self) -> Option<NoteKind> {
        Some(match self {
            Write::Note => NoteKind::Note,
            Write::Call => NoteKind::Call,
            Write::Mail => NoteKind::Email,
            Write::Meeting => NoteKind::Meeting,
            Write::Task => return None,
        })
    }
    /// How it can have ended, by the keys of the protocol.
    pub fn outcomes(self) -> &'static [&'static str] {
        match self {
            Write::Call => &[
                "connected",
                "no_answer",
                "busy",
                "voicemail",
                "wrong_number",
            ],
            Write::Meeting => &["planned", "done", "moved", "no_show", "canceled"],
            _ => &[],
        }
    }
    pub fn both_ways(self) -> bool {
        matches!(self, Write::Call | Write::Mail)
    }
}
/// The part of the page that a narrow window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Past,
    Facts,
    Links,
}
/// What somebody looks for by typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seek {
    /// Something that belongs to the record.
    Of(CrmKind),
    /// The company above this one.
    Parent,
}
impl Seek {
    pub fn kind(self) -> CrmKind {
        match self {
            Seek::Of(kind) => kind,
            Seek::Parent => CrmKind::Company,
        }
    }
}
/// One thing that was found, or what would be made of the typed words.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Record(RecordId),
    New(String),
}

#[derive(Clone, Debug)]
pub enum Do {
    Part(Part),
    Tab(Tab),
    /// Shows the fields that say nothing, or hides them.
    Rest,
    /// Changes a field in place: types in it, chooses in it, or turns it around.
    Edit(String),
    Put(String, Value),
    /// Puts one of several into a field, or takes it out.
    Turn(String, Value),
    /// The same in the dialog of a stage, which asks for some of the fields.
    Need(Box<Do>),
    /// What was typed in a field is done.
    Typed,
    /// Starts to write something down.
    Write(Write),
    Outcome(&'static str),
    Way,
    ThenMenu,
    Then(TaskKind),
    Save,
    /// Shows a long text whole, or short again.
    Whole(String),
    More(String),
    Fix(String),
    Pin(String, bool),
    Forget(String),
    /// Shows what happened before.
    Older,
    Seek(Seek),
    Found(usize),
    /// What can be done with something that belongs to the record.
    LinkMenu(RecordId),
    Unlink(RecordId),
    /// The first of several is the main one.
    Main(RecordId),
    /// A task is done.
    Finish(String),
    Stage(Id),
    StageMenu,
    /// Moves the deal, now that everything the stage needs is there.
    Move,
    /// Everything that can be done with the record.
    Menu,
    /// The next record of the list, or the one before.
    Step(i32),
}
/// The dialogs of this module.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    /// What a stage needs before a deal can come to it.
    Stage,
}

/// A deal on its way to a stage that needs something.
#[derive(Clone, Debug)]
pub struct Moving {
    pub deal: String,
    pub stage: Id,
    pub needs: Vec<String>,
    /// What was filled in for it.
    pub patch: Value,
    /// The deal as it was when the dialog opened. Whoever fills in the same thing meanwhile is not
    /// written over.
    seen: Option<Seen>,
}
/// The field somebody types in.
struct Open {
    name: String,
    was: String,
    seen: Option<Seen>,
    /// It stands in the dialog of a stage and not on the page.
    moving: bool,
}
/// What an import brought. No replica has it, the server pages it.
#[derive(Default)]
struct Past {
    notes: Vec<Note>,
    cursor: Option<String>,
    asked: Option<String>,
    failed: bool,
}

/// How much of the past is drawn before somebody asks for more.
const SHOWN: usize = 50;

/// What this module remembers.
#[derive(Default)]
pub struct Local {
    /// The records of the list that somebody came from, in its order. The list sets it when it opens
    /// one, and the arrows on the page go through it.
    pub around: Vec<RecordId>,
    /// All records of a kind by their names, and what the open search found.
    sorted: Memo<Vec<RecordId>>,
    found: Memo<Vec<Hit>>,
    /// The record that everything below belongs to.
    of: Option<RecordId>,
    pub part: Part,
    pub tab: Tab,
    pub rest: bool,
    open: Option<Open>,
    pub text: TextEdit,

    pub write: Write,
    pub note: TextEdit,
    pub title: TextEdit,
    pub with: TextEdit,
    pub when: TextEdit,
    pub then: TextEdit,
    pub outcome: Option<&'static str>,
    pub incoming: bool,
    then_kind: Option<TaskKind>,
    /// Somebody writes, so everything that goes with it is there.
    pub writing: bool,

    /// The entry whose words are being corrected.
    pub fix: Option<String>,
    fix_was: String,
    fix_seen: Option<Seen>,
    pub words: TextEdit,
    pub whole: HashSet<String>,
    past: Past,
    shown: usize,

    pub seek: Option<Seek>,
    pub find: TextEdit,
    pub pick: usize,

    pub moving: Option<Moving>,
    /// Half-typed text about records that are not open, by their ID, until they are.
    half: HashMap<String, Value>,
}
impl Local {
    /// The name of the field somebody types in on the page.
    pub fn typing(&self) -> Option<&str> {
        self.open.as_ref().filter(|o| !o.moving).map(|o| &*o.name)
    }
    /// The same in the dialog of a stage.
    pub fn filling(&self) -> Option<&str> {
        self.open.as_ref().filter(|o| o.moving).map(|o| &*o.name)
    }
    /// What the task behind an activity is: the same kind again, unless somebody says otherwise.
    pub fn then_kind(&self) -> TaskKind {
        self.then_kind.unwrap_or(match self.write {
            Write::Call => TaskKind::Call,
            Write::Mail => TaskKind::Email,
            _ => TaskKind::Todo,
        })
    }
    /// The server is still asked for the first page.
    pub fn loading(&self) -> bool {
        self.past.asked.is_some() && self.past.notes.is_empty()
    }
    pub fn failed(&self) -> bool {
        self.past.failed
    }
    fn typed_half(&self) -> Option<Value> {
        let edits = [&self.note, &self.title, &self.with, &self.when, &self.then];
        let fix = self.fix.as_ref().map(|id| json!([id, self.words.text]));
        let any = edits.into_iter().any(typed) || fix.is_some();
        let write = Write::ALL.iter().position(|w| *w == self.write);
        any.then(|| {
            json!({"write": write, "note": self.note.text, "title": self.title.text,
                "with": self.with.text, "when": self.when.text, "then": self.then.text,
                "outcome": self.outcome, "incoming": self.incoming,
                "task": self.then_kind, "fix": fix})
        })
    }
    /// The fields to write in are empty again.
    fn clear(&mut self) {
        for e in [
            &mut self.note,
            &mut self.title,
            &mut self.with,
            &mut self.when,
            &mut self.then,
        ] {
            e.clear();
        }
        (self.outcome, self.incoming, self.then_kind) = (None, false, None);
        self.writing = false;
    }
    fn lay_by(&mut self) {
        if let (Some(of), Some(half)) = (&self.of, self.typed_half()) {
            self.half.insert(name_of(of), half);
        }
        self.clear();
        self.fix = None;
    }
    fn take_half(&mut self) {
        let Some(v) = self
            .of
            .as_ref()
            .and_then(|of| self.half.remove(&name_of(of)))
        else {
            return;
        };
        let text = |k: &str| TextEdit::new(v[k].as_str().unwrap_or_default());
        let write = v["write"].as_u64().unwrap_or(0) as usize;
        self.write = Write::ALL.get(write).copied().unwrap_or_default();
        self.note = text("note");
        self.title = text("title");
        self.with = text("with");
        self.when = text("when");
        self.then = text("then");
        let known = self.write.outcomes().iter();
        self.outcome = known.copied().find(|o| v["outcome"] == **o);
        self.incoming = v["incoming"] == true;
        self.then_kind = serde_json::from_value(v["task"].clone()).ok();
        self.writing = true;
        if let Some(id) = v["fix"][0].as_str() {
            self.fix = Some(id.into());
            self.words = TextEdit::new(v["fix"][1].as_str().unwrap_or_default());
            // Words that come back count as typed.
            self.fix_was.clear();
        }
    }
}
fn name_of(r: &RecordId) -> String {
    format!("{}:{}", r.row(), r.id)
}

/// The fields that stand there also when they say nothing, because somebody will ask for them.
fn always(of: CrmKind) -> &'static [&'static str] {
    match of {
        CrmKind::Contact => &["role", "email", "phone", "owner"],
        CrmKind::Company => &["domain", "phone", "industry", "owner"],
        CrmKind::Deal => &["cents", "close_on", "owner", "next"],
        CrmKind::Task => &[],
    }
}
/// Fields with a place of their own on the page.
const ELSEWHERE: [&str; 8] = [
    "name",
    "companies",
    "contacts",
    "stage",
    "currency",
    "position",
    "title",
    "status",
];

pub(super) fn act(s: &mut State, act: Do) {
    let (act, needed) = match act {
        Do::Need(act) => (*act, true),
        act => (act, false),
    };
    // Whatever somebody does next, what they typed in a field is kept.
    if !matches!(act, Do::Typed | Do::Move) {
        leave_field(s, true);
        // The dialog is gone, so its deal stays where it was.
        s.crm.record.moving.take_if(|_| !needed);
    }
    // A deal moves on the board too, where no record is open.
    let moving = s.crm.record.moving.as_ref();
    let moving = moving.map(|m| RecordId::new(CrmKind::Deal, &*m.deal));
    let Some(r) = moving.or_else(|| s.record().cloned()) else {
        return;
    };
    match act {
        Do::Need(_) => {}
        Do::Part(part) => s.crm.record.part = part,
        Do::Tab(tab) => s.crm.record.tab = tab,
        Do::Rest => s.crm.record.rest = !s.crm.record.rest,
        Do::Edit(name) => s.edit_field(&r, name),
        Do::Put(name, value) => s.put_field(&r, &name, field::patch(&name, value)),
        Do::Turn(name, value) => {
            let data = s.moving_data().or_else(|| s.record_data(&r));
            let data = data.unwrap_or_default();
            let old = field::value(&data, &name);
            let mut all = old.as_array().cloned().unwrap_or_default();
            match all.iter().position(|v| *v == value) {
                Some(at) => drop(all.remove(at)),
                None => all.push(value),
            }
            let own = name.starts_with("fields.") && all.is_empty();
            let new = if own { Value::Null } else { json!(all) };
            s.put_field(&r, &name, field::patch(&name, new));
        }
        Do::Typed => {
            if leave_field(s, false) && s.crm.record.moving.is_some() {
                s.next_need();
            }
        }
        Do::Write(write) => {
            let with = s.who_was_there(&r);
            let x = &mut s.crm.record;
            if x.write != write {
                x.outcome = None;
            }
            (x.write, x.writing, x.part) = (write, true, Part::Past);
            if write == Write::Meeting && x.with.text.is_empty() {
                x.with = TextEdit::new(with);
            }
            s.crm.focus = Some("record-note".into());
        }
        Do::Outcome(key) => {
            let x = &mut s.crm.record;
            x.outcome = (x.outcome != Some(key)).then_some(key);
        }
        Do::Way => s.crm.record.incoming = !s.crm.record.incoming,
        Do::ThenMenu => {
            let now = s.crm.record.then_kind();
            let all = [TaskKind::Todo, TaskKind::Call, TaskKind::Email];
            let item = |kind| MenuItem {
                glyph: Glyph::Icon(task_icon(kind)),
                text: task_name(kind).into(),
                on: kind == now,
                act: Do::Then(kind).into(),
            };
            s.menu(About::Nothing, "", "record-then-kind", all.map(item).into());
        }
        Do::Then(kind) => {
            s.crm.record.then_kind = Some(kind);
            s.crm.focus = Some("record-then".into());
        }
        Do::Save => s.write_down(&r),
        Do::Whole(id) => {
            let x = &mut s.crm.record.whole;
            if !x.remove(&id) {
                x.insert(id);
            }
        }
        Do::More(id) => {
            let Some(n) = s.happened(&id) else { return };
            let (here, pinned) = (s.db.notes.by_id(&id).is_some(), n.pinned);
            let pin = match pinned {
                true => t!("crm_app.unpin"),
                false => t!("crm_app.pin"),
            };
            let item = |icon, text: &str, act: Do| MenuItem {
                glyph: Glyph::Icon(icon),
                text: text.into(),
                on: false,
                act: act.into(),
            };
            // What an import brought stays as it came.
            let mut items = match here {
                true => vec![
                    item(&icons::VIEWS, pin, Do::Pin(id.clone(), !pinned)),
                ],
                false => return,
            };
            let remove = item(&icons::ARCHIVE, t!("contacts.remove"), Do::Forget(id.clone()));
            items.extend(s.may_forget(&r, &n).then_some(remove));
            // The words are of whoever wrote them. The server refuses them from anybody else.
            if s.db.is_mine(&n.who) {
                items.insert(0, item(&icons::PEN, t!("contacts.edit"), Do::Fix(id.clone())));
            }
            s.menu(About::Nothing, "", &format!("entry-more-{id}"), items);
        }
        Do::Fix(id) => {
            let Some(n) = s.db.notes.by_id(&id).cloned() else {
                return;
            };
            let x = &mut s.crm.record;
            x.words = TextEdit::new(n.text.clone());
            (x.fix_was, x.fix) = (n.text.clone(), Some(id));
            x.fix_seen = s.live.as_ref().map(|h| h.seen("note.save", &n.id));
            s.crm.focus = Some("record-fix".into());
        }
        Do::Pin(id, on) => {
            let msg = if on {
                t!("crm_app.pinned")
            } else {
                t!("crm_app.unpinned")
            };
            s.save_activity(msg, &id, json!({ "pinned": on }), None);
        }
        Do::Forget(id) => {
            s.save_activity(
                t!("crm_app.entry_removed"),
                &id,
                json!({"archived": true}),
                None,
            );
        }
        Do::Older => {
            s.crm.record.shown += SHOWN;
            s.ask_older();
        }
        Do::Seek(seek) => {
            let x = &mut s.crm.record;
            let again = x.seek == Some(seek);
            (x.seek, x.pick) = ((!again).then_some(seek), 0);
            x.find.clear();
            if again {
                return;
            }
            // A name that stands there without a company behind it is the first thing to look for.
            let named = s.db.contact(&r.id).filter(|c| c.companies.is_empty());
            if let Some(c) = named.filter(|_| seek == Seek::Of(CrmKind::Company)) {
                s.crm.record.find = TextEdit::new(c.company.clone());
            }
            s.crm.focus = Some("record-find".into());
        }
        Do::Found(n) => s.found(&r, n),
        Do::LinkMenu(on) => {
            let main = s.linked(&r, on.kind).first() == Some(&on);
            let several = s.linked(&r, on.kind).len() > 1 && s.has_main(&r, on.kind);
            let item = |icon, text: &str, act: Do| MenuItem {
                glyph: Glyph::Icon(icon),
                text: text.into(),
                on: false,
                act: act.into(),
            };
            let mut items = vec![];
            if several && !main {
                items.push(item(
                    &icons::CHECK,
                    t!("crm_app.make_main"),
                    Do::Main(on.clone()),
                ));
            }
            items.push(item(
                &icons::X,
                t!("crm_app.unlink"),
                Do::Unlink(on.clone()),
            ));
            let anchor = format!("link-more-{}", on.id);
            s.menu(About::Record(on, ""), "", &anchor, items);
        }
        Do::Unlink(on) => s.tie(&r, &on, false),
        Do::Main(on) => {
            let mut ids = s.held(&r, on.kind);
            let first = model::wire_id(&on.id);
            ids.retain(|x| *x != first);
            ids.insert(0, first);
            let name = brief(s.db.record_name(&on).unwrap_or_default());
            s.save_record(
                t!("crm_app.is_main", name = name),
                &r,
                json!({ list_of(on.kind): ids }),
                None,
            );
        }
        Do::Finish(id) => {
            let done = s.db.issue(&id).is_some_and(|i| i.st == St::Done);
            let to = if done { St::Todo } else { St::Done };
            s.apply(Act::Status(vec![id], to));
        }
        Do::Stage(stage) => s.to_stage(&r, stage),
        Do::StageMenu => {
            let Some(d) = s.db.deal(&r.id) else { return };
            let Some(p) = s.db.pipeline(&d.pipeline) else {
                return;
            };
            let item = |x: &model::DealStage| MenuItem {
                glyph: stage_glyph(p, x.id),
                text: x.name.to_string(),
                on: x.id == d.stage,
                act: Do::Stage(x.id).into(),
            };
            let items = p.stages.iter().map(item).collect();
            s.menu(About::Record(r, "stage"), "", "record-stages", items);
        }
        Do::Move => s.finish_move(),
        Do::Menu => {
            let on = On::Records(vec![r]);
            let item = |x: crate::actions::Row| MenuItem {
                glyph: x.glyph,
                text: x.name,
                on: false,
                act: x.act,
            };
            let items = crate::actions::rows(s, &on).into_iter().map(item);
            let items = items.collect();
            s.menu(About::Nothing, "", "record-more", items);
        }
        Do::Step(by) => {
            let all = s.around(&r);
            let at = all.iter().position(|x| *x == r);
            let next = at.and_then(|at| at.checked_add_signed(by as isize));
            if let Some(next) = next.and_then(|n| all.get(n)).cloned() {
                s.crm(CrmAct::Open(next));
            }
        }
    }
}
impl From<Do> for Act {
    fn from(act: Do) -> Self {
        Act::Crm(CrmAct::Record(act))
    }
}

pub fn task_icon(kind: TaskKind) -> &'static rune::Icon {
    match kind {
        TaskKind::Todo => &icons::TASK,
        TaskKind::Call => &icons::PHONE,
        TaskKind::Email => &icons::MAIL,
    }
}
pub fn task_name(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Todo => t!("crm_rules.task_todo"),
        TaskKind::Call => t!("crm_rules.task_call"),
        TaskKind::Email => t!("crm_rules.task_email"),
    }
}
/// How far a stage is, as a ring that fills up, then the two ways it ends.
pub fn stage_glyph(p: &model::Pipeline, stage: Id) -> Glyph {
    let open: Vec<_> = p
        .stages
        .iter()
        .filter(|x| x.kind == StageKind::Open)
        .collect();
    match p.stages.iter().find(|x| x.id == stage).map(|x| x.kind) {
        Some(StageKind::Won) => Glyph::Stage(Stage::Won),
        Some(StageKind::Lost) => Glyph::Stage(Stage::Lost),
        _ => {
            let at = open.iter().position(|x| x.id == stage).unwrap_or(0);
            Glyph::Stage(match at * 4 / open.len().max(1) {
                0 => Stage::Lead,
                1 => Stage::Talking,
                _ => Stage::Offer,
            })
        }
    }
}
/// The field of the protocol that holds what belongs to a record.
fn list_of(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => "contacts",
        CrmKind::Company => "companies",
        CrmKind::Deal => "deals",
        CrmKind::Task => "tasks",
    }
}

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    let Some(r) = s.record().cloned() else { return };
    if s.crm.record.of.as_ref() == Some(&r) {
        return;
    }
    let x = &mut s.crm.record;
    x.lay_by();
    (x.tab, x.part, x.shown) = (Tab::All, Part::Past, SHOWN);
    (x.open, x.seek, x.moving) = (None, None, None);
    x.whole.clear();
    x.past = Past::default();
    x.of = Some(r);
    x.take_half();
    s.ask_older();
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    let Some(r) = s.record().cloned() else { return };
    if s.crm.record.of.as_ref() != Some(&r) {
        return opened(s);
    }
    let gone = |id: &String| s.db.notes.by_id(id).is_none();
    if s.crm.record.fix.as_ref().is_some_and(gone) {
        // Somebody removed the entry while this person corrected it. The words become a new one.
        let x = &mut s.crm.record;
        x.fix = None;
        let both = [&x.note, &x.words].map(|e| e.text.trim().to_owned());
        let both = both.into_iter().filter(|t| !t.is_empty());
        let writing = std::mem::take(&mut x.words.focused);
        caret::put(&mut x.note, &both.collect::<Vec<_>>().join("\n"));
        (x.note.focused, x.writing) = (x.note.focused | writing, true);
    }
    // Nobody typed in it yet: it shows what the entry says now.
    let on = s.crm.record.fix.as_ref();
    if let Some(n) = on.and_then(|id| s.db.notes.by_id(id)).cloned()
        && n.text != s.crm.record.fix_was
        && !caret::busy(&s.crm.record.words, &s.crm.record.fix_was)
    {
        caret::put(&mut s.crm.record.words, &n.text);
        s.crm.record.fix_was.clone_from(&n.text);
        s.crm.record.fix_seen = s.live.as_ref().map(|h| h.seen("note.save", &n.id));
    }
    let Some(name) = s.crm.record.typing().map(String::from) else {
        return;
    };
    let own = s.record_fields(r.kind);
    let Some((f, data)) = field::find(r.kind, &name, &own).zip(s.record_data(&r)) else {
        return;
    };
    let now = s.field_typed(&f, field::value(&data, &name), &data);
    let latest = s.record_seen(&r);
    let x = &mut s.crm.record;
    let Some(open) = &mut x.open else { return };
    if caret::busy(&x.text, &open.was) {
        // What it was typed on stays, every other field may move on.
        if let (Some(seen), Some(latest)) = (&mut open.seen, &latest) {
            seen.follow(latest, [&name], [true]);
        }
    } else {
        caret::put(&mut x.text, &now);
        (open.was, open.seen) = (now, latest);
    }
}

/// Saves what was typed in a field. `away`: the person is somewhere else already, so the field
/// closes also when its text means nothing. False: it is still open.
fn leave_field(s: &mut State, away: bool) -> bool {
    let Some(open) = s.crm.record.open.take() else {
        return true;
    };
    let typed = s.crm.record.text.text.trim().to_owned();
    let on = match open.moving {
        true => s
            .crm
            .record
            .moving
            .as_ref()
            .map(|m| RecordId::new(CrmKind::Deal, &*m.deal)),
        false => s.crm.record.of.clone(),
    };
    let Some(r) = on.filter(|_| typed != open.was.trim()) else {
        return true;
    };
    let own = s.record_fields(r.kind);
    let Some(f) = field::find(r.kind, &open.name, &own) else {
        return true;
    };
    match s.field_read(&f, &typed) {
        Ok(patch) if open.moving => {
            if let Some(m) = &mut s.crm.record.moving {
                model::merge(&mut m.patch, &patch);
            }
        }
        Ok(patch) => {
            let msg = t!("state.edited", name = s.brief_name(&r, &patch));
            s.save_record(msg, &r, patch, open.seen);
        }
        Err(why) => {
            s.warn(why.says(), ToastAct::None);
            if !away {
                s.crm.record.open = Some(open);
                return false;
            }
        }
    }
    true
}
/// Saves the words of an entry that somebody corrected.
fn leave_fix(s: &mut State) {
    let Some(id) = s.crm.record.fix.take() else {
        return;
    };
    let text = s.crm.record.words.text.trim().to_owned();
    let seen = s.crm.record.fix_seen.take();
    if text.is_empty() || text == s.crm.record.fix_was.trim() {
        return;
    }
    s.save_activity(
        t!("crm_app.entry_edited"),
        &id,
        json!({ "text": text }),
        seen,
    );
}

/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    let mut go = |s: &mut State, act: Do| {
        s.pointer = false;
        tx.instant();
        s.run(act.into(), tx);
        true
    };
    if typing {
        let x = &s.crm.record;
        if x.seek.is_some() && x.find.focused {
            return seek_key(s, e, tx);
        }
        // Tab goes on to the next field, and what was typed is kept.
        if e.key == Key::Tab && x.text.focused && !e.mods.cmd {
            let next = s.beside_field(e.mods.shift);
            return next.is_some_and(|next| go(s, Do::Edit(next)));
        }
        // Nothing was written, so the fields around it go again.
        if e.key == Key::Escape && x.writing && x.typed_half().is_none() {
            s.crm.record.clear();
            tx.instant();
            tx.blur();
            return true;
        }
        return false;
    }
    if e.mods != rune::Mods::default() {
        return false;
    }
    let page = s.screen == Screen::Record;
    match &e.key {
        Key::Text(c) if matches!(&**c, "n" | "N") => {
            let write = s.crm.record.write;
            go(s, Do::Write(write))
        }
        Key::Text(c) if matches!(&**c, "s" | "S") && s.on_deal() => go(s, Do::StageMenu),
        Key::Down if page => go(s, Do::Step(1)),
        Key::Up if page => go(s, Do::Step(-1)),
        Key::Text(c) if page && matches!(&**c, "j" | "J") => go(s, Do::Step(1)),
        Key::Text(c) if page && matches!(&**c, "k" | "K") => go(s, Do::Step(-1)),
        _ => false,
    }
}
/// The names below the field take these keys before the field does.
fn seek_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let n = s.hits().len();
    match &e.key {
        Key::Down if n > 0 => s.crm.record.pick = (s.crm.record.pick + 1) % n,
        Key::Up if n > 0 => s.crm.record.pick = (s.crm.record.pick + n - 1) % n,
        Key::Enter if n > 0 => {
            s.pointer = false;
            let pick = s.crm.record.pick.min(n - 1);
            s.run(Do::Found(pick).into(), tx);
        }
        Key::Escape => {
            s.crm.record.seek = None;
            tx.blur();
        }
        Key::Down | Key::Up | Key::Enter => {}
        _ => return false,
    }
    tx.instant();
    true
}
/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(s: &mut State, sheet: &Sheet, e: &KeyEvent, tx: &mut Tx) -> bool {
    match (sheet, &e.key) {
        (Sheet::Stage, Key::Tab) if s.crm.record.text.focused => {
            let next = s.beside_field(e.mods.shift);
            let act = next.map_or(Do::Typed, |next| Do::Need(Do::Edit(next).into()));
            tx.instant();
            s.run(act.into(), tx);
            true
        }
        (Sheet::Stage, Key::Enter) if e.mods.cmd || !tx.text_focused() => {
            s.pointer = false;
            tx.instant();
            s.run(Do::Move.into(), tx);
            true
        }
        _ => false,
    }
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(s: &State, sheet: &Sheet) -> bool {
    match sheet {
        Sheet::Stage => s.crm.record.filling().is_some() && s.crm.record.text.focused,
    }
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let (Some(r), x) = (s.record(), &s.crm.record) else {
        return vec![];
    };
    let mut all: Vec<Field> = vec![
        ("record-note", &r.id, x.note.focused),
        ("record-title", &r.id, x.title.focused),
        ("record-with", &r.id, x.with.focused),
        ("record-when", &r.id, x.when.focused),
        ("record-then", &r.id, x.then.focused),
    ];
    if let Some(name) = x.typing() {
        all.push(("record-field", name, x.text.focused));
    }
    if let Some(id) = &x.fix {
        all.push(("record-fix", id, x.words.focused));
    }
    if x.seek.is_some() {
        all.push(("record-find", &r.id, x.find.focused));
    }
    all
}
/// Somebody leaves a field that is edited in place: it saves what was typed.
pub(super) fn commit(s: &mut State) {
    leave_field(s, true);
    leave_fix(s);
}
/// Text that is typed and not saved. Null for none.
pub(super) fn draft(s: &State) -> Value {
    let x = &s.crm.record;
    let mut all = x.half.clone();
    if let (Some(of), Some(half)) = (&x.of, x.typed_half()) {
        all.insert(name_of(of), half);
    }
    if all.is_empty() {
        Value::Null
    } else {
        json!(all)
    }
}
/// The same from a window before 1.1, where only the contacts of a project had it.
pub(super) fn from_before(v: &Value, today: NaiveDate) -> Value {
    let id = v["contact"].as_str().unwrap_or_default();
    let write = if v["meeting"] == true { Write::Meeting } else { Write::Note };
    let write = Write::ALL.iter().position(|w| *w == write);
    let ago = v["day"].as_u64().filter(|n| *n > 0);
    let when = ago.map(|n| (today - chrono::Days::new(n)).to_string());
    let half = json!({"write": write, "note": v["note"], "with": v["with"], "when": when,
        "then": v["step"], "fix": v["fix"]});
    json!({ name_of(&RecordId::new(CrmKind::Contact, id)): half })
}
/// The same text in the next window.
pub(super) fn bring_back(s: &mut State, all: Value) {
    let all = all.as_object().into_iter().flatten();
    let x = &mut s.crm.record;
    x.half.extend(all.map(|(k, v)| (k.clone(), v.clone())));
    if x.typed_half().is_none() {
        x.take_half();
    }
}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(s: &mut State, key: &str, said: Result<Value, No>) {
    if s.crm.record.past.asked.as_deref() != Some(key) {
        return;
    }
    let now = s.now();
    let names = Names {
        person: &|v| s.db.person_called(v),
        project: &|v| s.db.project_called(v),
        issue: &|_| String::new(),
    };
    let page = said.map(|page| {
        let all = page["items"].as_array().into_iter().flatten();
        let read = |n: &Value| {
            let rev = n["rev"].as_str().unwrap_or("0");
            Some(Note::read(n["id"].as_str()?, rev, n, names, now))
        };
        let notes: Vec<Note> = all.filter_map(read).collect();
        (notes, page["cursor"].as_str().map(String::from))
    });
    let past = &mut s.crm.record.past;
    past.asked = None;
    past.failed = page.is_err();
    if let Ok((notes, cursor)) = page {
        past.cursor = cursor;
        past.notes.extend(notes);
    }
}

impl State {
    /// Whoever wrote it takes it away, and whoever looks after the record it is about.
    fn may_forget(&self, r: &RecordId, n: &Note) -> bool {
        let keeps = match r.kind {
            CrmKind::Contact => self.db.contact(&r.id).is_some_and(|c| self.db.keeps(c)),
            _ => {
                let data = self.record_data(r).unwrap_or_default();
                self.db.is_mine(&self.db.person_called(&data["owner"]))
            }
        };
        keeps || self.db.is_mine(&n.who)
    }
    /// The record on screen is a deal.
    pub fn on_deal(&self) -> bool {
        self.record().is_some_and(|r| r.kind == CrmKind::Deal)
    }
    /// The name in a message, which may be the one that just changed.
    fn brief_name(&self, r: &RecordId, patch: &Value) -> String {
        let new = patch["name"].as_str();
        brief(new.or(self.db.record_name(r)).unwrap_or_default())
    }

    // ── Fields ─────────────────────────────────────────────────────────────

    /// The names of the fields on the page: those that say something or that everybody asks for, and
    /// the rest.
    pub fn page_fields(&self, r: &RecordId, own: &[model::Field]) -> [Vec<String>; 2] {
        let data = self.record_data(r).unwrap_or_default();
        let (first, one) = (always(r.kind), self.db.open_pipelines().count() < 2);
        let says = |f: &Known| {
            let name = f.name();
            let v = field::value(&data, &name);
            let usual = name == "scope" && *v == "workspace" || *v == false;
            let usual = usual || name == "pipeline" && one;
            !field::is_empty(v) && !usual
        };
        let all = crm_fields::all(r.kind, own).into_iter();
        let all = all.filter(|f| f.edits() && !ELSEWHERE.contains(&&*f.name()));
        let (mut shown, mut rest): (Vec<_>, Vec<_>) =
            all.partition(|f| first.contains(&&*f.name()) || says(f));
        // One pipeline is no choice.
        rest.retain(|f| f.name() != "pipeline" || !one);
        shown.sort_by_key(|f| {
            let at = first.iter().position(|n| *n == f.name());
            at.unwrap_or(first.len())
        });
        [shown, rest].map(|all| all.iter().map(|f| f.name().into_owned()).collect())
    }
    /// The field below the one somebody types in, or above it, as long as one can type there too.
    fn beside_field(&self, up: bool) -> Option<String> {
        let x = &self.crm.record;
        let (all, on): (Vec<String>, &str) = match (&x.moving, x.filling()) {
            (Some(m), Some(on)) => (m.needs.clone(), on),
            _ => {
                let r = self.record()?;
                let [mut all, rest] = self.page_fields(r, &self.record_fields(r.kind));
                all.insert(0, "name".into());
                if x.rest {
                    all.extend(rest);
                }
                (all, x.typing()?)
            }
        };
        let kind = match x.moving {
            Some(_) => CrmKind::Deal,
            None => self.record()?.kind,
        };
        let own = self.record_fields(kind);
        let types = |name: &&String| field::find(kind, name, &own).is_some_and(|f| typeable(&f));
        let at = all.iter().position(|n| n == on)?;
        match up {
            true => all[..at].iter().rev().find(types).cloned(),
            false => all[at + 1..].iter().find(types).cloned(),
        }
    }
    /// What a field says on the page, or in the dialog of a stage with what was filled in there.
    pub fn moving_data(&self) -> Option<Value> {
        let m = self.crm.record.moving.as_ref()?;
        let mut data = self.record_data(&RecordId::new(CrmKind::Deal, &*m.deal))?;
        model::merge(&mut data, &m.patch);
        Some(data)
    }
    fn edit_field(&mut self, r: &RecordId, name: String) {
        let moving = self.crm.record.moving.is_some();
        let own = self.record_fields(r.kind);
        let data = match moving {
            true => self.moving_data(),
            false => self.record_data(r),
        };
        let Some((f, data)) = field::find(r.kind, &name, &own).zip(data) else {
            return;
        };
        if moving {
            self.ov = Some(Overlay::Crm(crm::Sheet::Record(Sheet::Stage)));
        }
        let v = field::value(&data, &name);
        if f.holds() == Holds::Yesno {
            let new = field::patch(&name, json!(*v != true));
            return self.put_field(r, &name, new);
        }
        if f.holds() == Holds::One(Points::Company) {
            return act(self, Do::Seek(Seek::Parent));
        }
        if !typeable(&f) {
            let several = matches!(f.holds(), Holds::Many(_) | Holds::Choices);
            let all = self.field_choices(&f, v, data["scope"] == "private");
            let title = field::name(&f);
            let items = all.into_iter().map(|c| MenuItem {
                glyph: c.glyph,
                text: c.text,
                on: c.on,
                act: {
                    let act = match several {
                        true => Do::Turn(name.clone(), c.value),
                        false => Do::Put(name.clone(), c.value),
                    };
                    match moving {
                        true => Do::Need(act.into()).into(),
                        false => act.into(),
                    }
                },
            });
            let items: Vec<_> = items.collect();
            if items.is_empty() {
                return self.say(t!("crm_app.nothing_to_choose"), ToastAct::None);
            }
            // The own fields are looked at together: a menu needs a name that the program knows.
            let known = match f {
                Known::Builtin(b) => b.name,
                Known::Own(_) => "fields",
            };
            let about = About::Record(r.clone(), known);
            return self.menu(about, &title, &format!("field-{name}"), items);
        }
        let was = self.field_typed(&f, v, &data);
        let long = f.holds() == Holds::Long;
        let mut text = TextEdit::new(was.clone());
        if !long {
            // Typing replaces it, and an arrow goes into it.
            (text.anchor, text.focus) = (0, was.len());
        }
        let seen = (!moving).then(|| self.record_seen(r)).flatten();
        self.crm.record.text = text;
        self.crm.record.open = Some(Open {
            name,
            was,
            seen,
            moving,
        });
        let key = if long { "record-long" } else { "record-field" };
        self.crm.focus = Some(key.into());
    }
    fn put_field(&mut self, r: &RecordId, name: &str, mut patch: Value) {
        if let Some(m) = &mut self.crm.record.moving {
            model::merge(&mut m.patch, &patch);
            self.ov = Some(Overlay::Crm(crm::Sheet::Record(Sheet::Stage)));
            return self.next_need();
        }
        if name == "pipeline" {
            // Its stages are others.
            let to = serde_json::from_value(patch["pipeline"].clone()).ok();
            let first = to.and_then(|id| Some(self.db.pipeline(&id)?.stages.first()?.id));
            if self.db.deal(&r.id).is_some_and(|d| Some(d.pipeline) == to) {
                return;
            }
            patch["stage"] = json!(first);
        }
        let data = self.record_data(r).unwrap_or_default();
        if field::value(&data, name) == field::value(&patch, name) {
            return;
        }
        let msg = t!("state.edited", name = self.brief_name(r, &patch));
        self.save_record(msg, r, patch, None);
    }

    // ── The stage of a deal ────────────────────────────────────────────────

    /// Moves a deal. A stage that needs something asks for it first. The board does the same.
    pub fn to_stage(&mut self, r: &RecordId, stage: Id) {
        let Some(d) = self.db.deal(&r.id).filter(|d| d.stage != stage) else {
            return;
        };
        let all = self.db.pipelines.iter().flat_map(|p| &p.is.stages);
        let Some(to) = all.clone().find(|x| x.id == stage).cloned() else {
            return;
        };
        let data = json!(d.is);
        let own = self.record_fields(CrmKind::Deal);
        let open = |name: &&String| {
            // A field that was removed stops nobody.
            field::find(CrmKind::Deal, name, &own).is_some()
                && field::is_empty(field::value(&data, name))
        };
        let needs = to.needs.iter().flatten().map(|n| String::from(&**n));
        let needs: Vec<String> = needs.collect();
        let needs: Vec<String> = needs.iter().filter(open).cloned().collect();
        if needs.is_empty() {
            let msg = t!(
                "contacts.moved_to",
                name = brief(&d.name),
                name2 = to.name.to_string()
            );
            // The stages of another pipeline take the deal there.
            let line = self.db.pipelines.iter();
            let mut line = line.filter(|p| p.stages.iter().any(|x| x.id == stage));
            let line = line.next().map(|p| p.is.id).filter(|p| *p != d.pipeline);
            let mut patch = json!({ "stage": stage });
            if let Some(line) = line {
                patch["pipeline"] = json!(line);
            }
            return self.save_record(msg, r, patch, None);
        }
        self.crm.record.moving = Some(Moving {
            deal: r.id.clone(),
            stage,
            needs,
            patch: json!({}),
            seen: self.record_seen(r),
        });
        self.ov = Some(Overlay::Crm(crm::Sheet::Record(Sheet::Stage)));
        self.next_need();
    }
    /// The caret goes to the next thing that is still missing.
    fn next_need(&mut self) {
        let Some((m, data)) = self.crm.record.moving.clone().zip(self.moving_data()) else {
            return;
        };
        self.ov = Some(Overlay::Crm(crm::Sheet::Record(Sheet::Stage)));
        let own = self.record_fields(CrmKind::Deal);
        let next = m.needs.iter().find(|name| {
            field::find(CrmKind::Deal, name, &own).is_some_and(|f| typeable(&f))
                && field::is_empty(field::value(&data, name))
        });
        if let Some(next) = next {
            self.edit_field(&RecordId::new(CrmKind::Deal, &*m.deal), next.clone());
        }
    }
    /// What the stage needs and nobody filled in yet.
    pub fn still_missing(&self) -> Vec<String> {
        let Some((m, data)) = self.crm.record.moving.as_ref().zip(self.moving_data()) else {
            return vec![];
        };
        let open = |name: &&String| field::is_empty(field::value(&data, name));
        m.needs.iter().filter(open).cloned().collect()
    }
    fn finish_move(&mut self) {
        let again = Some(Overlay::Crm(crm::Sheet::Record(Sheet::Stage)));
        if !leave_field(self, false) {
            self.ov = again;
            return;
        }
        if !self.still_missing().is_empty() {
            self.ov = again;
            return self.next_need();
        }
        let Some(m) = self.crm.record.moving.take() else {
            return;
        };
        self.ov = None;
        let r = RecordId::new(CrmKind::Deal, &*m.deal);
        let all = self.db.pipelines.iter().flat_map(|p| &p.is.stages);
        let name = all
            .clone()
            .find(|x| x.id == m.stage)
            .map(|x| x.name.to_string());
        let msg = t!(
            "contacts.moved_to",
            name = self.brief_name(&r, &json!({})),
            name2 = name.unwrap_or_default()
        );
        let mut patch = m.patch;
        patch["stage"] = json!(m.stage);
        self.save_record(msg, &r, patch, m.seen);
    }

    // ── What happened ──────────────────────────────────────────────────────

    /// Asks for the next page of what an import brought.
    fn ask_older(&mut self) {
        let Some(r) = self.record().cloned() else {
            return;
        };
        let past = &self.crm.record.past;
        let first = past.notes.is_empty() && past.cursor.is_none();
        if past.asked.is_some() || !(first || past.cursor.is_some() || past.failed) {
            return;
        }
        let of = match r.kind {
            CrmKind::Contact => "contact",
            CrmKind::Company => "company",
            _ => "deal",
        };
        let mut input = json!({ of: model::wire_id(&r.id), "limit": 100 });
        if let Some(cursor) = &past.cursor {
            input["cursor"] = json!(cursor);
        }
        self.crm.record.past.asked = self.crm_ask(Asker::Record, "note.list", input);
    }
    /// Something that happened, from this computer or from the server.
    pub fn happened(&self, id: &str) -> Option<&Note> {
        let here = self.db.notes.by_id(id).map(|n| &**n);
        here.or_else(|| self.crm.record.past.notes.iter().find(|n| n.id == id))
    }
    /// What happened with a record, newest first, what is planned before that and what is pinned on
    /// top. A company knows what happened with its people.
    pub fn timeline(&self, r: &RecordId) -> Vec<&Note> {
        let mut all = self.db.notes_of(&r.id);
        if r.kind == CrmKind::Company {
            for c in self.db.people_of(&r.id) {
                all.extend(self.db.notes_of(&c.id));
            }
        }
        if self.crm.record.of.as_ref() == Some(r) {
            let older = self.crm.record.past.notes.iter();
            all.extend(older.filter(|n| self.db.notes.by_id(&n.id).is_none()));
        }
        let mut seen = HashSet::new();
        let tab = self.crm.record.tab;
        all.retain(|n| tab.shows(n.kind) && seen.insert(&*n.id));
        all.sort_by_key(|n| (!n.pinned, std::cmp::Reverse(n.at)));
        all
    }
    /// How much of it is drawn, and whether there is more to ask for.
    pub fn past_shown(&self, all: usize) -> (usize, bool) {
        let shown = self.crm.record.shown.max(SHOWN);
        (shown, all > shown || self.crm.record.past.cursor.is_some())
    }
    /// The names that stand in a new meeting.
    fn who_was_there(&self, r: &RecordId) -> String {
        let people = match r.kind {
            CrmKind::Contact => vec![r.clone()],
            _ => self.linked(r, CrmKind::Contact),
        };
        let first = people.first().and_then(|c| self.db.record_name(c));
        let me = self.db.name(&self.db.me);
        let names = first.into_iter().chain([me]).filter(|n| !n.is_empty());
        names
            .map(|n| n.replace(',', ""))
            .collect::<Vec<_>>()
            .join(", ")
    }
    /// Everybody and everything that something is about which happens here: with a person also their
    /// company and their open deals, as the server does it. Of what everybody sees nothing private is
    /// named: a note would be hidden from the others, and the server refuses a task.
    fn concerns(&self, r: &RecordId) -> Vec<RecordId> {
        let mut all = vec![r.clone()];
        let open = |d: &RecordId| {
            let d = self.db.deal(&d.id);
            let stage = d.and_then(|d| self.db.deal_stage(d));
            stage.is_some_and(|x| x.kind == StageKind::Open)
        };
        match r.kind {
            CrmKind::Contact => {
                all.extend(self.linked(r, CrmKind::Company).into_iter().take(1));
                all.extend(self.linked(r, CrmKind::Deal).into_iter().filter(open));
            }
            CrmKind::Deal => {
                all.extend(self.linked(r, CrmKind::Contact));
                all.extend(self.linked(r, CrmKind::Company));
            }
            _ => {}
        }
        all.retain(|x| self.may_name(r, x));
        all.sort();
        all
    }
    /// Saves what somebody wrote, and the task behind it in the same step.
    fn write_down(&mut self, r: &RecordId) {
        let x = &self.crm.record;
        let of = |e: &TextEdit| e.text.trim().to_owned();
        let (text, title, then) = (of(&x.note), of(&x.title), of(&x.then));
        let (write, task) = (x.write, x.then_kind());
        let Some(kind) = write.kind() else {
            if !text.is_empty() {
                self.plan_task(r, &text, task);
                // The next one can be typed at once.
                self.crm.record.clear();
                self.crm.record.writing = true;
                self.crm.focus = Some("record-note".into());
            }
            return;
        };
        let outcome = x.outcome.unwrap_or_default();
        let nothing = text.is_empty() && title.is_empty() && outcome.is_empty();
        if nothing && then.is_empty() {
            return;
        }
        for (words, most) in [(&text, 20_000), (&title, 300)] {
            if words.chars().count() > most {
                return self.warn(t!("crm_app.too_long", most = most), ToastAct::None);
            }
        }
        // A meeting may be planned. Everything else has happened.
        let when = of(&x.when);
        let at = match when.is_empty() {
            true => None,
            false => match read_moment(&when, self.now(), write == Write::Meeting) {
                Some(at) => Some(at),
                None => {
                    self.crm.focus = Some("record-when".into());
                    let why = match write {
                        Write::Meeting => t!("crm_app.no_plan"),
                        _ => t!("crm_app.no_time"),
                    };
                    return self.warn(why, ToastAct::None);
                }
            },
        };
        let with = x.with.text.split([',', ';']).map(str::trim);
        let with = with.filter(|w| write == Write::Meeting && !w.is_empty());
        let with: Vec<String> = with.take(50).map(String::from).collect();
        let mails = |s: &Self, r: &RecordId| -> Vec<String> {
            let people = match r.kind {
                CrmKind::Contact => vec![r.clone()],
                _ => s.linked(r, CrmKind::Contact),
            };
            let of = people.iter().filter_map(|c| s.db.contact(&c.id));
            let of = of.map(|c| c.email.clone()).filter(|m| !m.is_empty());
            of.take(1).collect()
        };
        let theirs = match write {
            Write::Mail => mails(self, r),
            _ => vec![],
        };
        let incoming = x.incoming;
        let note = (!nothing).then(|| {
            Note {
                kind,
                // The server wants words, and how a call ended is said by its outcome.
                title: match text.is_empty() && title.is_empty() {
                    true => written(write).into(),
                    false => title,
                },
                text,
                outcome: outcome.into(),
                direction: write.both_ways().then_some(match incoming {
                    true => Direction::In,
                    false => Direction::Out,
                }),
                from: match incoming {
                    true => theirs.first().cloned().unwrap_or_default(),
                    false => String::new(),
                },
                to: if incoming { vec![] } else { theirs },
                with,
                about: self.concerns(r),
                ..Note::blank("", self.now())
            }
        });
        self.one_step(|s| {
            if let Some(note) = note {
                s.new_activity(t!("crm_app.written_down"), note, at);
            }
            if !then.is_empty() {
                s.plan_task(r, &then, task);
            }
        });
        self.crm.record.clear();
    }
    /// "Send the offer on Friday 14:00" is what to do and when.
    fn plan_task(&mut self, r: &RecordId, text: &str, kind: TaskKind) {
        let (what, day, time) = read_plan(text, self.today());
        let title: String = what.chars().take(180).collect();
        let desc = if title == what { String::new() } else { what };
        let private = self.record_data(r).is_some_and(|d| d["scope"] == "private");
        let task = Issue {
            about: self.concerns(r),
            task: Some(kind),
            who: self.db.me.clone(),
            due: day.map(|d| self.due_on(d)),
            due_time: time.map_or(String::new(), |t| t.format("%H:%M").to_string()),
            desc,
            private,
            ..Issue::new("", &title, Stored::Todo)
        };
        let msg = match day {
            Some(day) => t!("crm_app.task_for", day = self.day_words(day)),
            None => t!("crm_app.task_added").into(),
        };
        self.new_task(msg, task);
    }

    // ── What belongs to it ─────────────────────────────────────────────────

    /// The records of a kind that belong to this one, the main one first.
    pub fn linked(&self, r: &RecordId, kind: CrmKind) -> Vec<RecordId> {
        let db = &self.db;
        let ids = |all: &Option<Vec<Id>>| -> Vec<String> {
            all.iter().flatten().map(ToString::to_string).collect()
        };
        let found: Vec<String> = match (r.kind, kind) {
            (CrmKind::Contact, CrmKind::Company) => db
                .contact(&r.id)
                .map(|c| c.companies.clone())
                .unwrap_or_default(),
            (CrmKind::Deal, CrmKind::Company) => db
                .deal(&r.id)
                .map(|d| ids(&d.companies))
                .unwrap_or_default(),
            (CrmKind::Deal, CrmKind::Contact) => {
                db.deal(&r.id).map(|d| ids(&d.contacts)).unwrap_or_default()
            }
            (CrmKind::Company, CrmKind::Contact) => {
                db.people_of(&r.id).iter().map(|c| c.id.clone()).collect()
            }
            (CrmKind::Company, CrmKind::Company) => db
                .companies_below(&r.id)
                .iter()
                .map(|c| c.id.clone())
                .collect(),
            (CrmKind::Contact | CrmKind::Company, CrmKind::Deal) => {
                let mut all = db.deals_of(&r.id);
                // Open ones first, the next to close on top.
                all.sort_by_key(|d| {
                    let open = db.deal_stage(d).is_some_and(|x| x.kind == StageKind::Open);
                    (!open, d.close_on)
                });
                all.iter().map(|d| d.id.clone()).collect()
            }
            _ => vec![],
        };
        // The sample calls its first people by names, so everybody gets the ID they have here.
        let here = |id: String| match kind {
            CrmKind::Contact => db.contact(&id).map(|c| c.id.clone()),
            CrmKind::Company => db.company(&id).map(|c| c.id.clone()),
            _ => Some(id),
        };
        let found = found.into_iter().filter_map(here);
        found.map(|id| RecordId::new(kind, id)).collect()
    }
    /// What a record itself says it belongs to, in its order. Those that were archived since are among
    /// them, and stay when another one comes or goes.
    fn held(&self, holder: &RecordId, kind: CrmKind) -> Vec<Id> {
        let (db, id) = (&self.db, &holder.id);
        let of_deal = |of: fn(&model::Deal) -> &Option<Vec<Id>>| {
            let all = db.deal(id).and_then(|d| of(&d.is).clone());
            all.unwrap_or_default()
        };
        match (holder.kind, kind) {
            (CrmKind::Contact, CrmKind::Company) => {
                let all = db.contact(id).into_iter().flat_map(|c| &c.companies);
                all.map(|id| model::wire_id(id)).collect()
            }
            (CrmKind::Deal, CrmKind::Company) => of_deal(|d| &d.companies),
            (CrmKind::Deal, CrmKind::Contact) => of_deal(|d| &d.contacts),
            _ => vec![],
        }
    }
    /// Only some people see it.
    pub(crate) fn is_private(&self, r: &RecordId) -> bool {
        let (db, id) = (&self.db, &r.id);
        match r.kind {
            CrmKind::Contact => db.contact(id).is_some_and(|c| c.private),
            CrmKind::Company => db.company(id).is_some_and(|c| c.scope == Scope::Private),
            CrmKind::Deal => db.deal(id).is_some_and(|d| d.scope == Scope::Private),
            CrmKind::Task => db.issue(id).is_some_and(|i| i.private),
        }
    }
    /// Whether the server lets the first one point at the second one. What everybody sees names
    /// nothing private.
    fn may_name(&self, holder: &RecordId, held: &RecordId) -> bool {
        self.is_private(holder) || !self.is_private(held)
    }
    /// Whether this company is the other one or stands anywhere above it.
    fn is_above(&self, up: &RecordId, company: &RecordId) -> bool {
        let top = model::wire_id(&up.id);
        let mut at = Some(model::wire_id(&company.id));
        // Nobody has more levels than this, and a circle of somebody else ends here too.
        for _ in 0..100 {
            match at {
                Some(id) if id == top => return true,
                Some(id) => at = self.db.company(&id.to_string()).and_then(|c| c.parent),
                None => return false,
            }
        }
        false
    }
    /// Whether what was found can belong to the open record.
    fn may_tie(&self, r: &RecordId, seek: Seek, on: &RecordId) -> bool {
        match (seek, r.kind, on.kind) {
            (Seek::Parent, ..) => self.may_name(r, on) && !self.is_above(r, on),
            (_, CrmKind::Company, CrmKind::Company) => {
                self.may_name(on, r) && !self.is_above(on, r)
            }
            _ if self.has_main(r, on.kind) => self.may_name(r, on),
            _ => self.may_name(on, r),
        }
    }
    /// The record itself holds them, in an order that somebody chose.
    pub fn has_main(&self, r: &RecordId, kind: CrmKind) -> bool {
        matches!(
            (r.kind, kind),
            (CrmKind::Contact, CrmKind::Company)
                | (CrmKind::Deal, CrmKind::Company | CrmKind::Contact)
        )
    }
    /// Brings two records together, or apart.
    fn tie(&mut self, r: &RecordId, on: &RecordId, together: bool) {
        // One of the two holds the other.
        let (holder, held) = match (r.kind, on.kind) {
            (CrmKind::Company, CrmKind::Company) => {
                // The one below names the one above.
                let up = together.then(|| model::wire_id(&r.id));
                let msg = t!("state.edited", name = self.brief_name(on, &json!({})));
                return self.save_record(msg, on, json!({ "parent": up }), None);
            }
            _ if self.has_main(r, on.kind) => (r, on),
            _ => (on, r),
        };
        let mut ids = self.held(holder, held.kind);
        let one = model::wire_id(&held.id);
        ids.retain(|x| *x != one);
        ids.extend(together.then_some(one));
        let name = self.brief_name(on, &json!({}));
        let msg = match together {
            true => t!("crm_app.linked", name = name),
            false => t!("crm_app.unlinked", name = name),
        };
        self.save_record(msg, holder, json!({ list_of(held.kind): ids }), None);
    }
    /// What fits the words in the open field, and what they would make.
    pub fn hits(&self) -> Vec<Hit> {
        let x = &self.crm.record;
        let (Some(seek), Some(r)) = (x.seek, self.record()) else {
            return vec![];
        };
        let mut asked = DefaultHasher::new();
        (seek, r, x.find.text.trim()).hash(&mut asked);
        let db = &self.db;
        let turns = [db.contacts.turn(), db.companies.turn(), db.deals.turn()];
        let [a, b, c] = turns;
        // Drawing asks again, and so does each key. Every record is looked at once for a text.
        x.found
            .get([asked.finish(), a, b, c], || self.look_for(r, seek))
            .to_vec()
    }
    fn look_for(&self, r: &RecordId, seek: Seek) -> Vec<Hit> {
        let x = &self.crm.record;
        let (kind, typed) = (seek.kind(), x.find.text.trim());
        let q = zack_proto::rules::fold(typed);
        let mut not = self.linked(r, kind);
        not.push(r.clone());
        let db = &self.db;
        let near = self.linked(r, CrmKind::Company);
        // What was linked and then archived cannot be found, and what cannot be linked is not offered.
        let mut found: Vec<(bool, bool, String, RecordId)> = vec![];
        let mut take = |id: &str, name: &str, more: &str, close: bool| {
            let folded = zack_proto::rules::fold(name);
            let hit = folded.contains(&q) || !q.is_empty() && more.to_lowercase().contains(&q);
            let on = RecordId::new(kind, id);
            // Without a word only what is close by helps.
            let wanted = hit && (!q.is_empty() || close) && !not.contains(&on);
            if wanted && self.may_tie(r, seek, &on) {
                found.push((!close, !folded.starts_with(&q), folded, on));
            }
        };
        match kind {
            CrmKind::Contact => {
                for c in &db.contacts {
                    let close = near.iter().any(|n| c.companies.contains(&n.id));
                    take(&c.id, &c.name, &c.email, close);
                }
            }
            CrmKind::Company => {
                for c in &db.companies {
                    take(
                        &c.id,
                        &c.name,
                        c.domain.as_deref().unwrap_or_default(),
                        false,
                    );
                }
            }
            CrmKind::Deal => {
                for d in &db.deals {
                    let of = d.companies.iter().flatten().map(ToString::to_string);
                    let close = of.into_iter().any(|id| near.iter().any(|n| n.id == id));
                    take(&d.id, &d.name, "", close);
                }
            }
            CrmKind::Task => {}
        }
        found.sort_unstable();
        let same = found.iter().any(|f| f.2 == q);
        let found = found.into_iter().take(6).map(|f| Hit::Record(f.3));
        let new = (!typed.is_empty() && !same).then(|| Hit::New(typed.into()));
        found.chain(new).collect()
    }
    fn found(&mut self, r: &RecordId, n: usize) {
        let Some(hit) = self.hits().get(n).cloned() else {
            return;
        };
        let Some(seek) = self.crm.record.seek.take() else {
            return;
        };
        self.crm.record.find.clear();
        let on = match hit {
            Hit::Record(on) => on,
            Hit::New(name) => {
                return self.one_step(|s| {
                    let Some(on) = s.made(r, seek.kind(), &name) else {
                        return;
                    };
                    if seek == Seek::Parent {
                        s.under(r, &on);
                    } else if s.has_main(r, on.kind) || on.kind == r.kind {
                        s.tie(r, &on, true);
                    }
                });
            }
        };
        match seek {
            Seek::Parent => self.under(r, &on),
            Seek::Of(_) => self.tie(r, &on, true),
        }
    }
    fn under(&mut self, r: &RecordId, up: &RecordId) {
        let patch = json!({ "parent": model::wire_id(&up.id) });
        let msg = t!("state.edited", name = self.brief_name(r, &patch));
        self.save_record(msg, r, patch, None);
    }
    /// A new record that belongs to this one from the start.
    fn made(&mut self, r: &RecordId, kind: CrmKind, typed: &str) -> Option<RecordId> {
        let id = |r: &RecordId| model::wire_id(&r.id);
        let owner = self.record_data(r).map(|d| d["owner"].clone());
        let owner = owner.unwrap_or_default();
        let scope = self.record_data(r).map(|d| d["scope"].clone());
        let scope = scope.unwrap_or_default();
        let (name, data) = match kind {
            CrmKind::Contact => {
                // "Anna Berg, anna@example.com" is a name and an address.
                let line = read_line(typed);
                let text = |s: String| (!s.is_empty()).then_some(s);
                let company = (r.kind == CrmKind::Company).then(|| vec![id(r)]);
                let company = company.or_else(|| {
                    let main = self.linked(r, CrmKind::Company);
                    main.first().map(|c| vec![id(c)])
                });
                let data = json!({"name": line.name, "email": text(line.email),
                    "phone": text(line.phone), "companies": company, "owner": owner, "scope": scope});
                (line.name, data)
            }
            CrmKind::Company => {
                let data = json!({"name": typed, "owner": owner, "scope": scope});
                (typed.to_owned(), data)
            }
            CrmKind::Deal => {
                let companies: Vec<Id> = match r.kind {
                    CrmKind::Company => vec![id(r)],
                    _ => self
                        .linked(r, CrmKind::Company)
                        .iter()
                        .take(1)
                        .map(id)
                        .collect(),
                };
                let contacts = (r.kind == CrmKind::Contact).then(|| vec![id(r)]);
                let me = self.me_id();
                let owner = if owner.is_null() { json!(me) } else { owner };
                let data = json!({"name": typed, "companies": companies, "contacts": contacts,
                    "owner": owner, "scope": scope});
                (typed.to_owned(), data)
            }
            CrmKind::Task => return None,
        };
        let name = name.chars().take(180).collect::<String>();
        let mut data = data;
        data["name"] = json!(name);
        let msg = t!("contacts.added", name = brief(&name));
        self.new_records(msg, vec![(kind, data)]).pop()
    }
    /// The records that the arrows go through: the list somebody came from, else all by name.
    pub fn around(&self, r: &RecordId) -> Around<'_> {
        let x = &self.crm.record;
        if x.around.contains(r) {
            return Around::List(&x.around);
        }
        let (db, kind) = (&self.db, r.kind);
        let turn = match kind {
            CrmKind::Contact => db.contacts.turn(),
            CrmKind::Company => db.companies.turn(),
            CrmKind::Deal => db.deals.turn(),
            CrmKind::Task => 0,
        };
        // The head asks for them each time it is drawn.
        Around::All(x.sorted.get([kind as u64, turn], || {
            let one = |name: &str, id: &String| (name.to_lowercase(), id.clone());
            let mut all: Vec<(String, String)> = match kind {
                CrmKind::Contact => db.contacts.iter().map(|c| one(&c.name, &c.id)).collect(),
                CrmKind::Company => db.companies.iter().map(|c| one(&c.name, &c.id)).collect(),
                CrmKind::Deal => db.deals.iter().map(|d| one(&d.name, &d.id)).collect(),
                CrmKind::Task => vec![],
            };
            all.sort_unstable();
            let all = all.into_iter();
            all.map(|(_, id)| RecordId::new(kind, id)).collect()
        }))
    }
}
/// The records before and after one, in their order.
pub enum Around<'a> {
    List(&'a [RecordId]),
    All(Arc<Vec<RecordId>>),
}
impl std::ops::Deref for Around<'_> {
    type Target = [RecordId];
    fn deref(&self) -> &[RecordId] {
        match self {
            Self::List(all) => all,
            Self::All(all) => all,
        }
    }
}
/// What to do, on which day and when: "Send the offer on Friday 14:00", "Am Freitag anrufen".
pub fn read_plan(text: &str, today: NaiveDate) -> (String, Option<NaiveDate>, Option<NaiveTime>) {
    let (words, time) = read_time(text);
    let (mut what, mut day) = read_step(&words, today);
    if day.is_none()
        && let Some(found) = zack_proto::when::find(&words, today)
        && found.rest.chars().any(char::is_alphanumeric)
    {
        let mut rest = found.rest.trim().chars();
        // What stood behind the day begins the line now.
        let first = rest.next().into_iter().flat_map(char::to_uppercase);
        what = first.chain(rest).collect();
        day = Some(found.day);
    }
    (what, day.or(time.map(|_| today)), time)
}
/// The word for what somebody writes down.
pub fn written(write: Write) -> &'static str {
    match write {
        Write::Note => t!("contacts.note"),
        Write::Call => t!("crm_app.call"),
        Write::Mail => t!("crm_app.mail"),
        Write::Meeting => t!("crm_app.meeting"),
        Write::Task => t!("crm_app.task"),
    }
}
/// How something ended, in words. A key that nobody here knows is no word for anybody.
pub fn outcome(key: &str) -> &'static str {
    match key {
        "connected" => t!("crm_app.outcome_connected"),
        "no_answer" => t!("crm_app.outcome_no_answer"),
        "busy" => t!("crm_app.outcome_busy"),
        "voicemail" => t!("crm_app.outcome_voicemail"),
        "wrong_number" => t!("crm_app.outcome_wrong_number"),
        "planned" => t!("crm_app.outcome_planned"),
        "done" => t!("crm_app.outcome_done"),
        "moved" => t!("crm_app.outcome_moved"),
        "no_show" => t!("crm_app.outcome_no_show"),
        "canceled" => t!("crm_app.outcome_canceled"),
        _ => "",
    }
}
/// One can type in it. Everything else is chosen.
pub fn typeable(f: &Known) -> bool {
    !matches!(
        f.holds(),
        Holds::Yesno | Holds::Choice | Holds::Choices | Holds::One(_) | Holds::Many(_)
    )
}
/// The time something happened at, as it is read next to it.
pub fn is_ahead(at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    at > now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_read_from_one_line() {
        // A Sunday.
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d);
        let new_year = NaiveDate::from_ymd_opt(2027, 1, 1);
        let at = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        for (text, what, on, time) in [
            ("Send the offer on Friday", "Send the offer", new_year, None),
            (
                "Am Freitag das Angebot schicken",
                "Das Angebot schicken",
                new_year,
                None,
            ),
            (
                "Send the offer tomorrow 9:30",
                "Send the offer",
                day(28),
                at(9, 30),
            ),
            ("Call Tom 14:30", "Call Tom", day(27), at(14, 30)),
            ("Think about it", "Think about it", None, None),
        ] {
            assert_eq!(read_plan(text, today), (what.into(), on, time), "{text}");
        }
    }
}
