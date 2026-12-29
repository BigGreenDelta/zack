//! An open customer: the facts on it, its people, what happened with them, and what somebody writes
//! down. The name, the words in the box and the panel itself are the ones of an issue.
use super::contacts::{brief, read_step};
use super::crm::{Asker, CrmAct, Field};
use super::crm_field::{self as field, read_time};
use super::*;
use crate::model::{self, Customer, Direction, Names, Note, NoteKind, StageKind, TaskKind};
use crate::sync::{No, Seen};
use chrono::{NaiveDate, NaiveTime};
use rune::{Key, KeyEvent};
use std::collections::HashMap;
use zack_proto::crm_fields::{self, Holds, Known};

/// What somebody writes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Write {
    #[default]
    Note,
    Call,
    /// A call that nobody answered.
    Unreached,
    Meeting,
}
impl Write {
    pub const ALL: [Write; 4] = [Write::Note, Write::Call, Write::Unreached, Write::Meeting];
    pub fn name(self) -> &'static str {
        match self {
            Write::Note => t!("contacts.note"),
            Write::Call => t!("crm_app.call"),
            Write::Unreached => t!("crm_app.outcome_no_answer"),
            Write::Meeting => t!("crm_app.meeting"),
        }
    }
    pub fn icon(self) -> &'static rune::Icon {
        match self {
            Write::Note => &icons::PEN,
            Write::Call | Write::Unreached => &icons::PHONE,
            Write::Meeting => &icons::USERS,
        }
    }
}
/// What a line at the end of a section adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Adding {
    Step,
    Person,
    /// A new field of the team's own.
    Fact,
}

#[derive(Clone, Debug)]
pub enum Do {
    /// Changes a field in place: types in it, chooses in it, or turns it around.
    Edit(RecordId, String),
    Put(RecordId, String, Value),
    /// Puts one of several into a field, or takes it out.
    Turn(RecordId, String, Value),
    /// What was typed in a field is done.
    Typed,
    WriteMenu,
    Write(Write),
    More(String),
    Fix(String),
    Forget(String),
    /// Shows what happened before.
    Older,
    /// Shows everything about a person, or only how to reach them.
    Who(String),
    Away(String),
    New(Adding),
    Added,
    /// Shows every step or person, or only the first ones.
    All(Adding),
    /// The fields that say nothing yet, and what else a customer can get.
    Plus(RecordId),
    /// A field of the team with this name for records like this one.
    Field(RecordId, String, zack_proto::FieldType),
    /// Another deal with the same customer.
    Deal,
    /// Everything that can be done with the customer.
    Menu,
}
impl From<Do> for Act {
    fn from(act: Do) -> Self {
        Act::Crm(CrmAct::Record(act))
    }
}
/// The field somebody types in.
struct Open {
    on: RecordId,
    name: String,
    was: String,
    seen: Option<Seen>,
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

/// What this module remembers of the open customer.
#[derive(Default)]
pub struct Local {
    /// The ID of the row that everything below belongs to.
    of: Option<String>,
    open: Option<Open>,
    pub text: TextEdit,

    pub write: Write,
    /// What comes after it, and becomes an issue.
    pub then: TextEdit,

    /// The entry whose words are being corrected.
    pub fix: Option<String>,
    fix_was: String,
    fix_seen: Option<Seen>,
    pub words: TextEdit,
    past: Past,
    shown: usize,

    /// The person of whom everything is shown.
    pub who: Option<String>,
    pub adding: Option<Adding>,
    /// The sections that show all they have.
    pub all: HashSet<Adding>,
    pub line: TextEdit,
    /// Half-typed text about customers that are not open, by their ID, until they are.
    half: HashMap<String, Value>,
}
impl Local {
    /// The field somebody types in.
    pub fn typing(&self, on: &RecordId) -> Option<&str> {
        self.open.as_ref().filter(|o| o.on == *on).map(|o| &*o.name)
    }
    /// The same, whatever it belongs to.
    pub fn open_field(&self) -> Option<&str> {
        self.open.as_ref().map(|o| &*o.name)
    }
    pub fn failed(&self) -> bool {
        self.past.failed
    }
    fn typed_half(&self) -> Option<Value> {
        let fix = self.fix.as_ref().map(|id| json!([id, self.words.text]));
        let write = Write::ALL.iter().position(|w| *w == self.write);
        let line = self
            .adding
            .filter(|x| *x != Adding::Fact && typed(&self.line));
        let line = line.map(|what| json!([what == Adding::Person, self.line.text]));
        let any = typed(&self.then) || fix.is_some() || line.is_some() || write != Some(0);
        any.then(|| json!({"write": write, "then": self.then.text, "fix": fix, "line": line}))
    }
    fn lay_by(&mut self) {
        if let (Some(of), Some(half)) = (&self.of, self.typed_half()) {
            self.half.insert(of.clone(), half);
        }
        self.then.clear();
        (self.fix, self.adding, self.write) = (None, None, Write::Note);
    }
    fn take_half(&mut self) {
        let Some(v) = self.of.as_ref().and_then(|of| self.half.remove(of)) else {
            return;
        };
        let write = v["write"].as_u64().unwrap_or(0) as usize;
        self.write = Write::ALL.get(write).copied().unwrap_or_default();
        self.then = TextEdit::new(v["then"].as_str().unwrap_or_default());
        if let Some(id) = v["fix"][0].as_str() {
            self.fix = Some(id.into());
            self.words = TextEdit::new(v["fix"][1].as_str().unwrap_or_default());
            // Words that come back count as typed.
            self.fix_was.clear();
        }
        if let Some(line) = v["line"][1].as_str() {
            let person = v["line"][0] == true;
            self.adding = Some(if person { Adding::Person } else { Adding::Step });
            self.line = TextEdit::new(line);
        }
    }
}

/// The parts of an address that is shown and typed as one.
const PLACE: [&str; 4] = ["address", "zip", "city", "country"];
/// Fields with a place of their own on the panel, or that nobody types.
const ELSEWHERE: [&str; 16] = [
    "name",
    "companies",
    "contacts",
    "stage",
    "pipeline",
    "currency",
    "owner",
    "project",
    "labels",
    "scope",
    "zip",
    "city",
    "country",
    "domains",
    "parent",
    "next",
];
/// The ones that everybody has of a person, also as long as they are empty.
const REACH: [&str; 3] = ["role", "email", "phone"];

pub(super) fn act(s: &mut State, act: Do) {
    // Whatever somebody does next, what they typed in a field is kept.
    if !matches!(act, Do::Typed) {
        leave_field(s, true);
    }
    let Some(r) = s.record() else { return };
    match act {
        Do::Edit(on, name) => s.edit_field(&on, name),
        Do::Put(on, name, value) => s.put_field(&on, &name, field::patch(&name, value)),
        Do::Turn(on, name, value) => {
            let data = s.record_data(&on).unwrap_or_default();
            let mut all = field::value(&data, &name)
                .as_array()
                .cloned()
                .unwrap_or_default();
            match all.iter().position(|v| *v == value) {
                Some(at) => drop(all.remove(at)),
                None => all.push(value),
            }
            let own = name.starts_with("fields.") && all.is_empty();
            let new = if own { Value::Null } else { json!(all) };
            s.put_field(&on, &name, field::patch(&name, new));
        }
        Do::Typed => drop(leave_field(s, false)),
        Do::WriteMenu => {
            let item = |w: Write| MenuItem {
                glyph: Glyph::Icon(w.icon()),
                text: w.name().into(),
                on: w == s.crm.record.write,
                act: Do::Write(w).into(),
            };
            let items = Write::ALL.map(item).into();
            s.menu(About::Nothing, "", "record-write", items);
        }
        Do::Write(write) => {
            s.crm.record.write = write;
            s.crm.focus = Some("comment".into());
        }
        Do::More(id) => {
            // What an import brought stays as it came.
            let Some(n) = s.db.notes.by_id(&id).cloned() else {
                return;
            };
            let item = |icon, text: &str, act: Do| MenuItem {
                glyph: Glyph::Icon(icon),
                text: text.into(),
                on: false,
                act: act.into(),
            };
            // The words are of whoever wrote them. The server refuses them from anybody else.
            let fix = s.db.is_mine(&n.who);
            let fix = fix.then(|| item(&icons::PEN, t!("contacts.edit"), Do::Fix(id.clone())));
            let away = item(
                &icons::ARCHIVE,
                t!("contacts.remove"),
                Do::Forget(id.clone()),
            );
            let away = s.may_forget(&n).then_some(away);
            let items = fix.into_iter().chain(away).collect();
            s.menu(About::Nothing, "", &format!("entry-more-{id}"), items);
        }
        Do::Fix(id) => {
            let Some(n) = s.db.notes.by_id(&id).cloned() else {
                return;
            };
            // The words of another entry are saved first.
            leave_fix(s);
            let x = &mut s.crm.record;
            x.words = TextEdit::new(n.text.clone());
            (x.fix_was, x.fix) = (n.text.clone(), Some(id));
            x.fix_seen = s.live.as_ref().map(|h| h.seen("note.save", &n.id));
            s.crm.focus = Some("record-fix".into());
        }
        Do::Forget(id) => {
            let msg = t!("crm_app.entry_removed");
            s.save_activity(msg, &id, json!({"archived": true}), None);
        }
        Do::Older => {
            s.crm.record.shown += SHOWN;
            s.ask_older();
            if s.past.more {
                s.earlier_past();
            }
        }
        Do::Who(id) => {
            let x = &mut s.crm.record.who;
            *x = (x.as_ref() != Some(&id)).then_some(id);
        }
        Do::Away(id) => {
            let on = RecordId::new(CrmKind::Contact, id);
            let name = brief(s.db.record_name(&on).unwrap_or_default());
            let msg = t!("contacts.removed", name = name);
            s.save_record(msg, &on, json!({"archived": true}), None);
        }
        Do::New(what) => {
            let x = &mut s.crm.record;
            if x.adding != Some(what) {
                (x.adding, x.line) = (Some(what), TextEdit::default());
            }
            s.crm.focus = Some("record-line".into());
        }
        Do::Added => add_typed(s),
        Do::All(what) => {
            let all = &mut s.crm.record.all;
            if !all.remove(&what) {
                all.insert(what);
            }
        }
        Do::Plus(on) => {
            let own = s.record_fields(on.kind);
            let empty = s.facts(&on, &own, false).into_iter();
            let empty = empty.map(|f| MenuItem {
                glyph: Glyph::Icon(field_icon(&f.name())),
                text: field::name(&f).into(),
                on: false,
                act: Do::Edit(on.clone(), f.name().into_owned()).into(),
            });
            let mut items: Vec<_> = empty.collect();
            if on != r && on.kind == CrmKind::Contact {
                return s.menu(About::Nothing, "", "person-more", items);
            }
            // A company has fields of its own beside those of its deal.
            let named = s.db.customer_at(&r.id).and_then(|c| c.named());
            if let Some(firm) = named.filter(|n| *n != on && n.kind == CrmKind::Company) {
                let own = s.record_fields(firm.kind);
                let empty = s.facts(&firm, &own, false).into_iter();
                items.extend(empty.map(|f| MenuItem {
                    glyph: Glyph::Icon(field_icon(&f.name())),
                    text: field::name(&f).into(),
                    on: false,
                    act: Do::Edit(firm.clone(), f.name().into_owned()).into(),
                }));
            }
            for (field, icon) in [("project", &icons::PROJECT), ("labels", &icons::TAG)] {
                let ask = crm_lists::Do::Ask(field, vec![r.id.clone()]);
                let known = crm_fields::find(CrmKind::Deal, field, &[]);
                items.extend(known.map(|f| MenuItem {
                    glyph: Glyph::Icon(icon),
                    text: field::name(&f).into(),
                    on: false,
                    act: ask.into(),
                }));
            }
            items.push(MenuItem {
                glyph: Glyph::Icon(&icons::PLUS),
                text: t!("crm_box.another_deal").into(),
                on: false,
                act: Do::Deal.into(),
            });
            items.extend(s.db.is_admin().then(|| MenuItem {
                glyph: Glyph::Icon(&icons::PLUS),
                text: t!("crm_field.new").into(),
                on: false,
                act: Do::New(Adding::Fact).into(),
            }));
            s.menu(About::Nothing, "", "prop-more", items);
        }
        Do::Field(_, name, zack_proto::FieldType::Choice) => {
            let x = &mut s.crm.record;
            (x.adding, x.line) = (Some(Adding::Fact), TextEdit::new(format!("{name}: ")));
            s.crm.focus = Some("record-line".into());
        }
        Do::Field(on, name, of) => s.make_field(&on, &name, of, &[]),
        Do::Deal => {
            let Some(c) = s.db.customer_at(&r.id) else {
                return;
            };
            let mut deal = s.deal_for(&c);
            // Two rows of one company are told apart by it.
            let more =
                s.db.deals_of(&c.named().map_or(String::new(), |r| r.id))
                    .len();
            if more > 0 {
                deal["name"] = json!(format!("{} {}", c.name(), more + 1));
            }
            let msg = t!("contacts.added", name = brief(c.name()));
            let new = s.new_records(msg, vec![(CrmKind::Deal, deal)]).pop();
            if let Some(new) = new {
                s.apply(Act::Open(new.id));
            }
        }
        Do::Menu => {
            let on = On::Customers(vec![r.id]);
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
    }
}
pub fn field_icon(name: &str) -> &'static rune::Icon {
    match name {
        "cents" => &icons::DEAL,
        "website" | "domain" | "linkedin" => &icons::LINK,
        "address" => &icons::COMPANY,
        "phone" | "mobile" => &icons::PHONE,
        "email" | "emails" => &icons::MAIL,
        "close_on" => &icons::CALENDAR,
        "role" => &icons::USER,
        _ => &icons::TASK,
    }
}
fn add_typed(s: &mut State) {
    let typed = s.crm.record.line.text.trim().to_owned();
    let (Some(what), Some(r)) = (s.crm.record.adding, s.record()) else {
        return;
    };
    if typed.is_empty() {
        s.crm.record.adding = None;
        return;
    }
    s.crm.record.line.clear();
    match what {
        Adding::Step => s.plan_step(&r.id, &typed),
        Adding::Person => s.add_person(&r.id, &typed),
        Adding::Fact => {
            s.crm.record.adding = None;
            let on = s.db.customer_at(&r.id).and_then(|c| c.named());
            return s.new_field(&on.unwrap_or(r), &typed);
        }
    }
    // The next one can be typed at once.
    s.crm.focus = Some("record-line".into());
}

/// A customer opened, or the panel shows none any more.
pub(super) fn opened(s: &mut State) {
    let now = s.record().map(|r| r.id);
    if s.crm.record.of == now {
        return;
    }
    // Whatever took the customer away: what stands in a field is saved, or waits.
    s.crm_commit();
    let x = &mut s.crm.record;
    x.lay_by();
    x.shown = SHOWN;
    x.all.clear();
    x.past = Past::default();
    x.of = now;
    x.take_half();
    s.ask_older();
}
/// The open customer has another row now.
pub(super) fn renamed(s: &mut State, new: &str) {
    s.crm.record.of = Some(new.into());
    s.load_inspector();
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    opened(s);
    let gone = |id: &String| s.db.notes.by_id(id).is_none();
    if s.crm.record.fix.as_ref().is_some_and(gone) {
        // Somebody removed the entry while this person corrected it. The words become a new one.
        let x = &mut s.crm.record;
        x.fix = None;
        let both = [&s.comment, &x.words].map(|e| e.text.trim().to_owned());
        let both = both.into_iter().filter(|t| !t.is_empty());
        let writing = std::mem::take(&mut x.words.focused);
        caret::put(&mut s.comment, &both.collect::<Vec<_>>().join("\n"));
        s.comment.focused |= writing;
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
    let Some((r, name)) = s
        .crm
        .record
        .open
        .as_ref()
        .map(|o| (o.on.clone(), o.name.clone()))
    else {
        return;
    };
    let own = s.record_fields(r.kind);
    let Some((f, data)) = field::find(r.kind, &name, &own).zip(s.record_data(&r)) else {
        // Somebody archived it. The server says so, and the words come back as a question.
        leave_field(s, true);
        s.crm.record.open = None;
        return;
    };
    let now = s.fact_typed(&f, &data);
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

/// What saving the open field would send, for the disk: the words outlive a crash, and the time while
/// the team has this part off.
pub(super) fn edited(s: &State) -> Option<Value> {
    let x = &s.crm.record;
    let open = x.open.as_ref()?;
    let typed = x.text.text.trim();
    let own = s.record_fields(open.on.kind);
    let f = field::find(open.on.kind, &open.name, &own)?;
    let patch = s
        .fact_read(&f, typed)
        .ok()
        .filter(|_| typed != open.was.trim())?;
    Some(as_edit(&open.on, patch, open.seen.as_ref()))
}
fn as_edit(on: &RecordId, patch: Value, seen: Option<&Seen>) -> Value {
    let seen = seen.map(Seen::written);
    json!({"record": {"kind": on.kind, "id": on.id}, "patch": patch, "seen": seen})
}
/// The same for the name at the top of the panel.
pub(super) fn renames(s: &State) -> Option<Value> {
    let on = s.record().and_then(|r| s.db.customer_at(&r.id)?.named())?;
    let old = &s.inspector_base.as_ref()?.0;
    let new: String = s.title_edit.text.trim().chars().take(180).collect();
    let patch = json!({ "name": new });
    let new = !new.is_empty() && new != old.trim();
    new.then(|| as_edit(&on, patch, s.inspector_seen.as_ref()))
}
/// The same from an earlier window, without what the record says by now.
pub(super) fn finish(s: &mut State, r: &RecordId, mut patch: Value, seen: Option<Seen>) {
    let now = s.record_data(r).unwrap_or_default();
    let differs = |now: &Value, new: &Value| {
        let empty = |v: &Value| field::is_empty(v);
        now != new && !(empty(now) && empty(new))
    };
    if let Some(own) = patch["fields"].as_object_mut() {
        own.retain(|k, new| differs(&now["fields"][k], new));
    }
    if let Some(all) = patch.as_object_mut() {
        all.retain(|k, new| match k == "fields" {
            true => new.as_object().is_some_and(|own| !own.is_empty()),
            false => differs(&now[k], new),
        });
    }
    if patch.as_object().is_none_or(|all| all.is_empty()) {
        return;
    }
    let msg = t!("state.edited", name = s.brief_name(r, &patch));
    let mut all = vec![(r.clone(), patch.clone(), seen)];
    // Its deals are called like it until somebody calls one otherwise.
    if !patch["name"].is_null() && r.kind != CrmKind::Deal {
        let same = s.db.deals_of(&r.id).into_iter();
        let same = same.filter(|d| json!(d.name) == now["name"]);
        let same = same.map(|d| RecordId::new(CrmKind::Deal, &*d.id));
        all.extend(same.map(|d| (d, json!({"name": patch["name"]}), None)));
    }
    s.save_all(msg, all);
}
/// The part is off: nothing of it can be saved now.
pub(super) fn shut(s: &mut State) {
    s.crm.record.open = None;
}

/// Saves what was typed in a field. `away`: the person goes somewhere else, so the field closes also
/// when its text means nothing. While its record is there it stays, or the words were gone. False: it
/// is still open.
fn leave_field(s: &mut State, away: bool) -> bool {
    let Some(open) = s.crm.record.open.take() else {
        return true;
    };
    let typed = s.crm.record.text.text.trim().to_owned();
    if typed == open.was.trim() {
        return true;
    }
    let own = s.record_fields(open.on.kind);
    let Some(f) = field::find(open.on.kind, &open.name, &own) else {
        return true;
    };
    match s.fact_read(&f, &typed) {
        Ok(patch) => {
            let msg = t!("state.edited", name = s.brief_name(&open.on, &patch));
            s.save_record(msg, &open.on, patch, open.seen);
        }
        Err(why) => {
            s.warn(why.says(), ToastAct::None);
            if !away || s.record().map(|r| r.id) == s.crm.record.of {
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
    let msg = t!("crm_app.entry_edited");
    s.save_activity(msg, &id, json!({ "text": text }), seen);
}

/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, typing: bool, tx: &mut Tx) -> bool {
    if typing {
        let x = &s.crm.record;
        // Tab goes on to the next field, and what was typed is kept.
        if e.key == Key::Tab && x.text.focused && !e.mods.cmd {
            let next = s.beside_field(e.mods.shift);
            let Some((on, next)) = next else { return false };
            tx.instant();
            s.run(Do::Edit(on, next).into(), tx);
            return true;
        }
        return false;
    }
    let plain = e.mods == rune::Mods::default();
    if plain && matches!(&e.key, Key::Text(c) if matches!(&**c, "n" | "N")) {
        s.pointer = false;
        tx.instant();
        tx.focus_when_shown("comment", false);
        return true;
    }
    false
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let x = &s.crm.record;
    let Some(of) = x.of.as_ref().filter(|of| s.open.as_ref() == Some(of)) else {
        return vec![];
    };
    let mut all: Vec<Field> = vec![("record-then", of, x.then.focused)];
    if let Some(open) = &x.open {
        all.push(("record-field", &open.name, x.text.focused));
    }
    if let Some(id) = &x.fix {
        all.push(("record-fix", id, x.words.focused));
    }
    if x.adding.is_some() {
        all.push(("record-line", of, x.line.focused));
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
        all.insert(of.clone(), half);
    }
    match all.is_empty() {
        true => Value::Null,
        false => json!(all),
    }
}
/// What was typed about a contact in a window before 1.1. The words are those of its box now.
pub(super) fn from_before(s: &mut State, v: &Value) {
    let id = v["contact"].as_str().unwrap_or_default();
    let on = s.db.row_of(&RecordId::new(CrmKind::Contact, id));
    let id = on.map_or(id.to_owned(), |r| r.id);
    let words = v["note"].as_str().filter(|w| !w.trim().is_empty());
    if let Some(words) = words {
        s.comments.insert(id.clone(), TextEdit::new(words));
    }
    let write = if v["meeting"] == true {
        Write::Meeting
    } else {
        Write::Note
    };
    let write = Write::ALL.iter().position(|w| *w == write);
    let half = json!({"write": write, "then": v["step"], "fix": v["fix"]});
    bring_back(s, json!({ id: half }));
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
/// The box is sent: what happened, and what comes after it as an issue, in one step.
pub(super) fn write_down(s: &mut State) {
    let Some(r) = s.record() else { return };
    let x = &s.crm.record;
    let (text, then) = (
        s.comment.text.trim().to_owned(),
        x.then.text.trim().to_owned(),
    );
    let write = x.write;
    let nothing = text.is_empty() && write != Write::Unreached;
    if nothing && then.is_empty() {
        return;
    }
    if text.chars().count() > 20_000 {
        return s.warn(t!("crm_app.too_long", most = 20_000), ToastAct::None);
    }
    let note = (!nothing).then(|| Note {
        kind: match write {
            Write::Note => NoteKind::Note,
            Write::Call | Write::Unreached => NoteKind::Call,
            Write::Meeting => NoteKind::Meeting,
        },
        // The server wants words, and how a call ended is said by its outcome.
        title: match text.is_empty() {
            true => write.name().into(),
            false => String::new(),
        },
        text,
        outcome: match write {
            Write::Call => "connected".into(),
            Write::Unreached => "no_answer".into(),
            _ => String::new(),
        },
        direction: matches!(write, Write::Call | Write::Unreached).then_some(Direction::Out),
        about: s.concerns(&r.id),
        ..Note::blank("", s.now())
    });
    s.one_step(|s| {
        if let Some(note) = note {
            s.new_activity(t!("crm_app.written_down"), note, None);
        }
        if !then.is_empty() {
            s.plan_step(&r.id, &then);
        }
    });
    s.comment.clear();
    s.crm.record.then.clear();
    s.crm.record.write = Write::Note;
}

impl State {
    /// Whoever wrote it takes it away, and whoever looks after the customer.
    fn may_forget(&self, n: &Note) -> bool {
        let c = self.record().and_then(|r| self.db.customer_at(&r.id));
        let keeps = c.is_some_and(|c| self.db.is_mine(&c.owner(&self.db)));
        keeps || self.db.is_mine(&n.who)
    }
    /// The name in a message, which may be the one that just changed.
    fn brief_name(&self, r: &RecordId, patch: &Value) -> String {
        let new = patch["name"].as_str();
        brief(new.or(self.db.record_name(r)).unwrap_or_default())
    }

    // ── Facts ──────────────────────────────────────────────────────────────

    /// The fields of a record that say something, or those that do not. What has its own place on the
    /// panel is not among them.
    pub fn facts<'a>(&self, r: &RecordId, own: &'a [model::Field], filled: bool) -> Vec<Known<'a>> {
        let data = self.record_data(r).unwrap_or_default();
        let says = |f: &Known| {
            let name = f.name();
            let v = field::value(&data, &name);
            let place = name == "address" && PLACE.iter().any(|p| !field::is_empty(&data[p]));
            !field::is_empty(v) && *v != false || place
        };
        // The address of the company says where its page is, unless somebody wrote it down.
        let domain = |f: &Known| f.name() == "domain" && (!filled || !data["website"].is_null());
        let reach = |f: &Known| r.kind == CrmKind::Contact && REACH.contains(&&*f.name());
        let all = crm_fields::all(r.kind, own).into_iter();
        let all = all.filter(|f| f.edits() && !ELSEWHERE.contains(&&*f.name()) && !domain(f));
        // What a deal is about stands in its history, and nobody asks for a reason before it is lost.
        let quiet = |f: &Known| r.kind == CrmKind::Deal && matches!(&*f.name(), "about" | "reason");
        all.filter(|f| (says(f) || reach(f)) == filled && (filled || !quiet(f)))
            .collect()
    }
    /// What a fact says. An address is one, although it is kept in parts.
    pub fn fact_said(&self, f: &Known, data: &Value) -> String {
        match &*f.name() {
            "address" => address(data),
            name => self.field_said(f, field::value(data, name), data),
        }
    }
    fn fact_typed(&self, f: &Known, data: &Value) -> String {
        match &*f.name() {
            "address" => address(data),
            name => self.field_typed(f, field::value(data, name), data),
        }
    }
    fn fact_read(&self, f: &Known, typed: &str) -> Result<Value, field::Unfit> {
        let mut patch = self.field_read(f, typed)?;
        if f.name() == "address" {
            for part in &PLACE[1..] {
                patch[part] = Value::Null;
            }
        }
        Ok(patch)
    }
    /// The field after the one somebody types in, or before it, as long as one can type there too.
    fn beside_field(&self, up: bool) -> Option<(RecordId, String)> {
        let open = self.crm.record.open.as_ref()?;
        let own = self.record_fields(open.on.kind);
        let mut all = self.facts(&open.on, &own, true);
        all.retain(typeable);
        let mut names: Vec<String> = all.iter().map(|f| f.name().into_owned()).collect();
        if open.on.kind == CrmKind::Contact {
            names.insert(0, "name".into());
        }
        let at = names.iter().position(|n| *n == open.name)?;
        let at = if up { at.checked_sub(1)? } else { at + 1 };
        Some((open.on.clone(), names.get(at)?.clone()))
    }
    fn edit_field(&mut self, r: &RecordId, name: String) {
        let own = self.record_fields(r.kind);
        let Some((f, data)) = field::find(r.kind, &name, &own).zip(self.record_data(r)) else {
            return;
        };
        let v = field::value(&data, &name);
        if f.holds() == Holds::Yesno {
            return self.put_field(r, &name, field::patch(&name, json!(*v != true)));
        }
        if !typeable(&f) {
            let several = matches!(f.holds(), Holds::Many(_) | Holds::Choices);
            let all = self.field_choices(&f, v, data["scope"] == "private");
            let items = all.into_iter().map(|c| MenuItem {
                glyph: c.glyph,
                text: c.text,
                on: c.on,
                act: match several {
                    true => Do::Turn(r.clone(), name.clone(), c.value).into(),
                    false => Do::Put(r.clone(), name.clone(), c.value).into(),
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
            let anchor = match field::is_empty(v) {
                true => "prop-more".into(),
                false => format!("field-{name}"),
            };
            let about = About::Record(r.clone(), known);
            return self.menu(about, field::name(&f), &anchor, items);
        }
        if r.kind == CrmKind::Contact {
            // It stands with the person.
            self.crm.record.who = Some(r.id.clone());
        }
        let was = self.fact_typed(&f, &data);
        let mut text = TextEdit::new(was.clone());
        // Typing replaces it, and an arrow goes into it.
        (text.anchor, text.focus) = (0, was.len());
        let seen = self.record_seen(r);
        self.crm.record.text = text;
        let on = r.clone();
        self.crm.record.open = Some(Open {
            on,
            name,
            was,
            seen,
        });
        self.crm.focus = Some("record-field".into());
    }
    fn put_field(&mut self, r: &RecordId, name: &str, patch: Value) {
        let data = self.record_data(r).unwrap_or_default();
        if field::value(&data, name) == field::value(&patch, name) {
            return;
        }
        let msg = t!("state.edited", name = self.brief_name(r, &patch));
        self.save_record(msg, r, patch, None);
    }

    // ── What happened ──────────────────────────────────────────────────────

    /// Asks for the next page of what an import brought.
    fn ask_older(&mut self) {
        let c = self.record().and_then(|r| self.db.customer_at(&r.id));
        let Some(r) = c.and_then(|c| c.named()) else {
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
    /// What happened with a customer, newest first. What names only another deal belongs there.
    pub fn timeline(&self, c: &Customer) -> Vec<&Note> {
        let all = c.records();
        let mut notes: Vec<&Note> = vec![];
        for r in &all {
            notes.extend(self.db.notes_of(&r.id));
        }
        let older = self.crm.record.past.notes.iter();
        notes.extend(older.filter(|n| self.db.notes.by_id(&n.id).is_none()));
        let own = c.deal.map(|d| &*d.id);
        let mut seen = HashSet::new();
        notes.retain(|n| {
            let mut deals = n.about.iter().filter(|r| r.kind == CrmKind::Deal);
            let mine = deals.clone().next().is_none() || deals.any(|r| Some(&*r.id) == own);
            mine && seen.insert(&*n.id)
        });
        notes.sort_by_key(|n| std::cmp::Reverse(n.at));
        notes
    }
    /// How much of it is drawn, and whether there is more to ask for.
    pub fn past_shown(&self, all: usize) -> (usize, bool) {
        let shown = self.crm.record.shown.max(SHOWN);
        (shown, all > shown || self.crm.record.past.cursor.is_some())
    }
    /// What something is about that happens here: the deal, the company, and whom one talks to. Of
    /// what everybody sees nothing private is named: a note would be hidden from the others, and the
    /// server refuses a task.
    fn concerns(&self, id: &str) -> Vec<RecordId> {
        let Some(c) = self.db.customer_at(id) else {
            return vec![];
        };
        let main = c.main();
        let named = c.deal.and_then(|d| d.contacts.as_ref()).map_or(1, Vec::len);
        let most = c.people.len().min(named.max(1));
        let few = Customer {
            people: c.people[..most].to_vec(),
            ..c
        };
        let mut all = few.records();
        all.retain(|x| self.db.is_private_customer(&main) || !self.db.is_private_customer(x));
        all.sort();
        all
    }
    /// "Send the offer on Friday 14:00" is what to do and when.
    pub fn plan_step(&mut self, id: &str, text: &str) {
        let Some(c) = self.db.customer_at(id) else {
            return;
        };
        let (what, day, time) = read_plan(text, self.today());
        let title: String = what.chars().take(180).collect();
        let desc = if title == what { String::new() } else { what };
        let (main, project) = (c.main(), c.project(&self.db));
        let private = self.db.is_private_customer(&main);
        let task = Issue {
            about: self.concerns(id),
            task: Some(TaskKind::Todo),
            who: self.db.me.clone(),
            due: day.map(|d| self.due_on(d)),
            due_time: time.map_or(String::new(), |t| t.format("%H:%M").to_string()),
            desc,
            private,
            project,
            ..Issue::new("", &title, Stored::Todo)
        };
        let msg = match day {
            Some(day) => t!("crm_app.task_for", day = self.day_words(day)),
            None => t!("crm_app.task_added").into(),
        };
        self.new_task(msg, task);
    }
    /// "Anna Berg, anna@example.com, 030 5550199" comes to the customer. Whoever has that address
    /// already is the same person.
    fn add_person(&mut self, id: &str, text: &str) {
        let l = crm_lists::read_line(text, true);
        let Some(c) = self.db.customer_at(id) else {
            return;
        };
        if l.person.is_empty() {
            return;
        }
        let deal = c
            .deal
            .map(|d| (d.id.clone(), d.contacts.clone().unwrap_or_default()));
        let firm = c.firm.map(|c| model::wire_id(&c.id));
        let main = self.record_data(&c.main()).unwrap_or_default();
        let mail = |c: &&Arc<Contact>| {
            let mut all = std::iter::once(&c.email).chain(&c.emails);
            !l.email.is_empty() && all.any(|m| m.eq_ignore_ascii_case(&l.email))
        };
        let known = self.db.contacts.iter().find(mail).map(|c| (**c).clone());
        let some = |t: &str| (!t.is_empty()).then(|| t.to_owned());
        let name: String = l.person.chars().take(180).collect();
        let msg = t!("contacts.added", name = brief(&name));
        self.one_step(|s| {
            let id = match known {
                Some(c) => {
                    let ids = c.companies.iter().map(|id| model::wire_id(id));
                    let mut ids: Vec<_> = ids.collect();
                    if let Some(firm) = firm.filter(|f| !ids.contains(f)) {
                        ids.push(firm);
                        let on = RecordId::new(CrmKind::Contact, &*c.id);
                        s.save_record(msg.clone(), &on, json!({ "companies": ids }), None);
                    }
                    c.id
                }
                None => {
                    let new = json!({"name": name, "email": some(&l.email), "role": some(&l.role),
                        "phone": some(&l.phone), "companies": firm.map(|f| [f]),
                        "owner": main["owner"], "scope": main["scope"]});
                    let new = s
                        .new_records(msg.clone(), vec![(CrmKind::Contact, new)])
                        .pop();
                    new.map(|r| r.id).unwrap_or_default()
                }
            };
            // Without a company the deal alone knows its people.
            if let Some((deal, mut people)) = deal.filter(|_| firm.is_none()) {
                people.push(model::wire_id(&id));
                let on = RecordId::new(CrmKind::Deal, deal);
                s.save_record(msg, &on, json!({ "contacts": people }), None);
            }
        });
    }
    /// The deal of the open customer was lost, and nobody wrote anything down since.
    pub fn asks_why(&self) -> bool {
        let c = self.record().and_then(|r| self.db.customer_at(&r.id));
        let Some((d, c)) = c.and_then(|c| Some((c.deal?, c))) else {
            return false;
        };
        let lost = c.stage.is_some_and(|x| x.kind == StageKind::Lost) && d.reason.is_none();
        lost && self
            .timeline(&c)
            .first()
            .is_none_or(|n| n.at < d.stage_since)
    }
}
fn address(data: &Value) -> String {
    let part = |k: &str| data[k].as_str().unwrap_or_default().trim().to_owned();
    let town = format!("{} {}", part("zip"), part("city"));
    let all = [part("address"), town.trim().to_owned(), part("country")];
    let all: Vec<_> = all.into_iter().filter(|x| !x.is_empty()).collect();
    all.join(", ")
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
/// One can type in it. Everything else is chosen.
pub fn typeable(f: &Known) -> bool {
    !matches!(
        f.holds(),
        Holds::Yesno | Holds::Choice | Holds::Choices | Holds::One(_) | Holds::Many(_)
    )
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
