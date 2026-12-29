//! Everything from another program, once: files or a key, what will come in, the run, and the way
//! back. The server does the work; here somebody says who is who.
use super::crm::Asker;
use super::crm_field::kind_icon;
use super::*;
use crate::sync::No;
use rune::FileDialogOptions;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use zack_proto::crm_columns::{self, Goes};
use zack_proto::{
    ImportColumn, ImportKind, ImportRun, ImportSource, ImportState, ImportStep, ImportWhy, KeyRef,
    csv,
};

/// The rights that a key of HubSpot needs, in the order of its own list.
pub const RIGHTS: [&str; 5] = [
    "crm.objects.contacts.read",
    "crm.objects.companies.read",
    "crm.objects.deals.read",
    "crm.objects.owners.read",
    "sales-email-read",
];
/// Where the key may be sent. With it Zack sends the key there, and nobody gets to see it.
pub const HOST: &str = "api.hubapi.com";
/// The kinds that a file can hold, in the order in which they are sent.
const FILE_KINDS: [ImportKind; 5] = [
    ImportKind::Company,
    ImportKind::Contact,
    ImportKind::Deal,
    ImportKind::Note,
    ImportKind::Task,
];
/// What one request takes: rows, columns and bytes of cells.
const ROWS: usize = 500;
const COLUMNS: usize = 200;
const BYTES: usize = 1_500_000;
/// Larger than any export of a team, and still read in a moment.
const SIZE: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug)]
pub enum Do {
    /// Back to the first page. What was only looked at is forgotten.
    Start,
    Show(Id),
    /// Files are chosen. Zack looks at them right away.
    Add(Vec<PathBuf>),
    Over(bool),
    /// Looks at what HubSpot has.
    Hubspot,
    /// How to get a key.
    How,
    Step(Id, ImportStep),
    PickPerson(String),
    Person(String, Option<Id>),
    PickColumn(ImportKind, String),
    Column(ImportKind, String, String),
    /// Also what Zack knew by itself.
    All,
    /// Sends what got no answer once more.
    Again,
}

/// One file, or one table in a zip.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub file: String,
    pub of: ImportKind,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}
/// The lines of the files on their way, one request after the other.
struct Upload {
    all: Vec<Value>,
    next: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Runs,
    Keys,
    Start(Id),
    Rows,
    Step(Id, ImportStep),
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
    /// Every run the server told of, newest first.
    pub runs: Vec<ImportRun>,
    /// The run on screen. None for the first page.
    pub on: Option<Id>,
    /// Somebody went back to the first page, so no run comes to the front by itself.
    start: bool,
    /// The key for HubSpot out of the vault, and whether the vault answered.
    pub key: Option<KeyRef>,
    keys: bool,
    pub how: bool,
    /// What the run on screen was made of. More files make a new one of all.
    pub files: Vec<Table>,
    pub over: bool,
    pub all: bool,
    /// What somebody said by hand stays in sight, by the element of its menu.
    pub said: BTreeSet<String>,
    upload: Option<Upload>,
    sent: Vec<Sent>,
    /// Why the last request did not work.
    pub failed: Option<String>,
    /// The request that got no answer and may have worked. It goes again with the same key.
    unheard: Option<Sent>,
    ticking: bool,
}
impl Local {
    pub fn run(&self) -> Option<&ImportRun> {
        let id = self.on?;
        self.runs.iter().find(|r| r.id == id)
    }
    fn shown(&mut self) -> Option<&mut ImportRun> {
        let id = self.on?;
        self.runs.iter_mut().find(|r| r.id == id)
    }
    /// A run that the server is working on.
    pub fn going(&self) -> Option<&ImportRun> {
        self.runs.iter().find(|r| going(r.state))
    }
    /// How far the files are on their way, in lines.
    pub fn uploading(&self) -> Option<(usize, usize)> {
        let up = self.upload.as_ref()?;
        let lines = |v: &Value| v["rows"]["rows"].as_array().map_or(0, Vec::len);
        let done = up.all[..up.next].iter().map(lines).sum();
        Some((done, up.all.iter().map(lines).sum()))
    }
    /// A look has begun, and its run is not there yet.
    pub fn starting(&self) -> bool {
        self.sent.iter().any(|x| matches!(x.want, Want::Start(_)))
    }
    /// What waits for an answer, the question first that was asked first.
    pub fn asked(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.sent.iter().map(|s| (s.op, &s.input))
    }
    /// A request about this run is on its way.
    pub fn busy(&self) -> bool {
        // Looking how it stands changes nothing, so nobody waits for it.
        let changes = |s: &Sent| match s.want {
            Want::Runs | Want::Keys => false,
            Want::Step(_, ImportStep::Look) => {
                !(s.input["run"]["people"].is_null() && s.input["run"]["into"].is_null())
            }
            _ => true,
        };
        self.upload.is_some() || self.sent.iter().any(changes)
    }
    pub fn can_retry(&self) -> bool {
        self.unheard.is_some()
    }
}
fn going(state: ImportState) -> bool {
    use ImportState::*;
    matches!(state, Reading | Writing | Undoing)
}
/// How far a run is, from 0 to 100. None while nobody knows how much there is.
pub fn percent(run: &ImportRun) -> Option<u32> {
    let all: u64 = run.counts.iter().map(|c| u64::from(c.all)).sum();
    let done: u64 = run.counts.iter().map(|c| u64::from(c.done)).sum();
    (all > 0).then(|| (done.min(all) * 100 / all) as u32)
}
/// The zone of the files, as the computer has it.
fn zone() -> Option<String> {
    iana_time_zone::get_timezone().ok()
}

/// The tables in the files, the zip of a large export included.
fn read(path: &std::path::Path) -> Result<Vec<Table>, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > SIZE {
        return Err(t!("crm_bring.too_large", name = name));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let found = csv::tables(&name, &bytes).map_err(|_| t!("crm_bring.no_table", name = name))?;
    let tables: Vec<Table> = found
        .into_iter()
        .filter_map(|table| {
            let mut rows = table.rows;
            if rows.len() < 2 {
                return None;
            }
            let columns: Vec<String> = rows.remove(0);
            // Lines that tell nothing about themselves are people, as in most lists.
            let of = crm_columns::kind(&columns).unwrap_or(ImportKind::Contact);
            let file = table.name;
            Some(Table {
                file,
                of,
                columns,
                rows,
            })
        })
        .collect();
    match tables.is_empty() {
        true => Err(t!("crm_bring.no_table", name = name)),
        false => Ok(tables),
    }
}

/// Which columns of a table are sent. Empty ones say nothing. Where there are still more than a
/// request takes, those that nobody typed stay behind first.
fn sent_columns(of: ImportKind, table: &Table) -> Vec<usize> {
    let filled = |n: &usize| {
        table
            .rows
            .iter()
            .any(|r| r.get(*n).is_some_and(|c| !c.is_empty()))
    };
    let mut all: Vec<usize> = (0..table.columns.len()).filter(filled).collect();
    if all.len() > COLUMNS {
        all.retain(|n| crm_columns::goes(of, &table.columns[*n]) != Goes::Nowhere);
    }
    all.truncate(COLUMNS);
    all
}
/// The requests for all the files of a run. Lines count on from one file of a kind to the next, and
/// only the very last request says that it is the last.
fn requests(run: Id, files: &[Table]) -> Vec<Value> {
    let mut all: Vec<Value> = vec![];
    for of in FILE_KINDS {
        let mut first = 0;
        for table in files.iter().filter(|t| t.of == of) {
            let keep = sent_columns(of, table);
            if keep.is_empty() {
                continue;
            }
            let columns: Vec<&str> = keep.iter().map(|n| &*table.columns[*n]).collect();
            let mut rows: Vec<Vec<&str>> = vec![];
            let mut bytes = 0;
            let mut put = |rows: &mut Vec<Vec<&str>>, first: &mut usize| {
                let n = rows.len();
                all.push(json!({"rows": {"id": run, "of": of, "columns": columns,
                    "rows": std::mem::take(rows), "first": *first, "last": false}}));
                *first += n;
            };
            for row in &table.rows {
                let cells: Vec<&str> = (keep.iter())
                    .map(|n| row.get(*n).map_or("", String::as_str))
                    .collect();
                let size: usize = cells.iter().map(|c| c.len() + 4).sum();
                if !rows.is_empty() && (rows.len() == ROWS || bytes + size > BYTES) {
                    put(&mut rows, &mut first);
                    bytes = 0;
                }
                bytes += size;
                rows.push(cells);
            }
            put(&mut rows, &mut first);
        }
    }
    if let Some(last) = all.last_mut() {
        last["rows"]["last"] = json!(true);
    }
    all
}

pub(super) fn act(s: &mut State, act: Do) {
    let here = &mut s.crm.import;
    match act {
        Do::Start => {
            let looked = here.run().filter(|r| r.state == ImportState::Ready);
            let looked = looked.map(|r| r.id);
            (here.on, here.start, here.failed) = (None, true, None);
            here.unheard = None;
            here.files.clear();
            if let Some(id) = looked {
                step(s, id, ImportStep::Undo, Value::Null);
            }
        }
        Do::Show(id) => {
            (here.on, here.start, here.failed) = (Some(id), false, None);
            (here.unheard, here.all) = (None, false);
            here.said.clear();
            step(s, id, ImportStep::Look, Value::Null);
        }
        Do::Over(over) => here.over = over,
        Do::Add(paths) => add(s, paths),
        Do::Hubspot => look(s, ImportSource::Hubspot),
        Do::How => here.how = !here.how,
        Do::Step(id, what) => step(s, id, what, Value::Null),
        Do::PickPerson(outside) => {
            let run = here.run();
            let now = run.and_then(|r| r.people.iter().find(|p| p.outside == outside));
            let now = now.and_then(|p| p.is);
            let mut items = vec![MenuItem {
                glyph: Glyph::Icon(&icons::X),
                text: t!("crm_bring.nobody").into(),
                on: now.is_none(),
                act: does(Do::Person(outside.clone(), None)),
            }];
            let people = s.db.who.iter().filter(|w| w.human && !w.gone);
            items.extend(people.map(|w| {
                let id = crate::model::wire_id(&s.db.lasting_person(&w.id));
                MenuItem {
                    glyph: Glyph::Badge(w.id.clone()),
                    text: w.name.clone(),
                    on: now == Some(id),
                    act: does(Do::Person(outside.clone(), Some(id))),
                }
            }));
            let anchor = person_key(&outside);
            s.menu(About::Nothing, t!("crm_bring.is_here"), &anchor, items);
        }
        Do::Person(outside, is) => {
            here.said.insert(person_key(&outside));
            let Some(run) = here.shown() else { return };
            for p in run.people.iter_mut().filter(|p| p.outside == outside) {
                p.is = is;
            }
            let id = run.id;
            let people = BTreeMap::from([(outside, is)]);
            step(s, id, ImportStep::Look, json!({ "people": people }));
        }
        Do::PickColumn(of, column) => pick_column(s, of, column),
        Do::Column(of, column, field) => {
            here.said.insert(column_key(of, &column));
            let Some(run) = here.shown() else { return };
            let mine = |c: &&mut ImportColumn| c.of == of && c.column == column;
            for c in run.columns.iter_mut().filter(mine) {
                (c.field, c.guessed) = (field.clone(), Some(false));
            }
            let id = run.id;
            let into = json!([{"of": of, "column": column, "field": field}]);
            step(s, id, ImportStep::Look, json!({ "into": into }));
        }
        Do::All => here.all = !here.all,
        Do::Again => {
            here.failed = None;
            if let Some(x) = here.unheard.take() {
                send(s, x.want, x.op, x.input, Some(x.key));
            }
        }
    }
}
/// Reads the files and looks at all there are. Files that come later join those of before.
fn add(s: &mut State, paths: Vec<PathBuf>) {
    let here = &mut s.crm.import;
    (here.over, here.failed) = (false, None);
    if here.busy() {
        return;
    }
    let mut new = false;
    for path in paths {
        match read(&path) {
            Ok(tables) => {
                here.files
                    .retain(|f| tables.iter().all(|t| t.file != f.file));
                here.files.extend(tables);
                new = true;
            }
            Err(why) => here.failed = Some(why),
        }
    }
    let why = here.failed.clone();
    let looked = here.run().filter(|r| r.state == ImportState::Ready);
    let looked = looked.map(|r| r.id);
    if !new {
        return;
    }
    if let Some(id) = looked {
        step(s, id, ImportStep::Undo, Value::Null);
    }
    look(s, ImportSource::Csv);
    s.crm.import.failed = why;
}
/// The act that the window runs for this module.
pub(crate) fn does(act: Do) -> Act {
    Act::Crm(super::crm::CrmAct::Import(act))
}

/// The file dialog of the system. It needs the window, so no act can open it.
pub(crate) fn choose(tx: &mut Tx) {
    let ends = ["csv", "tsv", "txt", "zip"];
    let options = FileDialogOptions::new().filter(t!("crm_bring.tables"), &ends);
    tx.open_files(options, |s: &mut State, chosen, _| match chosen {
        Ok(Some(files)) => s.apply(does(Do::Add(files))),
        Ok(None) => {}
        Err(e) => s.warn(e.0, ToastAct::None),
    });
}

pub fn kind_name(of: ImportKind) -> &'static str {
    match of {
        ImportKind::Contact => t!("crm_app.contacts"),
        ImportKind::Company => t!("crm_app.companies"),
        ImportKind::Deal => t!("crm_app.deals"),
        ImportKind::Note => t!("crm_bring.activities"),
        ImportKind::Task => t!("crm_app.tasks"),
        ImportKind::Pipeline => t!("crm_bring.pipelines"),
        ImportKind::Field => t!("crm_bring.own_fields"),
    }
}
pub fn glyph(of: ImportKind) -> &'static rune::Icon {
    match of {
        ImportKind::Contact => kind_icon(CrmKind::Contact),
        ImportKind::Company => kind_icon(CrmKind::Company),
        ImportKind::Deal => kind_icon(CrmKind::Deal),
        ImportKind::Task => kind_icon(CrmKind::Task),
        _ => &icons::PAGE,
    }
}
fn record_kind(of: ImportKind) -> Option<CrmKind> {
    match of {
        ImportKind::Contact => Some(CrmKind::Contact),
        ImportKind::Company => Some(CrmKind::Company),
        ImportKind::Deal => Some(CrmKind::Deal),
        _ => None,
    }
}

/// How the window calls the field `field` that a column of this kind goes into.
pub fn field_name(s: &State, of: ImportKind, field: &str) -> String {
    if field == "-" {
        return t!("crm_bring.not_imported").into();
    }
    let kind = record_kind(of);
    if let Some(key) = field.strip_prefix("fields.") {
        let own = kind.and_then(|k| s.db.own_fields(k).find(|f| f.key == key));
        return match own {
            Some(f) => f.name.clone(),
            None => t!("crm_bring.new_field", name = key),
        };
    }
    // What an import knows and a record does not have under that name.
    let only = match field {
        "id" => t!("crm_bring.field_id"),
        "first_name" => t!("crm_bring.field_first_name"),
        "last_name" => t!("crm_bring.field_last_name"),
        "amount" => t!("crm_rules.amount"),
        "merged" => t!("crm_bring.field_merged"),
        "main_company" => t!("crm_bring.field_main_company"),
        "kind" if of == ImportKind::Note => t!("crm_bring.field_activity_kind"),
        "at" => t!("crm_bring.field_at"),
        "author" => t!("crm_bring.field_author"),
        "title" => t!("crm_rules.title"),
        "text" => t!("crm_bring.field_text"),
        "outcome" => t!("crm_app.field_outcome"),
        "direction" => t!("crm_bring.field_direction"),
        "minutes" | "milliseconds" => t!("crm_bring.field_duration"),
        "from" => t!("crm_app.field_from"),
        "to" => t!("crm_app.field_to"),
        "attendees" => t!("crm_app.field_with"),
        "contacts" if of != ImportKind::Deal => t!("crm_rules.contacts"),
        "companies" if of != ImportKind::Contact && of != ImportKind::Deal => {
            t!("crm_rules.company")
        }
        "deals" => t!("crm_rules.deals"),
        "due" => t!("crm_rules.due_on"),
        "status" => t!("crm_rules.status"),
        "task" => t!("crm_rules.task"),
        "closed" if of == ImportKind::Task => t!("crm_rules.closed"),
        "lost" => t!("crm_bring.field_lost"),
        "won" => t!("crm_bring.field_won"),
        "next" => t!("crm_rules.next_step"),
        _ => "",
    };
    if !only.is_empty() {
        return only.into();
    }
    let known = kind.and_then(|k| zack_proto::crm_fields::find(k, field, &[]));
    known.map_or(field, |f| crm_field::name(&f)).into()
}

fn pick_column(s: &mut State, of: ImportKind, column: String) {
    let run = s.crm.import.run();
    let mine = |c: &&ImportColumn| c.of == of && c.column == column;
    let now = run.and_then(|r| r.columns.iter().find(mine));
    let now = now.map(|c| c.field.clone()).unwrap_or_default();
    let mut fields: Vec<String> = vec!["-".into()];
    // A new field of its own, with a key made from the name of the column.
    let made = record_kind(of).and_then(|_| crm_columns::key(&column));
    let kind = record_kind(of);
    let own = kind.into_iter().flat_map(|k| s.db.own_fields(k));
    let own: Vec<String> = own.map(|f| format!("fields.{}", f.key)).collect();
    if let Some(key) = made.map(|k| format!("fields.{k}"))
        && !own.contains(&key)
    {
        fields.push(key);
    }
    if now != "-" && !now.is_empty() && !fields.contains(&now) && !own.contains(&now) {
        fields.push(now.clone());
    }
    for k in crm_columns::KNOWN.iter().filter(|k| k.of == of) {
        if !fields.iter().any(|f| f == k.field) {
            fields.push(k.field.into());
        }
    }
    fields.extend(own);
    let items = (fields.into_iter())
        .map(|field| MenuItem {
            glyph: Glyph::Icon(match &*field {
                "-" => &icons::X,
                f if f.starts_with("fields.") => &icons::PLUS,
                _ => &icons::RIGHT,
            }),
            text: field_name(s, of, &field),
            on: field == now,
            act: does(Do::Column(of, column.clone(), field.clone())),
        })
        .collect();
    let anchor = column_key(of, &column);
    s.menu(About::Nothing, &column, &anchor, items);
}
/// The element that a column's menu hangs on.
pub fn column_key(of: ImportKind, column: &str) -> String {
    format!("bring-column-{of:?}-{column}")
}

/// The element that the menu of somebody hangs on.
pub fn person_key(outside: &str) -> String {
    format!("bring-person-{outside}")
}
/// Why something waits, or is not taken as it is there.
pub fn why_not(s: &State, of: ImportKind, why: ImportWhy, with: Option<&str>) -> String {
    use ImportWhy::*;
    let with = with.unwrap_or_default();
    let field = || field_name(s, of, with);
    match why {
        KeyNotReleased => t!("crm_why.key_not_released").into(),
        KeyHost => t!("crm_why.key_host", host = HOST),
        KeyWrong => t!("crm_why.key_wrong").into(),
        NoRight => t!("crm_why.no_right", right = with),
        SignedOut => t!("crm_why.signed_out").into(),
        NoAnswer => t!("crm_why.no_answer").into(),
        DayOver => t!("crm_why.day_over").into(),
        NoName => t!("crm_why.no_name").into(),
        AboutNobody => t!("crm_why.about_nobody").into(),
        Removed => t!("crm_why.removed").into(),
        KeptHere => t!("crm_why.kept_here", field = field()),
        SeveralFit => t!("crm_why.several_fit").into(),
        AdminOnly => t!("crm_why.admin_only", what = with),
        BadValue => t!("crm_why.bad_value", field = field()),
        Cut => t!("crm_why.cut").into(),
        Missing => t!("crm_why.missing", what = with),
        TooMany => t!("crm_why.too_many", what = with),
        Files => t!("crm_why.files").into(),
        ChangedSince => t!("crm_why.changed_since").into(),
        UsedSince => t!("crm_why.used_since").into(),
    }
}

/// Asks, and remembers what for. Without a server the question still stands, for a test to answer.
fn send(s: &mut State, want: Want, op: &'static str, input: Value, again: Option<String>) {
    // The sample has no server. Looking around asks quietly; only doing something says so.
    if s.demo {
        if !matches!(want, Want::Runs | Want::Keys) {
            s.warn(t!("crm_bring.sample"), ToastAct::None);
        }
        return;
    }
    let key = again.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    s.crm_ask_again(Asker::Import, op, input.clone(), key.clone());
    s.crm.import.sent.push(Sent {
        key,
        want,
        op,
        input,
    });
}
fn step(s: &mut State, id: Id, what: ImportStep, more: Value) {
    let mut run = json!({"id": id, "step": what});
    if let (Some(run), Some(more)) = (run.as_object_mut(), more.as_object()) {
        run.extend(more.clone());
    }
    s.crm.import.failed = None;
    send(
        s,
        Want::Step(id, what),
        "crm.import",
        json!({ "run": run }),
        None,
    );
}
fn runs(s: &mut State) {
    if !s.crm.import.sent.iter().any(|x| x.want == Want::Runs) {
        send(s, Want::Runs, "crm.import", json!({}), None);
    }
}
fn keys(s: &mut State) {
    if !s.demo && !s.crm.import.sent.iter().any(|x| x.want == Want::Keys) {
        send(s, Want::Keys, "key.list", json!({"limit": 100}), None);
    }
}
/// Starts a run. It reads and counts, and writes nothing until somebody says so.
fn look(s: &mut State, source: ImportSource) {
    if s.crm.import.busy() {
        return;
    }
    let id = uuid::Uuid::new_v4();
    let here = &mut s.crm.import;
    (here.on, here.failed) = (None, None);
    let mut start = json!({"id": id, "source": source, "zone": zone()});
    match source {
        ImportSource::Hubspot => {
            let Some(key) = &here.key else { return };
            start["key"] = json!(key);
            start["mails"] = json!(true);
        }
        ImportSource::Csv => {
            let all = requests(id, &here.files);
            if all.is_empty() {
                return;
            }
            here.upload = Some(Upload { all, next: 0 });
        }
    }
    if let Some(start) = start.as_object_mut() {
        start.retain(|_, v| !v.is_null());
    }
    let input = json!({ "start": start });
    send(s, Want::Start(id), "crm.import", input, None);
}
/// The next lines of the files.
fn lines(s: &mut State) {
    let here = &mut s.crm.import;
    let Some(up) = &here.upload else { return };
    match up.all.get(up.next).cloned() {
        Some(input) => send(s, Want::Rows, "crm.import", input, None),
        None => here.upload = None,
    }
}

/// Takes the runs of an answer, and says a word when one is through while somebody is elsewhere.
fn take(s: &mut State, all: Vec<ImportRun>) {
    let away = s.screen != Screen::CrmImport;
    for run in all {
        let old = s.crm.import.runs.iter_mut().find(|r| r.id == run.id);
        let was = old.as_ref().map(|r| r.state);
        let done = was == Some(ImportState::Writing) && run.state == ImportState::Done;
        let undone = was == Some(ImportState::Undoing) && run.state == ImportState::Undone;
        match old {
            Some(old) => *old = run,
            None => s.crm.import.runs.push(run),
        }
        if away && done {
            s.say(t!("crm_bring.done_word"), ToastAct::None);
        }
        if away && undone {
            s.say(t!("crm_bring.undone_word"), ToastAct::None);
        }
    }
    s.crm.import.runs.sort_by_key(|r| std::cmp::Reverse(r.at));
}

/// Looks again soon at a run that goes on.
fn wait(s: &mut State) {
    let here = &mut s.crm.import;
    if !here.ticking && here.upload.is_none() && here.going().is_some() {
        here.ticking = true;
        let soon = if s.screen == Screen::CrmImport {
            1.5
        } else {
            5.0
        };
        s.after(soon, Timer::Import);
    }
}
pub(super) fn tick(s: &mut State) {
    s.crm.import.ticking = false;
    let Some(id) = s.crm.import.going().map(|r| r.id) else {
        return;
    };
    let asked = |x: &Sent| matches!(x.want, Want::Step(of, _) if of == id);
    if s.crm.import.sent.iter().any(asked) {
        return wait(s);
    }
    let input = json!({"run": {"id": id, "step": ImportStep::Look}});
    send(
        s,
        Want::Step(id, ImportStep::Look),
        "crm.import",
        input,
        None,
    );
}

/// What an answer to a question of this module does.
fn heard(s: &mut State, sent: Sent, said: Result<Value, No>) {
    let value = match said {
        Ok(value) => value,
        Err(no) => return refused(s, sent, no),
    };
    if sent.want == Want::Keys {
        // Only these fields count here, so a newer server with more to say changes nothing.
        let collections = value["items"].as_array().into_iter().flatten();
        let all = collections.flat_map(|c| c["keys"].as_array().into_iter().flatten());
        // The one that goes to HubSpot, or the one that is called so.
        let fits = |k: &&Value| match k["use"]["host"].as_str() {
            Some(host) => host == HOST,
            None => k["key_ref"]["ref"].to_string().contains("hubspot"),
        };
        let mut all = all.filter(fits);
        let here = &mut s.crm.import;
        here.key = all.find_map(|k| serde_json::from_value(k["key_ref"].clone()).ok());
        here.keys = true;
        return;
    }
    let runs = serde_json::from_value::<Vec<ImportRun>>(value["runs"].clone());
    let Ok(runs) = runs else {
        s.crm.import.failed = Some(t!("crm_bring.not_understood").into());
        s.crm.import.upload = None;
        return;
    };
    take(s, runs);
    match sent.want {
        Want::Runs => {
            let here = &mut s.crm.import;
            if here.on.is_none() && !here.start {
                use ImportState::*;
                let open = |r: &&ImportRun| !matches!(r.state, Done | Undone);
                here.on = here.runs.iter().find(open).map(|r| r.id);
            }
        }
        Want::Start(id) => {
            let here = &mut s.crm.import;
            (here.on, here.start, here.all) = (Some(id), false, false);
            here.said.clear();
            lines(s);
        }
        Want::Rows => {
            if let Some(up) = &mut s.crm.import.upload {
                up.next += 1;
            }
            lines(s);
        }
        _ => {}
    }
    wait(s);
}
fn refused(s: &mut State, sent: Sent, no: No) {
    // Nothing was said: the line is down, and the run goes on on the server all the same.
    let unheard = no.code.is_empty();
    match sent.want {
        Want::Runs | Want::Keys => {}
        Want::Step(_, ImportStep::Look) if unheard && sent.input["run"]["people"].is_null() => {}
        _ => {
            s.crm.import.failed = Some(no.text);
            match unheard {
                true => s.crm.import.unheard = Some(sent),
                false => s.crm.import.upload = None,
            }
        }
    }
    wait(s);
}

/// Somebody came here.
pub(super) fn opened(s: &mut State) {
    let here = &mut s.crm.import;
    (here.start, here.failed, here.over) = (false, None, false);
    if here
        .run()
        .is_some_and(|r| matches!(r.state, ImportState::Done | ImportState::Undone))
    {
        here.on = None;
    }
    if s.has_crm() {
        runs(s);
        keys(s);
    }
}
/// News or a change: somebody may have stored the key meanwhile.
pub(super) fn follow(s: &mut State) {
    let here = &s.crm.import;
    let ways = s.screen == Screen::CrmImport && here.run().is_none();
    if ways && here.keys && here.key.is_none() {
        keys(s);
    }
}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(s: &mut State, key: &str, said: Result<Value, No>) {
    let sent = &mut s.crm.import.sent;
    if let Some(n) = sent.iter().position(|x| x.key == key) {
        let sent = sent.remove(n);
        heard(s, sent, said);
    }
}

impl State {
    /// Answers the question about an import that was asked first. The server does it over
    /// [`State::crm_ask`]; a test and a picture do it with words of their own.
    pub fn import_heard(&mut self, said: Result<Value, No>) {
        if !self.crm.import.sent.is_empty() {
            let sent = self.crm.import.sent.remove(0);
            heard(self, sent, said);
        }
    }
}
