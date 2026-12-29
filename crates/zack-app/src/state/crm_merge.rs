//! Two records that are the same: how they are found, what the one that stays will look like, and the
//! server that makes one of them, or two again.
use super::crm::{Asker, CrmAct, Field};
use super::*;
use crate::model::wire_id;
use crate::sync::No;
use rune::{KeyEvent, TextEdit};
use std::collections::HashMap;
use zack_proto::Rev;
use zack_proto::crm_fields::{self, Holds, Known, Points};

/// More pairs than anybody goes through at once. Merged ones make room for the next.
const PAIRS: usize = 100;
/// What stands below the field while somebody looks for the other one.
const FOUND: usize = 8;
/// Legal forms, which two spellings of a company differ by.
const FORMS: &[&str] = &[
    "ag",
    "bv",
    "co",
    "company",
    "corp",
    "corporation",
    "eg",
    "ev",
    "gbr",
    "gmbh",
    "inc",
    "kg",
    "kgaa",
    "limited",
    "llc",
    "llp",
    "ltd",
    "mbh",
    "ohg",
    "oy",
    "plc",
    "sa",
    "sarl",
    "se",
    "srl",
    "ug",
    "und",
];

#[derive(Clone, Debug)]
pub enum Do {
    /// "Merge with…" on a record.
    With(RecordId),
    /// The first and the second, out of the found pairs.
    Pair(RecordId, RecordId),
    Other(RecordId),
    /// The other one stays.
    Swap,
    /// Back to the pairs.
    Back,
    Merge,
    Undo,
}
/// The dialogs of this module.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {}

/// Why two records look like one.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Mail(String),
    Domain(String),
    Name,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub a: RecordId,
    pub b: RecordId,
    pub why: Why,
}
/// A merge that happened.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub kept: RecordId,
    pub gone: String,
    /// What takes it back. None once it is taken back, or where the server said none.
    pub event: Option<Id>,
    pub undone: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Merge,
    Undo,
}
struct Sent {
    key: String,
    want: Want,
    op: &'static str,
    input: Value,
}

/// What this module remembers.
#[derive(Default)]
pub struct Local {
    /// The one that stays.
    pub first: Option<RecordId>,
    /// The one that goes into it.
    pub other: Option<RecordId>,
    pub find: TextEdit,
    pub pairs: Vec<Pair>,
    pub done: Option<Done>,
    pub failed: Option<String>,
    sent: Option<Sent>,
    /// The request that got no answer and may have worked. It goes again with the same key.
    unheard: Option<Sent>,
}
impl Local {
    pub fn busy(&self) -> bool {
        self.sent.is_some()
    }
    pub fn asked(&self) -> Option<(&str, &Value)> {
        self.sent.as_ref().map(|s| (s.op, &s.input))
    }
}

/// The name of a company as two people would both write it: small letters, without its legal form.
pub fn plain_company(name: &str) -> String {
    let name = name.to_lowercase().replace('.', "");
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let short: Vec<&str> = (words.iter())
        .filter(|w| !FORMS.contains(w))
        .copied()
        .collect();
    // A company called "SE" keeps its name.
    if short.is_empty() { words } else { short }.join(" ")
}
fn plain_domain(domain: &str) -> String {
    let d = domain.trim().to_lowercase();
    let d = d.split("://").last().unwrap_or_default();
    let d = d.split('/').next().unwrap_or_default();
    d.trim_start_matches("www.").to_owned()
}
fn mails(c: &Contact) -> impl Iterator<Item = String> {
    let all = std::iter::once(&c.email).chain(&c.emails);
    let plain = all.map(|m| m.trim().to_lowercase());
    plain.filter(|m| m.contains('@'))
}

/// Records that are probably the same: people by an address, companies by their domain or their name
/// without legal form, deals by their name with the same company.
pub fn pairs(db: &Db) -> Vec<Pair> {
    let mut out: Vec<Pair> = vec![];
    let mut seen: HashMap<(CrmKind, u8, String), RecordId> = HashMap::new();
    let mut meet = |kind, by: u8, value: String, id: &str, why: Why| {
        let new = RecordId::new(kind, id);
        match seen.get(&(kind, by, value.clone())) {
            Some(first) if *first != new => {
                let both = |p: &Pair| p.a == *first && p.b == new;
                if out.len() < PAIRS && !out.iter().any(both) {
                    out.push(Pair {
                        a: first.clone(),
                        b: new,
                        why,
                    });
                }
            }
            Some(_) => {}
            None => {
                seen.insert((kind, by, value), new);
            }
        }
    };
    for c in &db.contacts {
        for m in mails(c) {
            meet(CrmKind::Contact, 0, m.clone(), &c.id, Why::Mail(m));
        }
    }
    for c in &db.companies {
        let domains = c.domain.iter().chain(c.domains.iter().flatten());
        for d in domains.map(|d| plain_domain(d)).filter(|d| !d.is_empty()) {
            meet(CrmKind::Company, 0, d.clone(), &c.id, Why::Domain(d));
        }
        let name = plain_company(&c.name);
        if !name.is_empty() {
            meet(CrmKind::Company, 1, name, &c.id, Why::Name);
        }
    }
    for d in &db.deals {
        let Some(of) = d.companies.as_ref().and_then(|c| c.first()) else {
            continue;
        };
        let name = format!("{of} {}", d.name.trim().to_lowercase());
        meet(CrmKind::Deal, 1, name, &d.id, Why::Name);
    }
    out
}

/// The record that somebody is about to write down a second time: a person by the address, a company
/// by the domain or the name. A list that adds asks this while somebody types, and shows
/// [`crate::views::crm_merge::already`].
pub fn already(db: &Db, kind: CrmKind, name: &str, address: &str) -> Option<RecordId> {
    let address = address.trim().to_lowercase();
    let found = match kind {
        CrmKind::Contact => {
            let by = |c: &&Arc<Contact>| mails(c).any(|m| m == address);
            db.contacts.iter().find(by).map(|c| c.id.clone())
        }
        CrmKind::Company => {
            let domain = plain_domain(&address);
            let name = plain_company(name);
            let by_domain = |c: &&Arc<Rec<zack_proto::Company>>| {
                let all = c.domain.iter().chain(c.domains.iter().flatten());
                !domain.is_empty() && all.into_iter().any(|d| plain_domain(d) == domain)
            };
            let by_name = |c: &&Arc<Rec<zack_proto::Company>>| {
                !name.is_empty() && plain_company(&c.name) == name
            };
            let mut all = db.companies.iter();
            let found = all
                .find(by_domain)
                .or_else(|| db.companies.iter().find(by_name));
            found.map(|c| c.id.clone())
        }
        CrmKind::Deal | CrmKind::Task => None,
    };
    found.map(|id| RecordId::new(kind, id))
}

/// The person with an address that stands in a typed line.
pub fn already_typed(db: &Db, line: &str) -> Option<RecordId> {
    let words = line.split([' ', ',', ';', '<', '>', '\t']);
    let address = words.into_iter().find(|w| w.contains('@'))?;
    already(db, CrmKind::Contact, "", address)
}

/// Records of the same kind as `first` that fit what is typed. Without words, the ones that look
/// like it.
pub fn choices(s: &State, first: &RecordId) -> Vec<RecordId> {
    let q = s.crm.merge.find.text.trim().to_lowercase();
    let db = &s.db;
    if q.is_empty() {
        let like = s.crm.merge.pairs.iter().filter_map(|p| {
            if p.a == *first {
                Some(p.b.clone())
            } else {
                (p.b == *first).then(|| p.a.clone())
            }
        });
        return like.take(FOUND).collect();
    }
    let kind = first.kind;
    let has = |all: &[&str]| all.iter().any(|a| a.to_lowercase().contains(&q));
    let found: Vec<(&str, &str)> = match kind {
        CrmKind::Contact => (db.contacts.iter())
            .filter(|c| has(&[&c.name, &c.email, &c.company]))
            .map(|c| (&*c.id, &*c.name))
            .collect(),
        CrmKind::Company => (db.companies.iter())
            .filter(|c| has(&[&c.name, c.domain.as_deref().unwrap_or_default()]))
            .map(|c| (&*c.id, &*c.name))
            .collect(),
        CrmKind::Deal => (db.deals.iter())
            .filter(|d| has(&[&d.name]))
            .map(|d| (&*d.id, &*d.name))
            .collect(),
        CrmKind::Task => vec![],
    };
    let mut found: Vec<_> = found.into_iter().filter(|f| f.0 != first.id).collect();
    found.sort_by_key(|f| (!f.1.to_lowercase().starts_with(&q), f.1.to_lowercase()));
    let found = found.into_iter().take(FOUND);
    found.map(|f| RecordId::new(kind, f.0)).collect()
}

/// How much hangs on a record.
fn weight(db: &Db, r: &RecordId) -> usize {
    let id = &r.id;
    db.notes_of(id).len() + db.tasks_of(id).len() + db.deals_of(id).len() + db.people_of(id).len()
}
/// What goes over to the one that stays, in words.
pub fn moving(db: &Db, gone: &RecordId) -> Vec<String> {
    let id = &gone.id;
    let mut all = vec![];
    let notes = db.notes_of(id).len();
    let tasks = db.tasks_of(id).len();
    let (deals, people) = match gone.kind {
        CrmKind::Deal => (0, 0),
        _ => (db.deals_of(id).len(), db.people_of(id).len()),
    };
    if people > 0 {
        all.push(tn!("crm_bring.moving_people", people));
    }
    if deals > 0 {
        all.push(tn!("crm_bring.moving_deals", deals));
    }
    if notes > 0 {
        all.push(tn!("crm_bring.moving_notes", notes));
    }
    if tasks > 0 {
        all.push(tn!("crm_bring.moving_tasks", tasks));
    }
    all
}

/// One field of the two records and of what stays.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: String,
    pub keep: String,
    pub gone: String,
    pub after: String,
}
/// A record as the protocol has it.
fn wire(db: &Db, r: &RecordId) -> Value {
    match r.kind {
        CrmKind::Contact => db.contact(&r.id).map(|c| json!(c.wire(db))),
        CrmKind::Company => db.company(&r.id).map(|c| json!(c.is)),
        CrmKind::Deal => db.deal(&r.id).map(|d| json!(d.is)),
        CrmKind::Task => None,
    }
    .unwrap_or_default()
}
/// The words for what an ID points at.
fn named(db: &Db, what: Points, id: &str) -> String {
    let found = match what {
        Points::Person => {
            let here = db.person_called(&json!(id));
            db.person(&here).map(|w| w.name.clone())
        }
        Points::Company => db.company(id).map(|c| c.name.clone()),
        Points::Contact => db.contact(id).map(|c| c.name.clone()),
        Points::Deal => db.deal(id).map(|d| d.name.clone()),
        Points::Project => {
            let here = db.project_called(&json!(id));
            db.project(&here).map(|p| p.name.clone())
        }
        Points::Label => (db.labels.iter())
            .find(|l| l.id == id || wire_id(&l.id).to_string() == id)
            .map(|l| l.name.clone()),
        Points::Pipeline => id.parse().ok().and_then(|id| {
            let found = db.pipeline(&id).map(|p| p.name.clone());
            found
        }),
        Points::Stage => (db.pipelines.iter())
            .flat_map(|p| p.is.stages.iter())
            .find(|s| s.id.to_string() == id)
            .map(|s| s.name.to_string()),
    };
    found.unwrap_or_else(|| t!("crm_app.not_here").into())
}
fn several(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.filter_map(|x| x.as_str().map(str::to_owned)).collect()
}
/// What a field says, in the words that stand on screen.
fn told(db: &Db, field: &Known, v: &Value, currency: &str) -> String {
    let option = |key: &str| match field {
        Known::Builtin(b) => {
            let word = format!("{}_{key}", b.word);
            let found = zack_i18n::KEYS.iter().find(|k| **k == word);
            found.map_or_else(
                || key.to_owned(),
                |k| crate::state::crm_import::word(k).into(),
            )
        }
        Known::Own(f) => {
            let all = f.options.iter().flatten();
            let found = all.into_iter().find(|o| &*o.key == key);
            found.map_or_else(|| key.to_owned(), |o| o.name.to_string())
        }
    };
    let text = v.as_str();
    match field.holds() {
        _ if v.is_null() => String::new(),
        Holds::Yesno => match v.as_bool() {
            Some(true) => t!("crm_bring.yes").into(),
            _ => String::new(),
        },
        Holds::Money => v
            .as_i64()
            .map_or(String::new(), |c| time::money(c, currency)),
        Holds::Number | Holds::Percent => v.to_string(),
        Holds::Moment => text.map_or(String::new(), |t| t.get(..10).unwrap_or(t).into()),
        Holds::Choice => text.map_or(String::new(), option),
        Holds::Choices => several(v)
            .iter()
            .map(|k| option(k))
            .collect::<Vec<_>>()
            .join(", "),
        Holds::Texts => several(v).join(", "),
        Holds::One(what) => text.map_or(String::new(), |id| named(db, what, id)),
        Holds::Many(what) => {
            let all = several(v);
            all.iter()
                .map(|id| named(db, what, id))
                .collect::<Vec<_>>()
                .join(", ")
        }
        _ => text.map_or_else(|| v.to_string(), str::to_owned),
    }
}
/// The one that stays keeps what it has and takes what it lacks. Lists are put together, and "no
/// mail" wins from either side.
fn joined(holds: Holds, keep: &Value, gone: &Value) -> Value {
    let empty = |v: &Value| match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    };
    match holds {
        Holds::Many(_) | Holds::Texts => {
            let mut all = keep.as_array().cloned().unwrap_or_default();
            for v in gone.as_array().into_iter().flatten() {
                if !all.contains(v) {
                    all.push(v.clone());
                }
            }
            Value::Array(all)
        }
        Holds::Yesno if gone == &json!(true) => gone.clone(),
        _ if empty(keep) => gone.clone(),
        _ => keep.clone(),
    }
}
/// Both records field by field, and what the one that stays will look like. A field that neither has
/// is left out.
pub fn compare(s: &State, keep: &RecordId, gone: &RecordId) -> Vec<Line> {
    let db = &s.db;
    let (a, b) = (wire(db, keep), wire(db, gone));
    let currency = |v: &Value| v["currency"].as_str().unwrap_or(db.currency()).to_owned();
    let own: Vec<zack_proto::Field> = db.fields.iter().map(|f| f.is.clone()).collect();
    let fields = crm_fields::all(keep.kind, &own);
    let of = fields.iter().filter(|f| f.edits() && !f.computed());
    of.filter_map(|field| {
        let name = field.name();
        let get = |v: &Value| match name.strip_prefix("fields.") {
            Some(key) => v["fields"][key].clone(),
            None => v[&*name].clone(),
        };
        let (x, y) = (get(&a), get(&b));
        let after = joined(field.holds(), &x, &y);
        let line = Line {
            name: match field {
                Known::Builtin(f) => crate::state::crm_import::word(f.word).into(),
                Known::Own(f) => f.name.clone(),
            },
            keep: told(db, field, &x, &currency(&a)),
            gone: told(db, field, &y, &currency(&b)),
            after: told(db, field, &after, &currency(&a)),
        };
        (!line.keep.is_empty() || !line.gone.is_empty()).then_some(line)
    })
    .collect()
}

/// The revision that the server has of a record. None while something of it still waits here.
fn rev(s: &State, r: &RecordId) -> Option<Rev> {
    let (rev, unsent) = match r.kind {
        CrmKind::Contact => {
            let c = s.db.contact(&r.id)?;
            (c.remote.as_ref().map_or("0", |r| &*r.rev), false)
        }
        CrmKind::Company => s.db.company(&r.id).map(|c| (&*c.rev, c.unsent))?,
        CrmKind::Deal => s.db.deal(&r.id).map(|d| (&*d.rev, d.unsent))?,
        CrmKind::Task => return None,
    };
    let new = s.live.is_some() && (unsent || rev == "0");
    (!new).then(|| rev.parse().unwrap_or(Rev::ZERO))
}
/// Both are on the server and nothing of them is on its way.
pub fn ready(s: &State) -> bool {
    let here = &s.crm.merge;
    let both = here.first.as_ref().zip(here.other.as_ref());
    both.is_some_and(|(a, b)| rev(s, a).is_some() && rev(s, b).is_some())
}

pub(super) fn act(s: &mut State, act: Do) {
    let here = &mut s.crm.merge;
    match act {
        Do::With(first) => {
            if first.kind == CrmKind::Task {
                return;
            }
            s.apply(Act::Go(Screen::CrmMerge));
            let here = &mut s.crm.merge;
            here.first = Some(first);
            s.crm.focus = Some("merge-find".into());
        }
        Do::Pair(a, b) => {
            // The one with more about it stays, unless somebody swaps them.
            let (a, b) = match weight(&s.db, &b) > weight(&s.db, &a) {
                true => (b, a),
                false => (a, b),
            };
            let here = &mut s.crm.merge;
            (here.first, here.other) = (Some(a), Some(b));
            (here.done, here.failed, here.unheard) = (None, None, None);
        }
        Do::Other(b) => {
            (here.other, here.failed, here.unheard) = (Some(b), None, None);
            here.find = TextEdit::default();
        }
        Do::Swap => std::mem::swap(&mut here.first, &mut here.other),
        Do::Back => {
            (here.first, here.other, here.done) = (None, None, None);
            (here.failed, here.unheard) = (None, None);
            here.find = TextEdit::default();
            here.pairs = pairs(&s.db);
        }
        Do::Merge => merge(s),
        Do::Undo => {
            let Some(event) = here.done.as_ref().and_then(|d| d.event) else {
                return;
            };
            send(
                s,
                Want::Undo,
                "event.undo",
                json!({ "event_id": event }),
                None,
            );
        }
    }
}
fn merge(s: &mut State) {
    let here = &s.crm.merge;
    let (Some(keep), Some(gone)) = (here.first.clone(), here.other.clone()) else {
        return;
    };
    if here.busy() {
        return;
    }
    if let Some(sent) = s.crm.merge.unheard.take() {
        let Sent {
            key,
            want,
            op,
            input,
        } = sent;
        return send(s, want, op, input, Some(key));
    }
    let (Some(expected), Some(gone_expected)) = (rev(s, &keep), rev(s, &gone)) else {
        return s.warn(t!("crm_bring.not_saved_yet"), ToastAct::None);
    };
    let input = json!({"of": keep.kind, "keep": wire_id(&keep.id), "expected": expected,
        "gone": wire_id(&gone.id), "gone_expected": gone_expected});
    send(s, Want::Merge, "crm.merge", input, None);
}
fn send(s: &mut State, want: Want, op: &'static str, input: Value, again: Option<String>) {
    if s.demo {
        return s.warn(t!("crm_bring.sample"), ToastAct::None);
    }
    let key = again.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    s.crm_ask_again(Asker::Merge, op, input.clone(), key.clone());
    let here = &mut s.crm.merge;
    here.failed = None;
    here.sent = Some(Sent {
        key,
        want,
        op,
        input,
    });
}
fn heard(s: &mut State, sent: Sent, said: Result<Value, No>) {
    let value = match said {
        Ok(value) => value,
        Err(no) => {
            let here = &mut s.crm.merge;
            here.failed = Some(no.text);
            // Without a word from the server it may have worked, so it goes again as it was.
            here.unheard = no.code.is_empty().then_some(sent);
            return;
        }
    };
    match sent.want {
        Want::Merge => {
            let here = &s.crm.merge;
            let Some(kept) = here.first.clone() else {
                return;
            };
            let gone = here.other.as_ref().and_then(|r| s.db.record_name(r));
            let gone = gone.unwrap_or_default().to_owned();
            let event = value["event_id"].as_str().and_then(|e| e.parse().ok());
            let here = &mut s.crm.merge;
            (here.first, here.other) = (None, None);
            here.done = Some(Done {
                kept,
                gone,
                event,
                undone: false,
            });
        }
        Want::Undo => {
            if let Some(done) = &mut s.crm.merge.done {
                (done.event, done.undone) = (None, true);
            }
        }
    }
}

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    let pairs = pairs(&s.db);
    let here = &mut s.crm.merge;
    here.pairs = pairs;
    (here.first, here.other, here.done) = (None, None, None);
    (here.failed, here.unheard) = (None, None);
    here.find = TextEdit::default();
}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(s: &mut State) {
    if s.screen != Screen::CrmMerge {
        return;
    }
    let pairs = pairs(&s.db);
    let gone = |r: &Option<RecordId>| r.as_ref().is_some_and(|r| s.db.record_name(r).is_none());
    let (first, other) = (gone(&s.crm.merge.first), gone(&s.crm.merge.other));
    let here = &mut s.crm.merge;
    here.pairs = pairs;
    // While it is on its way, one of them going is what was asked for.
    if here.sent.is_none() {
        if first {
            here.first = None;
            here.other = None;
        } else if other {
            here.other = None;
        }
    }
}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(s: &mut State, e: &KeyEvent, _typing: bool, _: &mut Tx) -> bool {
    let both = s.crm.merge.other.is_some();
    let yes = both && e.key == rune::Key::Enter && e.mods.cmd;
    if yes {
        s.apply(does(Do::Merge));
    }
    yes
}
/// A key while a dialog of this module is open.
pub(super) fn sheet_key(_: &mut State, sheet: &Sheet, _: &KeyEvent, _: &mut Tx) -> bool {
    match *sheet {}
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(_: &State, sheet: &Sheet) -> bool {
    match *sheet {}
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(s: &State) -> Vec<Field<'_>> {
    let here = &s.crm.merge;
    match (&here.first, &here.other) {
        (Some(first), None) => vec![("merge-find", &first.id, here.find.focused)],
        _ => vec![],
    }
}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(s: &mut State, key: &str, said: Result<Value, No>) {
    if s.crm.merge.sent.as_ref().is_some_and(|x| x.key == key)
        && let Some(sent) = s.crm.merge.sent.take()
    {
        heard(s, sent, said);
    }
}
/// The act that the window runs for this module.
pub(crate) fn does(act: Do) -> Act {
    Act::Crm(CrmAct::Merge(act))
}

impl State {
    /// Answers the merge or its undo that was asked. The server does it over [`State::crm_ask`]; a
    /// test and a picture do it with words of their own.
    pub fn merge_heard(&mut self, said: Result<Value, No>) {
        if let Some(sent) = self.crm.merge.sent.take() {
            heard(self, sent, said);
        }
    }
}
