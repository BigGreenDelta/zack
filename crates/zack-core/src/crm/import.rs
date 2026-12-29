//! Customers from another program, with a key or as files.
//!
//! What the other program says is kept as rows first (`import_rows`). Zack looks at all of it, says what
//! a run would do and waits for a yes. Then it writes in small steps, so nobody has to wait for it, and
//! goes on after a stop or a restart. [`advance`] does the next step, whichever that is: the server calls
//! it until nothing is left. The preview and the run are the same code, see [`write::work`].
use crate::access::{Viewer, db, json, unjson, unwire, wire, wrong};
use crate::sync::{Audience, Frame, hint, swept_seq};
use crate::{Call, Core, Tx, human_of};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{Row, postgres::PgRow};
use std::collections::BTreeMap;
use zack_proto::{ErrorCode::*, *};

mod blend;
mod deals;
mod links;
mod settle;
mod setup;
mod shape;
mod undo;
mod values;
mod write;

/// The order in which records come over: each kind only points at earlier ones.
pub(super) const ORDER: [ImportKind; 7] = [
    ImportKind::Field,
    ImportKind::Pipeline,
    ImportKind::Company,
    ImportKind::Contact,
    ImportKind::Deal,
    ImportKind::Note,
    ImportKind::Task,
];
/// More problems than this are only counted.
const PROBLEMS: usize = 100;
/// The runs that an answer tells about.
const RUNS: i64 = 20;

/// Where a run stands.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Place {
    /// Everything came in.
    read: bool,
    /// The columns, the people and the companies behind the names are worked out.
    settled: bool,
    /// How many of the steps are through, see `write` and `undo`.
    step: usize,
    /// The last row or record of the step that is running.
    after: i64,
    last: Option<Id>,
    /// What the reader of the other program keeps.
    reader: Value,
    /// What it could not bring.
    told: Vec<(ImportKind, ImportWhy, Option<String>)>,
    /// The people that somebody decided about. Zack does not guess them again.
    named: Vec<String>,
    /// The files have the ids of HubSpot.
    hubspot: bool,
    /// Whose ids these are, see [`links::accounts`].
    accounts: Vec<String>,
}
/// A column with what the answer does not say about it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Column {
    of: ImportKind,
    column: String,
    field: String,
    #[serde(default)]
    samples: Vec<String>,
    #[serde(default)]
    guessed: bool,
    #[serde(default)]
    way: values::Way,
    /// For an own field: how it is called there, and what is in it.
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    r#type: Option<FieldType>,
    #[serde(default)]
    options: Vec<FieldOption>,
}
struct Run {
    id: Id,
    auth: AuthContext,
    /// The person behind it, who may have let an agent do it.
    owner: Id,
    source: ImportSource,
    account: String,
    key: Option<KeyRef>,
    mails: bool,
    zone: String,
    scope: Scope,
    state: ImportState,
    was: Option<ImportState>,
    waits: Option<ImportWait>,
    place: Place,
    counts: BTreeMap<ImportKind, ImportCount>,
    people: Vec<ImportPerson>,
    columns: Vec<Column>,
    problems: Vec<ImportProblem>,
    problems_count: u32,
    at: Time,
    ended: Option<Time>,
}
fn run(row: &PgRow) -> Result<Run, ErrorCode> {
    let workspace = row.get("workspace_id");
    let counts: Vec<ImportCount> = {
        let all: BTreeMap<String, ImportCount> = unjson(row.get("counts"))?;
        all.into_values().collect()
    };
    Ok(Run {
        id: row.get("id"),
        auth: AuthContext {
            workspace,
            actor: row.get("actor_id"),
            connection: row.get("connection_id"),
            private: row.get("private"),
        },
        owner: row.get("owner_id"),
        source: unwire(row.get("source"))?,
        account: row.get("account"),
        key: row.get::<Option<Value>, _>("key").map(unjson).transpose()?,
        mails: row.get("mails"),
        zone: row.get("zone"),
        scope: unwire(row.get("scope"))?,
        state: unwire(row.get("state"))?,
        was: row
            .get::<Option<&str>, _>("was_state")
            .map(unwire)
            .transpose()?,
        waits: row
            .get::<Option<Value>, _>("waits")
            .map(unjson)
            .transpose()?,
        place: unjson(row.get("place"))?,
        counts: counts.into_iter().map(|c| (c.of, c)).collect(),
        people: unjson(row.get("people"))?,
        columns: unjson(row.get("columns"))?,
        problems: unjson(row.get("problems"))?,
        problems_count: u32::try_from(row.get::<i32, _>("problems_count")).unwrap_or(0),
        at: row.get("created_at"),
        ended: row.get("ended_at"),
    })
}
impl Run {
    async fn load(tx: &mut Tx<'_>, workspace: Id, id: Id) -> Result<Option<Self>, ErrorCode> {
        let row = sqlx::query(concat!(
            "SELECT i.*,",
            human_of!("$1", "i.actor_id"),
            " AS owner_id FROM crm_imports i WHERE workspace_id=$1 AND id=$2 FOR UPDATE"
        ))
        .bind(workspace)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        row.as_ref().map(run).transpose()
    }
    async fn save(&self, tx: &mut Tx<'_>) -> Result<(), ErrorCode> {
        let counts: BTreeMap<String, &ImportCount> =
            self.counts.iter().map(|(of, c)| (wire(of), c)).collect();
        sqlx::query(
            "UPDATE crm_imports SET account=$3,state=$4,was_state=$5,waits=$6,place=$7,counts=$8,people=$9,columns=$10,
               problems=$11,problems_count=$12,ended_at=$13,key=$14,connection_id=$15,private=$16,actor_id=$17,updated_at=clock_timestamp()
             WHERE workspace_id=$1 AND id=$2",
        )
        .bind(self.auth.workspace)
        .bind(self.id)
        .bind(&self.account)
        .bind(wire(&self.state))
        .bind(self.was.as_ref().map(wire))
        .bind(self.waits.as_ref().map(json).transpose()?)
        .bind(json(&self.place)?)
        .bind(json(&counts)?)
        .bind(json(&self.people)?)
        .bind(json(&self.columns)?)
        .bind(json(&self.problems)?)
        .bind(i32::try_from(self.problems_count).unwrap_or(i32::MAX))
        .bind(self.ended)
        .bind(self.key.as_ref().map(json).transpose()?)
        .bind(self.auth.connection)
        .bind(self.auth.private)
        .bind(self.auth.actor)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        Ok(())
    }
    fn answer(self) -> ImportRun {
        let columns = self.columns.into_iter().map(|c| ImportColumn {
            of: c.of,
            column: c.column,
            field: c.field,
            samples: Some(c.samples).filter(|s| !s.is_empty()),
            guessed: c.guessed.then_some(true),
        });
        let mut counts: Vec<ImportCount> = self.counts.into_values().collect();
        counts.sort_by_key(|c| ORDER.iter().position(|of| *of == c.of));
        ImportRun {
            id: self.id,
            source: self.source,
            state: self.state,
            account: Some(
                self.account
                    .split('#')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            )
            .filter(|a| !a.is_empty()),
            by: self.auth.actor,
            at: self.at,
            ended: self.ended,
            counts,
            people: self.people,
            columns: columns.collect(),
            problems: self.problems,
            problems_count: self.problems_count,
            waits: self.waits.as_ref().map(|w| w.why.says(w.with.as_deref())),
            waits_for: self.waits,
        }
    }
    fn count(&mut self, of: ImportKind) -> &mut ImportCount {
        self.counts.entry(of).or_insert(ImportCount {
            of,
            all: 0,
            done: 0,
            new: 0,
            changed: 0,
            same: 0,
            left_out: 0,
        })
    }
    fn problem(
        &mut self,
        of: ImportKind,
        who: (Option<String>, Option<String>),
        why: ImportWhy,
        with: Option<String>,
    ) {
        self.problems_count += 1;
        if self.problems.len() < PROBLEMS {
            self.problems.push(ImportProblem {
                of,
                outside: who.0,
                name: who.1,
                why: Some(why),
                says: why.says(with.as_deref()),
                with,
            });
        }
    }
    /// The plan has to be made again from here on.
    fn replan(&mut self) {
        self.place = Place {
            read: self.place.read,
            reader: self.place.reader.take(),
            told: std::mem::take(&mut self.place.told),
            named: std::mem::take(&mut self.place.named),
            hubspot: self.place.hubspot,
            ..Place::default()
        };
        self.problems.clear();
        self.problems_count = 0;
        for (of, why, with) in self.place.told.clone() {
            self.problem(of, (None, None), why, with);
        }
        for count in self.counts.values_mut() {
            (
                count.done,
                count.new,
                count.changed,
                count.same,
                count.left_out,
            ) = (0, 0, 0, 0, 0);
        }
    }
    fn stop(&mut self, state: ImportState) {
        self.was = Some(self.state);
        self.state = state;
    }
    fn wait(&mut self, why: ImportWhy, with: Option<String>) {
        self.waits = Some(ImportWait { why, with });
    }
}

pub async fn crm_import(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmImportInput,
) -> Result<CrmImportOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let one = match (input.start, input.rows, input.run) {
        (Some(input), ..) => start(tx, call, &viewer, input).await?,
        (_, Some(input), _) => rows(tx, &viewer, input).await?,
        (.., Some(input)) => step(tx, call, &viewer, input).await?,
        _ => {
            let rows = sqlx::query(concat!(
                "SELECT i.*,",
                human_of!("$1", "i.actor_id"),
                " AS owner_id FROM crm_imports i WHERE workspace_id=$1 AND (actor_id=$2 OR $3 AND scope='workspace'
                   OR $5 AND ",
                human_of!("$1", "i.actor_id"),
                "=$2)
                 ORDER BY created_at DESC,id DESC LIMIT $4",
            ))
            .bind(viewer.workspace)
            .bind(viewer.actor)
            .bind(viewer.admin)
            .bind(RUNS)
            .bind(viewer.human)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
            let runs = rows.iter().map(|row| Ok(run(row)?.answer()));
            let runs = runs.collect::<Result<_, ErrorCode>>()?;
            return Ok(CrmImportOutput { runs });
        }
    };
    Ok(CrmImportOutput {
        runs: vec![one.answer()],
    })
}
/// A run that this viewer may look at and decide about: their own, one of their agents, and for an
/// admin every one for the whole team. An agent has only its own.
async fn mine(tx: &mut Tx<'_>, viewer: &Viewer, id: Id) -> Result<Run, ErrorCode> {
    let run = Run::load(tx, viewer.workspace, id).await?.ok_or(NotFound)?;
    let theirs = viewer.human && run.owner == viewer.actor;
    let open =
        run.auth.actor == viewer.actor || theirs || viewer.admin && run.scope == Scope::Workspace;
    if open { Ok(run) } else { Err(NotFound) }
}

async fn start(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    input: ImportStart,
) -> Result<Run, ErrorCode> {
    let auth = call.auth;
    let zone = input.zone.unwrap_or_else(|| "UTC".into());
    let known: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_timezone_names WHERE name=$1)")
            .bind(&zone)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    if !known {
        return Err(wrong("zone"));
    }
    // A deal needs a pipeline and a currency, and what a run would do is counted against them.
    super::setup::first_use(tx, auth).await?;
    let scope = input.scope.unwrap_or(Scope::Workspace);
    // An agent could not see what it brings.
    if scope == Scope::Private && !viewer.delegated {
        return Err(Forbidden);
    }
    let made = sqlx::query(
        "INSERT INTO crm_imports(workspace_id,id,actor_id,connection_id,private,source,account,key,mails,zone,scope)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT DO NOTHING",
    )
    .bind(auth.workspace)
    .bind(input.id)
    .bind(auth.actor)
    .bind(auth.connection)
    .bind(auth.private)
    .bind(wire(&input.source))
    .bind(account(input.name.as_deref().unwrap_or_default(), scope, viewer.owner))
    .bind(input.key.as_ref().map(json).transpose()?)
    .bind(input.mails.unwrap_or(false))
    .bind(zone)
    .bind(wire(&scope))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if made.rows_affected() == 0 {
        return Err(StaleRevision);
    }
    Run::load(tx, auth.workspace, input.id)
        .await?
        .ok_or(Unavailable)
}
/// What only one person sees is a world of its own: the same customer can be there for everybody too.
fn account(name: &str, scope: Scope, owner: Id) -> String {
    match scope {
        Scope::Workspace => name.replace('#', " "),
        Scope::Private => format!(
            "{}#{owner}",
            name.replace('#', " ").chars().take(140).collect::<String>()
        ),
    }
}

/// A record of the other program on its way in.
pub struct Outside {
    pub of: ImportKind,
    /// Its id there.
    pub id: String,
    /// By the names of its columns. A name that begins with `=` is a field here and needs no column.
    pub data: Map<String, Value>,
}
async fn keep(tx: &mut Tx<'_>, run: &mut Run, all: Vec<Outside>) -> Result<(), ErrorCode> {
    // One that comes twice in the same breath is one, and what it says last counts.
    let mut once: BTreeMap<(ImportKind, String), Map<String, Value>> = BTreeMap::new();
    let mut order = vec![];
    for one in all {
        let id: String = one.id.chars().take(200).collect();
        match once.entry((one.of, id)) {
            std::collections::btree_map::Entry::Occupied(mut held) => {
                held.get_mut().extend(one.data)
            }
            std::collections::btree_map::Entry::Vacant(free) => {
                order.push(free.key().clone());
                free.insert(one.data);
            }
        }
    }
    let kinds: Vec<String> = order.iter().map(|(of, _)| wire(of)).collect();
    let ids: Vec<&str> = order.iter().map(|(_, id)| &**id).collect();
    let data: Vec<Value> = order
        .iter()
        .filter_map(|k| once.remove(k))
        .map(Value::Object)
        .collect();
    let new: Vec<(String, i64)> = sqlx::query_as(
        "WITH held AS (SELECT coalesce(max(place),0) AS top FROM import_rows WHERE workspace_id=$1 AND run_id=$2),
           put AS (INSERT INTO import_rows AS r(workspace_id,run_id,of,outside_id,place,data)
             SELECT $1,$2,n.of,n.id,held.top+n.place,n.data
             FROM held,unnest($3::text[],$4::text[],$5::jsonb[]) WITH ORDINALITY n(of,id,data,place)
             ON CONFLICT(workspace_id,run_id,of,outside_id) DO UPDATE SET data=r.data||excluded.data
             RETURNING of,xmax=0 AS new)
         SELECT of,count(*) FILTER (WHERE new) FROM put GROUP BY of",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(kinds)
    .bind(ids)
    .bind(data)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (of, new) in new {
        run.count(unwire(&of)?).all += u32::try_from(new).unwrap_or(u32::MAX);
    }
    Ok(())
}

async fn rows(tx: &mut Tx<'_>, viewer: &Viewer, input: ImportRows) -> Result<Run, ErrorCode> {
    let mut run = mine(tx, viewer, input.id).await?;
    if run.source != ImportSource::Csv || run.state != ImportState::Reading || run.place.read {
        return Err(InvalidTransition);
    }
    if matches!(input.of, ImportKind::Pipeline | ImportKind::Field) {
        return Err(wrong("of"));
    }
    let given = input.into.unwrap_or_default();
    // An export has the same head twice now and then. The second one gets a name of its own.
    let mut names: Vec<String> = vec![];
    for (n, column) in input.columns.iter().enumerate() {
        let name: String = column
            .trim()
            .trim_start_matches('=')
            .chars()
            .take(180)
            .collect();
        let name = if name.is_empty() {
            format!("Column {}", n + 1)
        } else {
            name
        };
        let twin = (2..).map(|n| format!("{name} ({n})"));
        let name = std::iter::once(name.clone())
            .chain(twin)
            .find(|name| !names.contains(name));
        names.extend(name);
    }
    for (name, head) in names.iter().zip(&input.columns) {
        // The second one of a pair goes where the first one does.
        let twin = settle::twin(name, &names);
        let twin = run
            .columns
            .iter()
            .find(|c| c.of == input.of && Some(&*c.column) == twin)
            .map(|c| c.field.clone());
        let held = run
            .columns
            .iter_mut()
            .find(|c| c.of == input.of && c.column == *name);
        let told = given.get(name).or_else(|| given.get(head));
        let field = match told {
            Some(field) => settle::field(input.of, field).ok_or_else(|| wrong("into"))?,
            None if held.is_some() => continue,
            None => twin.unwrap_or_else(|| settle::guess(input.of, name)),
        };
        let guessed = told.is_none();
        match held {
            Some(held) => (held.field, held.guessed) = (field, guessed),
            None => run.columns.push(Column {
                of: input.of,
                column: name.clone(),
                field,
                samples: vec![],
                guessed,
                way: values::Way::default(),
                name: Some(name.clone()),
                r#type: None,
                options: vec![],
            }),
        }
    }
    let of_id = run
        .columns
        .iter()
        .find(|c| c.of == input.of && c.field == "id");
    let of_id = of_id.and_then(|c| names.iter().position(|n| *n == c.column));
    let id_of = |cells: &[String]| {
        let id = values::cut(values::clean(cells.get(of_id?)?), 200).0;
        Some(id).filter(|id| !id.is_empty())
    };
    let ids: Vec<String> = input.rows.iter().filter_map(|cells| id_of(cells)).collect();
    // The first line with an id says who it is. Another one is somebody else, and stays out.
    let held: Vec<(String, sqlx::types::Json<Map<String, Value>>)> = sqlx::query_as(
        "SELECT outside_id,data FROM import_rows WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND outside_id=ANY($4)",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&input.of))
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut held: BTreeMap<String, Map<String, Value>> =
        held.into_iter().map(|(id, data)| (id, data.0)).collect();
    let all = input.rows.into_iter().filter_map(|cells| {
        let mut data = Map::new();
        for (name, cell) in names.iter().zip(&cells) {
            let cell = values::clean(cell);
            if !cell.is_empty() {
                data.insert(name.clone(), values::cut(cell, 70_000).0.into());
            }
        }
        if data.is_empty() {
            return None;
        }
        let own = settle::print(&data);
        let id = match id_of(&cells) {
            Some(id) => {
                let first = held.entry(id.clone()).or_insert_with(|| data.clone());
                if *first == data {
                    id
                } else {
                    data.insert("=twice".into(), id.into());
                    own
                }
            }
            None => own,
        };
        Some(Outside {
            of: input.of,
            id,
            data,
        })
    });
    let all = all.collect();
    keep(tx, &mut run, all).await?;
    run.place.read = input.last;
    run.save(tx).await?;
    Ok(run)
}

async fn step(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    input: ImportRunStep,
) -> Result<Run, ErrorCode> {
    use ImportState::*;
    let mut run = mine(tx, viewer, input.id).await?;
    let changed = input.people.is_some() || input.into.is_some();
    // What goes where is decided before the first record is written.
    let early =
        matches!(run.state, Reading | Ready) || run.state == Stopped && run.was == Some(Reading);
    if changed && !early {
        return Err(InvalidTransition);
    }
    if let Some(people) = input.people {
        for (outside, is) in people {
            if let Some(id) = is {
                let found = crate::access::person(tx, viewer.workspace, id).await;
                let human = found.is_ok_and(|p| p.human);
                if !human || run.scope == Scope::Private && id != run.owner {
                    return Err(wrong("people"));
                }
            }
            let one = run.people.iter_mut().find(|p| p.outside == outside);
            one.ok_or_else(|| wrong("people"))?.is = is;
            if !run.place.named.contains(&outside) {
                run.place.named.push(outside);
            }
        }
    }
    for column in input.into.into_iter().flatten() {
        let held = run
            .columns
            .iter_mut()
            .find(|c| c.of == column.of && c.column == column.column);
        let held = held.ok_or_else(|| wrong("into"))?;
        held.field = settle::field(column.of, &column.field).ok_or_else(|| wrong("into"))?;
        held.guessed = false;
    }
    if changed && run.place.read {
        run.replan();
        // Every person that was found or named stays, so only the rest is worked out again.
        run.state = Reading;
    }
    // Whoever began it may be signed out for good, like an agent of theirs. Then it goes on in the name
    // of whoever says so, and with their rights.
    let goes = matches!(input.step, ImportStep::Write | ImportStep::Undo);
    let taken = goes
        && run.auth.actor != call.auth.actor
        && matches!(signed_in(tx, &run).await, Err(Unauthenticated));
    if taken {
        run.owner = viewer.owner;
    }
    match (input.step, run.state) {
        (ImportStep::Look, _) => {
            if !changed {
                return Ok(run);
            }
        }
        (ImportStep::Write, _) if changed => return Err(InvalidTransition),
        // Somebody else may do more or less, so they see first what it comes to.
        (ImportStep::Write, Ready) if taken => {
            run.state = Reading;
            run.replan();
        }
        (ImportStep::Write, Ready) => {
            run.state = Writing;
            run.replan();
            run.place.settled = true;
        }
        // It goes on where it was.
        (ImportStep::Write, Stopped | Failed) => {
            run.state = run.was.take().ok_or(Unavailable)?;
        }
        (ImportStep::Write, Reading | Writing | Undoing) => {}
        (ImportStep::Stop, Reading | Writing | Undoing) => run.stop(Stopped),
        (ImportStep::Undo, Done) => undo::begin(tx, &mut run).await?,
        (ImportStep::Undo, Writing) => undo::begin(tx, &mut run).await?,
        // Nothing was written yet, so nothing has to go but the rows.
        (ImportStep::Undo, Reading | Ready) => finish(tx, &mut run, Undone).await?,
        (ImportStep::Undo, Stopped | Failed) => match run.was {
            Some(Reading) => finish(tx, &mut run, Undone).await?,
            Some(Undoing) => run.state = Undoing,
            _ => undo::begin(tx, &mut run).await?,
        },
        _ => return Err(InvalidTransition),
    }
    if goes {
        run.waits = None;
        if taken || run.auth.actor == call.auth.actor {
            run.auth = call.auth;
        }
    }
    run.save(tx).await?;
    Ok(run)
}
/// The run is over. What it is made of goes, what it did stays known.
async fn finish(tx: &mut Tx<'_>, run: &mut Run, state: ImportState) -> Result<(), ErrorCode> {
    sqlx::query("DELETE FROM import_rows WHERE workspace_id=$1 AND run_id=$2")
        .bind(run.auth.workspace)
        .bind(run.id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    run.state = state;
    (run.was, run.waits) = (None, None);
    run.ended = Some(Utc::now());
    Ok(())
}
/// Whether a write of this input only looks or brings rows, so that it is no news to anybody.
pub(crate) fn quiet(input: &CrmImportInput) -> bool {
    let moves = |r: &ImportRunStep| matches!(r.step, ImportStep::Write | ImportStep::Undo);
    !input.run.as_ref().is_some_and(moves)
}

// ---- What the server does ----

/// Runs that have something to do, the one that waited longest first.
pub async fn running(core: &Core, workspace: Id) -> Result<Vec<Id>, ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    sqlx::query_scalar(
        "SELECT id FROM crm_imports WHERE workspace_id=$1 AND state IN ('reading','writing','undoing') ORDER BY updated_at",
    )
    .bind(workspace)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)
}
/// Rows of a run that nobody finished are somebody's customers lying around. They go after this many days.
const KEPT: i32 = 30;
pub async fn tidy(core: &Core, workspace: Id) -> Result<(), ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    let old: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM crm_imports WHERE workspace_id=$1 AND state IN ('reading','ready','stopped','failed')
           AND updated_at<now()-make_interval(days=>$2) AND was_state IS DISTINCT FROM 'writing' AND was_state IS DISTINCT FROM 'undoing'",
    )
    .bind(workspace)
    .bind(KEPT)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    for id in old {
        if let Some(mut run) = Run::load(&mut tx, workspace, id).await? {
            finish(&mut tx, &mut run, ImportState::Undone).await?;
            run.save(&mut tx).await?;
        }
    }
    tx.commit().await.map_err(db)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// There is more to do right away.
    More,
    /// The rows of the other program have to be read.
    Read,
    /// Somebody has to do something, or it is over.
    Rest,
}
/// Does the next step of a run in one transaction.
pub async fn advance(core: &Core, workspace: Id, id: Id) -> Result<Next, ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    // A connection keeps the plan it once made. One from when the tables were empty reads them whole for
    // every record, and a first import fills them faster than Postgres counts anew.
    sqlx::raw_sql("DISCARD PLANS")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    let writes: Option<bool> = sqlx::query_scalar(
        "SELECT state IN ('writing','undoing') FROM crm_imports WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    if writes.ok_or(NotFound)? {
        // The workspace first and the run second, as every operation does it.
        sqlx::query(crate::HOLD)
            .bind(workspace)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
    }
    let mut run = Run::load(&mut tx, workspace, id).await?.ok_or(NotFound)?;
    let writes = writes == Some(true);
    let now_writes = matches!(run.state, ImportState::Writing | ImportState::Undoing);
    if writes != now_writes {
        return Ok(Next::More);
    }
    if !now_writes && !(run.state == ImportState::Reading && run.place.read) {
        let reads = run.state == ImportState::Reading && run.source == ImportSource::Hubspot;
        return Ok(if reads { Next::Read } else { Next::Rest });
    }
    let viewer = match signed_in(&mut tx, &run).await {
        Ok(viewer) => viewer,
        Err(Unauthenticated) => {
            run.stop(ImportState::Stopped);
            run.wait(ImportWhy::SignedOut, None);
            run.save(&mut tx).await?;
            tx.commit().await.map_err(db)?;
            return Ok(Next::Rest);
        }
        Err(code) => return Err(code),
    };
    crate::access::scope_tx(&mut tx, workspace, Some(run.auth.actor)).await?;
    let mut frame = Frame::default();
    let next = match run.state {
        ImportState::Reading if !run.place.settled => {
            settle::settle(&mut tx, &mut run).await?;
            run.place.settled = true;
            Next::More
        }
        ImportState::Undoing => undo::advance(&mut tx, &viewer, &mut run, &mut frame).await?,
        _ => write::advance(&mut tx, &viewer, &mut run, &mut frame).await?,
    };
    if next == Next::Rest && writes {
        // One line in the history says that it happened. The records say where they come from.
        let only = Audience::private(run.owner, run.auth.actor);
        frame.event("crm.import", vec![], vec![], false, only);
    }
    run.save(&mut tx).await?;
    let told = if frame.is_empty() {
        None
    } else {
        frame.stage(&mut tx, viewer_auth(&viewer, &run)).await?;
        let seq = swept_seq(&mut tx, workspace).await?;
        Some(hint(&mut tx, workspace, seq).await?)
    };
    tx.commit().await.map_err(db)?;
    if let Some(hint) = told {
        core.publish_hint(hint);
    }
    Ok(next)
}
fn viewer_auth(viewer: &Viewer, run: &Run) -> AuthContext {
    AuthContext {
        connection: viewer.connection,
        ..run.auth
    }
}
/// Whoever started the run, over that sign-in or a newer one of theirs.
async fn signed_in(tx: &mut Tx<'_>, run: &Run) -> Result<Viewer, ErrorCode> {
    match Viewer::load(tx, run.auth).await {
        Err(Unauthenticated) => {}
        other => return other,
    }
    let other: Option<Id> = sqlx::query_scalar(&format!(
        "SELECT c.id FROM connections c WHERE c.workspace_id=$1 AND c.actor_id=$2 AND {} ORDER BY c.created_at DESC,c.id LIMIT 1",
        crate::auth::signed_in_sql("c")
    ))
    .bind(run.auth.workspace)
    .bind(run.auth.actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let connection = other.ok_or(Unauthenticated)?;
    Viewer::load(
        tx,
        AuthContext {
            connection,
            ..run.auth
        },
    )
    .await
}

/// What the reader of the other program has to know.
pub struct Reading {
    pub auth: AuthContext,
    pub key: KeyRef,
    pub mails: bool,
    /// What it kept the last time.
    pub place: Value,
}
pub async fn reading(core: &Core, workspace: Id, id: Id) -> Result<Option<Reading>, ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    let run = Run::load(&mut tx, workspace, id).await?.ok_or(NotFound)?;
    let reads = run.state == ImportState::Reading && !run.place.read;
    Ok(run.key.filter(|_| reads).map(|key| Reading {
        auth: run.auth,
        key,
        mails: run.mails,
        place: run.place.reader,
    }))
}
/// A column of the other program that the reader knows more about than its name.
pub struct Known {
    pub of: ImportKind,
    pub column: String,
    /// As in `ImportColumn`.
    pub field: String,
    pub name: String,
    pub r#type: Option<FieldType>,
    pub options: Vec<FieldOption>,
}
impl From<Known> for Column {
    fn from(k: Known) -> Self {
        Self {
            of: k.of,
            column: k.column,
            field: k.field,
            samples: vec![],
            guessed: true,
            way: values::Way::default(),
            name: Some(k.name),
            r#type: k.r#type,
            options: k.options,
        }
    }
}
/// One step of the reader. Everything of it is kept, or nothing.
#[derive(Default)]
pub struct Batch {
    pub rows: Vec<Outside>,
    pub account: Option<String>,
    /// The people there: id, name, address.
    pub people: Vec<(String, String, Option<String>)>,
    pub columns: Vec<Known>,
    pub problems: Vec<(ImportKind, ImportWhy, Option<String>)>,
    /// Where the reader stood before, and where it stands now.
    pub from: Value,
    pub place: Value,
    /// Nothing more comes.
    pub last: bool,
}
/// False if somebody stopped the run meanwhile, or another server was faster.
pub async fn take(core: &Core, workspace: Id, id: Id, batch: Batch) -> Result<bool, ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    let mut run = Run::load(&mut tx, workspace, id).await?.ok_or(NotFound)?;
    if run.state != ImportState::Reading || run.place.read || run.place.reader != batch.from {
        return Ok(false);
    }
    if let Some(name) = batch.account {
        run.account = account(&name, run.scope, run.owner);
    }
    for (outside, name, email) in batch.people {
        if !run.people.iter().any(|p| p.outside == outside) {
            run.people.push(ImportPerson {
                outside,
                name,
                email,
                is: None,
                records: 0,
            });
        }
    }
    for column in batch.columns {
        if !run
            .columns
            .iter()
            .any(|c| c.of == column.of && c.column == column.column)
        {
            run.columns.push(column.into());
        }
    }
    keep(&mut tx, &mut run, batch.rows).await?;
    for (of, why, with) in batch.problems {
        // The reader says it once, and a plan that is made anew must not forget it.
        run.problem(of, (None, None), why, with.clone());
        run.place.told.push((of, why, with));
    }
    run.place.reader = batch.place;
    run.place.read = batch.last;
    run.waits = None;
    run.save(&mut tx).await?;
    tx.commit().await.map_err(db)?;
    Ok(true)
}
/// Something went wrong again and again. A person can say that it goes on.
pub async fn broke(core: &Core, workspace: Id, id: Id) -> Result<(), ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    let mut run = Run::load(&mut tx, workspace, id).await?.ok_or(NotFound)?;
    if matches!(
        run.state,
        ImportState::Reading | ImportState::Writing | ImportState::Undoing
    ) {
        run.stop(ImportState::Failed);
        run.save(&mut tx).await?;
    }
    tx.commit().await.map_err(db)
}
/// The reader cannot go on. With `by_itself` it tries again later, else a person has to do something.
pub async fn halt(
    core: &Core,
    workspace: Id,
    id: Id,
    why: ImportWhy,
    with: Option<String>,
    by_itself: bool,
) -> Result<(), ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    crate::access::scope_tx(&mut tx, workspace, None).await?;
    let mut run = Run::load(&mut tx, workspace, id).await?.ok_or(NotFound)?;
    if run.state == ImportState::Reading {
        run.wait(why, with);
        if !by_itself {
            run.stop(ImportState::Stopped);
        }
        run.save(&mut tx).await?;
    }
    tx.commit().await.map_err(db)
}
