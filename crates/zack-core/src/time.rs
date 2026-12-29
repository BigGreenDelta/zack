//! Time: who worked on what, for how long. The rules stand in `docs/TIME.md`.

use crate::access::{
    Cursor, Get, Viewer, accountable, db, json, now, object, page_size, rows_by_id, standing_sql,
    total, visible, withheld, wrong,
};
use crate::projects::guard;
use crate::sync::{Audience, Frame, bump_epoch, diff};
use crate::{Call, Tx, contact_visible, human_of};
use sha2::{Digest, Sha256};
use sqlx::{Row, postgres::PgRow};
use zack_proto::{ErrorCode::*, *};

/// A pause this short belongs to the work of an agent.
const PAUSE: i64 = 10;

/// A clock that is this far ahead still means now. The app puts its own times right before it sends
/// them, all by the same amount.
const AHEAD: i64 = 60;

/// Whether the day of the row `e` is closed: settled, or handed in and waiting for that.
macro_rules! closed {
    () => {
        closed!("_l.state<>'returned'")
    };
    ($state:literal) => {
        concat!("EXISTS(SELECT FROM time_locks _l WHERE _l.workspace_id=e.workspace_id AND _l.archived_at IS NULL AND ",$state,"
        AND (_l.person_id IS NULL OR _l.person_id=e.person_id) AND e.day<=_l.until_day AND (_l.from_day IS NULL OR e.day>=_l.from_day))")
    };
}
/// The columns of an entry `e`, with what follows from them. Only the import from v1 dates a row by the
/// moment its work began.
const COLUMNS: &str = concat!(
    "e.*,NOT e.timer AND NOT e.agent AND e.created_at=e.started_at AS old,(extract(epoch FROM (e.started_at AT TIME ZONE e.zone)-(e.started_at AT TIME ZONE 'UTC'))/60)::int AS start_offset,
    (extract(epoch FROM (e.ended_at AT TIME ZONE e.zone)-(e.ended_at AT TIME ZONE 'UTC'))/60)::int AS end_offset,
    e.ended_at IS NOT NULL AND ",
    closed!(),
    " AS locked,e.ended_at IS NOT NULL AND ",
    closed!("_l.state='settled'"),
    " AS settled"
);

fn cents(row: &PgRow, column: &str) -> Result<Option<u32>, ErrorCode> {
    let n: Option<i32> = row.get(column);
    n.map(|n| n.try_into().map_err(|_| Unavailable)).transpose()
}
fn entry(row: &PgRow) -> Result<TimeEntry, ErrorCode> {
    Ok(TimeEntry {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        person: row.get("person_id"),
        author: row.get("author_id"),
        agent: row.get("agent"),
        project: row.get("project_id"),
        issue: row.get("issue_id"),
        note: row.get("note"),
        start: row.get("started_at"),
        end: row.get("ended_at"),
        day: row.get("day"),
        offset: row.get("start_offset"),
        end_offset: row.get("end_offset"),
        timer: row.get("timer"),
        cut: row.get("cut"),
        late: row.get("late"),
        billable: row.get("billable"),
        rate_cents: cents(row, "rate_cents")?,
        currency: row.get("currency"),
        locked: row.get("locked"),
        settled: row.get("settled"),
        old: row.get("old"),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    })
}
fn worth(row: &PgRow) -> Result<TimeProject, ErrorCode> {
    Ok(TimeProject {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        billable: row.get("billable"),
        rate_cents: cents(row, "rate_cents")?,
        currency: row.get("currency"),
        budget_minutes: cents(row, "budget_minutes")?,
    })
}
fn lock(row: &PgRow) -> Result<TimeLock, ErrorCode> {
    Ok(TimeLock {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        person: row.get("person_id"),
        from: row.get("from_day"),
        until: row.get("until_day"),
        state: match row.get("state") {
            "handed_in" => LockState::HandedIn,
            "returned" => LockState::Returned,
            _ => LockState::Settled,
        },
        note: row.get("note"),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    })
}

// ---- Who reads what ----

/// Whether entry `e` hangs on an issue that this viewer may not know, with the binds of `standing_sql`.
fn hidden_sql() -> String {
    format!(
        "(e.issue_id IS NOT NULL AND {}=2) AS hidden",
        standing_sql("'issue'", "e.issue_id")
    )
}
/// The entry as this viewer reads it. The note may repeat what the issue is called.
fn for_reader(viewer: &Viewer, hidden: bool, entry: &mut TimeEntry) {
    if hidden {
        (entry.issue, entry.note) = (None, None);
    }
    if !viewer.admin {
        (entry.rate_cents, entry.currency) = (None, None);
    }
}
/// The same for one that was kept, with the rights of today.
pub(crate) async fn redact(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    entry: &mut TimeEntry,
) -> Result<(), ErrorCode> {
    let hidden = match entry.issue {
        Some(issue) => withheld(tx, viewer, "issue", issue).await?,
        None => false,
    };
    for_reader(viewer, hidden, entry);
    Ok(())
}
pub(crate) fn redact_worth(viewer: &Viewer, worth: &mut TimeProject) {
    if !viewer.admin {
        (worth.rate_cents, worth.budget_minutes) = (None, None);
    }
}
/// Which of these fields of a change to an entry the viewer may read. Only the person whose time it
/// is reads in the history what an entry was about: today's rights say nothing about an issue that it
/// has left.
pub(crate) async fn readable_change(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    entry: Id,
    changes: &[Change],
    field: &str,
) -> Result<bool, ErrorCode> {
    if matches!(field, "rate_cents" | "currency" | "budget_minutes") {
        return Ok(viewer.admin);
    }
    if !matches!(field, "issue" | "note") {
        return Ok(true);
    }
    let Some(now) = stored(tx, viewer.workspace, &[entry]).await?.pop() else {
        return Ok(false);
    };
    if !viewer.reads_private_of(now.person) {
        return Ok(false);
    }
    let named = changes.iter().filter(|c| c.field == "issue");
    let named = named.flat_map(|c| [&c.before, &c.after]).flatten();
    let named = named.filter_map(|id| serde_json::from_value(id.clone()).ok());
    for issue in named.chain(now.issue).collect::<Vec<Id>>() {
        if withheld(tx, viewer, "issue", issue).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Removed ones are in none of these lists.
pub(crate) async fn entries(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    ids: &[Id],
) -> Result<Vec<TimeEntry>, ErrorCode> {
    sqlx::query(&format!(
        "SELECT {COLUMNS},{} FROM time_entries e WHERE e.workspace_id=$1 AND e.id=ANY($5) AND {}=0 ORDER BY e.id",
        hidden_sql(),
        standing_sql("'time_entry'", "e.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(|row| {
        let mut entry = entry(row)?;
        for_reader(viewer, row.get("hidden"), &mut entry);
        Ok(entry)
    })
    .collect()
}
/// Whoever they belong to, and removed ones as well.
pub(crate) async fn stored(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<TimeEntry>, ErrorCode> {
    let sql =
        format!("SELECT {COLUMNS} FROM time_entries e WHERE e.workspace_id=$1 AND e.id=ANY($2)");
    let rows = rows_by_id(tx, workspace, ids, &sql).await?;
    rows.iter().map(entry).collect()
}
pub(crate) async fn worths(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<TimeProject>, ErrorCode> {
    let sql = "SELECT * FROM time_projects WHERE workspace_id=$1 AND id=ANY($2) ORDER BY id";
    let rows = rows_by_id(tx, workspace, ids, sql).await?;
    rows.iter().map(worth).collect()
}
pub(crate) async fn locks(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<TimeLock>, ErrorCode> {
    let sql = "SELECT * FROM time_locks WHERE workspace_id=$1 AND id=ANY($2) ORDER BY id";
    let rows = rows_by_id(tx, workspace, ids, sql).await?;
    rows.iter().map(lock).collect()
}
pub(crate) async fn open_locks(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    ids: &[Id],
) -> Result<Vec<TimeLock>, ErrorCode> {
    let mut locks = locks(tx, viewer.workspace, ids).await?;
    locks.retain(|l| {
        !l.archived && (viewer.admin || l.person.is_none_or(|p| viewer.reads_private_of(p)))
    });
    Ok(locks)
}
pub(crate) async fn lock_audience(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Option<Id>,
) -> Result<Audience, ErrorCode> {
    let Some(person) = person else {
        return Ok(Audience::workspace());
    };
    let mut actors = admins(tx, workspace).await?;
    actors.push(person);
    Ok(Audience {
        workspace: false,
        owners: vec![person],
        actors,
    })
}
async fn admins(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<Id>, ErrorCode> {
    sqlx::query_scalar(
        "SELECT id FROM actors WHERE workspace_id=$1 AND kind='human' AND role IN ('owner','admin')
           AND enabled AND archived_at IS NULL",
    )
    .bind(workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}
/// The person, their agents with the private grant, whoever wrote it, and the admins.
pub(crate) async fn audience(
    tx: &mut Tx<'_>,
    workspace: Id,
    entry: &TimeEntry,
) -> Result<Audience, ErrorCode> {
    let mut actors = admins(tx, workspace).await?;
    actors.extend([entry.person, entry.author]);
    Ok(Audience {
        workspace: false,
        owners: vec![entry.person],
        actors,
    })
}

// ---- Reading ----

pub async fn time_list(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: TimeListInput,
) -> Result<TimeListOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let limit = page_size(input.limit)?;
    let team = input.team == Some(true);
    if (team || input.person.is_some_and(|p| p != viewer.owner)) && !viewer.admin {
        return Err(Forbidden);
    }
    let person = input.person.or((!team).then_some(viewer.owner));
    let query = TimeListInput {
        cursor: None,
        limit: None,
        ..input.clone()
    };
    let cursors = Cursor::new(call.auth, &("time.list", &query))?;
    let after: Option<(Time, Id)> = cursors.read(input.cursor.as_deref())?;
    // Asking for an issue must not tell that somebody worked on one that is hidden. Neither must
    // asking for a customer that is.
    let found = format!(
        "SELECT {COLUMNS},{} FROM time_entries e WHERE e.workspace_id=$1 AND {}=0
           AND ($5::uuid IS NULL OR e.person_id=$5) AND ($6::uuid IS NULL OR e.project_id=$6)
           AND ($7::uuid IS NULL OR e.issue_id=$7 AND {}<2)
           AND ($8::text IS NULL OR EXISTS(SELECT FROM contacts k WHERE k.workspace_id=$1 AND k.project_id=e.project_id
             AND lower(btrim(k.company))=lower(btrim($8)) AND k.archived_at IS NULL AND {}))
           AND ($9::date IS NULL OR e.day>=$9) AND ($10::date IS NULL OR e.day<=$10)
           AND ($11::boolean IS NULL OR (e.ended_at IS NULL)=$11) AND ($12::boolean IS NULL OR e.agent=$12)",
        hidden_sql(),
        standing_sql("'time_entry'", "e.id"),
        standing_sql("'issue'", "$7"),
        contact_visible!()
    );
    macro_rules! bound {
        ($sql:expr) => {
            sqlx::query($sql)
                .bind(viewer.workspace)
                .bind(viewer.actor)
                .bind(viewer.owner)
                .bind(viewer.delegated)
                .bind(person)
                .bind(input.project)
                .bind(input.issue)
                .bind(&input.company)
                .bind(input.from)
                .bind(input.to)
                .bind(input.running)
                .bind(input.agent)
        };
    }
    let rows = bound!(&format!(
        "WITH found AS ({found}) SELECT *,(SELECT count(*) FROM found) AS total FROM found
         WHERE $13::timestamptz IS NULL OR (started_at,id)<($13,$14::uuid) ORDER BY started_at DESC,id DESC LIMIT $15"
    ))
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    // Whole minutes, so that the sum is what a person adds up from the times on screen.
    let sums = bound!(&format!(
        "WITH found AS ({found}), spent AS (SELECT f.*,60*(floor(extract(epoch FROM coalesce(ended_at,greatest(started_at,clock_timestamp())))/60)-floor(extract(epoch FROM started_at)/60)) AS seconds FROM found f)
         SELECT person_id,project_id,agent,late,round(sum(seconds))::bigint AS seconds,
           coalesce(round(sum(seconds) FILTER (WHERE billable)),0)::bigint AS billable_seconds,
           round(sum(round(seconds*rate_cents/3600)) FILTER (WHERE billable))::bigint AS cents,
           CASE WHEN $13 AND billable THEN currency END AS currency
         FROM spent GROUP BY 1,2,3,4,8 ORDER BY 5 DESC,1,2,8"
    ))
    .bind(viewer.admin)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let short = |n: i64| u32::try_from(n).map_err(|_| Unavailable);
    let sums = sums
        .iter()
        .map(|row| {
            let cents: Option<i64> = row.get("cents");
            let cents = cents.filter(|_| viewer.admin).map(short).transpose()?;
            Ok(TimeSum {
                person: row.get("person_id"),
                project: row.get("project_id"),
                agent: row.get("agent"),
                late: row.get("late"),
                seconds: short(row.get("seconds"))?,
                billable_seconds: short(row.get("billable_seconds"))?,
                currency: row.get("currency"),
                cents,
            })
        })
        .collect::<Result<_, ErrorCode>>()?;
    let locks = sqlx::query(
        "SELECT * FROM time_locks WHERE workspace_id=$1 AND archived_at IS NULL AND ($3 OR person_id IS NULL OR person_id=$2 AND $4)
         ORDER BY until_day,id",
    )
    .bind(viewer.workspace)
    .bind(viewer.owner)
    .bind(viewer.admin)
    .bind(viewer.reads_private_of(viewer.owner))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut items = vec![];
    for row in rows.iter().take(limit as usize) {
        let mut entry = entry(row)?;
        for_reader(&viewer, row.get("hidden"), &mut entry);
        items.push(entry);
    }
    Ok(TimeListOutput {
        cursor: match items.last() {
            Some(e) if rows.len() as i64 > limit => Some(cursors.write(&(e.start, e.id))?),
            _ => None,
        },
        total_count: total(&rows)?,
        items,
        sums,
        locks: locks.iter().map(lock).collect::<Result<_, _>>()?,
    })
}

// ---- Writing ----

pub async fn time_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: TimeSaveInput,
) -> Result<TimeSaveOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let mut done = TimeSaveOutput {
        entry: None,
        project: None,
        lock: None,
        import: None,
    };
    if let Some(edit) = input.entry {
        let mut entry = save(tx, call, &viewer, edit, None).await?;
        redact(tx, &viewer, &mut entry).await?;
        done.entry = Some(entry);
    } else if let Some(edit) = input.project {
        done.project = Some(save_worth(tx, call, &viewer, edit).await?);
    } else if let Some(edit) = input.lock {
        done.lock = Some(save_lock(tx, call, &viewer, edit).await?);
    } else {
        let import = input.import.ok_or(InvalidInput)?;
        done.import = Some(bring(tx, call, &viewer, import).await?);
    }
    Ok(done)
}

/// Which day it is there, and whether there is such a zone.
pub(crate) async fn day_in(tx: &mut Tx<'_>, at: Time, zone: &str) -> Result<Date, ErrorCode> {
    sqlx::query_scalar("SELECT ($1 AT TIME ZONE $2)::date")
        .bind(at)
        .bind(zone)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| match e.as_database_error().and_then(|e| e.code()) {
            Some(code) if code == "22023" => wrong("zone"),
            _ => db(e),
        })
}
async fn is_closed(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    day: Date,
) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM time_locks WHERE workspace_id=$1 AND archived_at IS NULL AND state<>'returned'
           AND (person_id IS NULL OR person_id=$2) AND $3<=until_day AND (from_day IS NULL OR $3>=from_day))",
    )
    .bind(workspace)
    .bind(person)
    .bind(day)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}
/// The person's own zone, as far as anybody said it.
pub(crate) async fn last_zone(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
) -> Result<String, ErrorCode> {
    let known: Option<String> = sqlx::query_scalar(
        "SELECT zone FROM time_entries WHERE workspace_id=$1 AND person_id=$2 AND NOT agent
         ORDER BY started_at DESC LIMIT 1",
    )
    .bind(workspace)
    .bind(person)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(known.unwrap_or_else(|| "UTC".into()))
}

/// What of an entry is somebody's decision. The rest follows from it.
const SAID: [&str; 11] = [
    "issue",
    "project",
    "note",
    "start",
    "end",
    "billable",
    "agent",
    "cut",
    "rate_cents",
    "currency",
    "archived",
];
/// One entry in the history and in every copy that may have it.
async fn told(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    before: Option<&TimeEntry>,
    after: &TimeEntry,
    undoable: bool,
) -> Result<(), ErrorCode> {
    let subject = object("time_entry", after.id);
    let old = before.map(json).transpose()?;
    let mut changes = diff(&subject, old.as_ref(), Some(&json(after)?));
    changes.retain(|c| SAID.contains(&c.field.as_str()));
    let audience = audience(tx, workspace, after).await?;
    frame.event(
        "time.save",
        vec![subject],
        changes,
        undoable,
        audience.clone(),
    );
    touch(frame, before, after, audience);
    Ok(())
}
/// Copies drop a removed entry, and nobody gets one that was gone before.
fn touch(frame: &mut Frame, before: Option<&TimeEntry>, after: &TimeEntry, audience: Audience) {
    if !after.archived {
        frame.upsert("time_entry", after.id, after.rev);
    } else if before.is_some_and(|b| !b.archived) {
        frame.remove("time_entry", after.id, after.rev, audience);
    }
}

/// End a timer because another one took over at this moment.
async fn cut(tx: &mut Tx<'_>, workspace: Id, id: Id, at: Time) -> Result<TimeEntry, ErrorCode> {
    sqlx::query(concat!(
        "UPDATE time_entries e SET ended_at=greatest(started_at,$3),cut=true,late=",
        closed!(),
        ",rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$2"
    ))
    .bind(workspace)
    .bind(id)
    .bind(at)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    stored(tx, workspace, &[id]).await?.pop().ok_or(Unavailable)
}
/// When the next timer of this person began.
async fn next_start(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    start: Time,
    id: Id,
) -> Result<Option<Time>, ErrorCode> {
    sqlx::query_scalar(
        "SELECT started_at FROM time_entries WHERE workspace_id=$1 AND person_id=$2 AND timer AND NOT agent
           AND archived_at IS NULL AND (started_at,id)>($3,$4) AND id<>$4 ORDER BY started_at,id LIMIT 1",
    )
    .bind(workspace)
    .bind(person)
    .bind(start)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}

/// `back` is the entry as it was, for whoever takes a change back: its price is the one of then.
async fn save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: TimeEdit,
    back: Option<&TimeEntry>,
) -> Result<TimeEntry, ErrorCode> {
    let workspace = viewer.workspace;
    let person = viewer.owner;
    let before = stored(tx, workspace, &[edit.id]).await?.pop();
    let old = before.as_ref();
    // Somebody else's time looks missing, whatever revision was expected.
    if old.is_some() && withheld(tx, viewer, "time_entry", edit.id).await? {
        return Err(NotFound);
    }
    if old.is_some_and(|o| o.person != person) {
        return Err(Forbidden);
    }
    let time = now(tx).await?;
    let stops = edit.end.flatten().filter(|_| {
        let only = TimeEdit {
            id: edit.id,
            expected: edit.expected,
            end: edit.end,
            issue: None,
            project: None,
            note: None,
            start: None,
            zone: None,
            billable: None,
            agent: None,
            archived: None,
        };
        edit == only
    });
    // What runs may end, whoever says so and whatever became of its day.
    let ends = stops.is_some() && old.is_some_and(|o| o.end.is_none() && !o.archived);
    // An agent adds, and it stops the timer of its person. Everything else is the word of a person,
    // above all what somebody pays for.
    if !viewer.human {
        let adds =
            old.is_none() && (edit.billable, edit.agent, edit.archived) == (None, None, None);
        if !adds && !(ends && old.is_some_and(|o| !o.agent)) {
            return Err(Forbidden);
        }
    }
    // A stop holds for the timer, whatever else was said about it in the meantime.
    // One that was over when it arrived has the revision its device expects, and is no less late.
    let late = stops.is_some()
        && old
            .is_some_and(|o| o.timer && (o.rev != edit.expected || o.cut && o.rev == Rev::from(1)));
    if !late || edit.expected == Rev::ZERO {
        guard(edit.expected, old.map(|o| o.rev))?;
    }
    if let (true, Some(old)) = (late, old) {
        if old.archived {
            return Err(InvalidTransition);
        }
        // Two devices stopped it. The earlier one was there when it happened.
        if old.end.is_some_and(|end| stops.is_some_and(|at| at >= end)) {
            return Ok(old.clone());
        }
    }

    let agent = edit.agent.unwrap_or(old.is_some_and(|o| o.agent));
    let taken = old.is_some_and(|o| o.agent) && !agent;
    if agent && !old.is_some_and(|o| o.agent) {
        // Only what an agent worked can be given back to it.
        let worked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM time_entries WHERE workspace_id=$1 AND id=$2 AND session_id IS NOT NULL)",
        )
        .bind(workspace)
        .bind(edit.id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if !worked {
            return Err(wrong("agent"));
        }
    }
    let issue = edit.issue.unwrap_or(old.and_then(|o| o.issue));
    // Its note may say what the issue is called, so it stays with an issue that this person cannot see.
    if let Some(left) = old.and_then(|o| o.issue).filter(|i| issue != Some(*i))
        && withheld(tx, viewer, "issue", left).await?
    {
        return Err(wrong("issue"));
    }
    let mut project = edit.project.unwrap_or(old.and_then(|o| o.project));
    if let Some(issue) = issue
        && (old.and_then(|o| o.issue) != Some(issue) || edit.project.is_some())
    {
        if !visible(tx, viewer, "issue", issue).await? {
            return Err(wrong("issue"));
        }
        let of: Option<Id> =
            sqlx::query_scalar("SELECT project_id FROM issues WHERE workspace_id=$1 AND id=$2")
                .bind(workspace)
                .bind(issue)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
        if edit.project.is_some() && project != of {
            return Err(wrong("project"));
        }
        project = of;
    }
    let worth = match project {
        Some(id) => {
            if edit.project.is_some()
                && crate::projects::projects(tx, workspace, &[id])
                    .await?
                    .is_empty()
            {
                return Err(wrong("project"));
            }
            worths(tx, workspace, &[id]).await?.pop()
        }
        None => None,
    };
    let moved = taken || old.is_none_or(|o| o.project != project);
    let usual = viewer.human && worth.as_ref().is_some_and(|w| w.billable);
    let billable = match (edit.billable, old) {
        (Some(said), _) => said,
        (None, Some(old)) if !moved => old.billable,
        _ => usual,
    } && !agent;
    // The price is the one of the moment in which it came to this project. No rate stays no rate.
    let (rate, currency) = match back.or(old.filter(|_| !moved)) {
        Some(e) => (e.rate_cents, e.currency.clone()),
        None => price(worth.as_ref()),
    };
    let note = match &edit.note {
        Some(note) => note.as_deref().map(str::trim).filter(|n| !n.is_empty()),
        None => old.and_then(|o| o.note.as_deref()),
    };
    let archived = edit.archived.unwrap_or(old.is_some_and(|o| o.archived));

    let held: Option<String> =
        sqlx::query_scalar("SELECT zone FROM time_entries WHERE workspace_id=$1 AND id=$2")
            .bind(workspace)
            .bind(edit.id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let zone = match edit.zone.or(held) {
        Some(zone) => zone,
        None => last_zone(tx, workspace, person).await?,
    };
    let mut start = edit.start.or(old.map(|o| o.start)).unwrap_or(time);
    let mut end = edit.end.unwrap_or(old.and_then(|o| o.end));
    if taken && end.is_none() {
        // The agent goes on, and what it does from now on is its own again.
        end = Some(time.max(start));
    }
    let timer = old.map_or(end.is_none(), |o| o.timer || end.is_none() && !agent);
    // Clocks differ by moments. More than that is no time that was: to move only this end of it would
    // take hours away or invent some.
    let ahead = time + chrono::Duration::seconds(AHEAD);
    if end.is_none() {
        if start > ahead {
            return Err(wrong("start"));
        }
        start = start.min(time);
    }
    if stops.is_some() && timer {
        if end.is_some_and(|end| end > ahead) {
            return Err(wrong("end"));
        }
        end = end.map(|end| end.min(time));
        // Both ends come from clocks that differ by moments, so a short one may seem to end first.
        let moments = |end: &Time| (start - *end).num_seconds() <= AHEAD;
        end = end.map(|end| if moments(&end) { end.max(start) } else { end });
    }
    // Timers of one person never overlap: each ends at the latest when the next one began. This is
    // the only place that says so, for whatever way the times came in.
    let mut ended_by_next = false;
    let reopened =
        old.is_some_and(|o| o.archived && !archived || o.agent || o.end.is_some() && end.is_none());
    let bound = timer && !agent && !archived;
    if bound
        && let Some(next) = next_start(tx, workspace, person, start, edit.id).await?
        && end.is_none_or(|end| end > next)
    {
        // Something else runs or ran since, so this one cannot go on.
        if reopened {
            return Err(InvalidTransition);
        }
        (end, ended_by_next) = (Some(next), true);
    }
    let day = day_in(tx, start, &zone).await?;
    if end.is_some_and(|end| end < start) {
        return Err(wrong("end"));
    }
    // An entry by hand may be for later today, and for no other day to come.
    if day > day_in(tx, time, &zone).await? {
        return Err(wrong("start"));
    }
    if let Some(end) = end.filter(|end| *end > time)
        && day_in(tx, end, &zone).await?
            > day_in(tx, time + chrono::Duration::days(1), &zone).await?
    {
        return Err(wrong("end"));
    }
    // A settled day takes nothing in and gives nothing away. What still ran there may end.
    let mut closed = is_closed(tx, workspace, person, day).await?;
    if let Some(old) = old {
        closed |= is_closed(tx, workspace, person, old.day).await?;
    }
    if closed && !ends {
        return Err(InvalidTransition);
    }

    // The one before ends first, or there would be two for a moment.
    let mut others = vec![];
    if bound {
        let open: Vec<Id> = sqlx::query_scalar(
            "SELECT id FROM time_entries WHERE workspace_id=$1 AND person_id=$2 AND timer AND NOT agent AND archived_at IS NULL
               AND (started_at,id)<($3,$4) AND id<>$4 AND (ended_at IS NULL OR ended_at>$3) ORDER BY started_at,id",
        )
        .bind(workspace)
        .bind(person)
        .bind(start)
        .bind(edit.id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for other in stored(tx, workspace, &open).await? {
            // To let an old one go on is no reason to stop what runs now. What is settled stays, and
            // an agent shortens nothing that a person finished.
            if reopened || other.locked || other.end.is_some() && !viewer.human {
                return Err(InvalidTransition);
            }
            let ended = cut(tx, workspace, other.id, start).await?;
            others.push((other, ended));
        }
    }
    let was_cut = back
        .or(old)
        .is_some_and(|o| o.cut && end.is_some() && end == o.end);
    sqlx::query(
        "INSERT INTO time_entries(workspace_id,id,person_id,author_id,agent,project_id,issue_id,note,started_at,ended_at,zone,day,
           timer,cut,late,billable,rate_cents,currency,archived_at,session_id)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,CASE WHEN $19 THEN now() END,
           (SELECT session_id FROM time_entries WHERE workspace_id=$1 AND id=$2))
         ON CONFLICT(workspace_id,id) DO UPDATE SET agent=excluded.agent,project_id=excluded.project_id,issue_id=excluded.issue_id,
           note=excluded.note,started_at=excluded.started_at,ended_at=excluded.ended_at,zone=excluded.zone,day=excluded.day,
           timer=excluded.timer,cut=excluded.cut,late=excluded.late,billable=excluded.billable,rate_cents=excluded.rate_cents,
           currency=excluded.currency,
           archived_at=CASE WHEN $19 THEN COALESCE(time_entries.archived_at,now()) END,rev=time_entries.rev+1,updated_at=now()",
    )
    .bind(workspace)
    .bind(edit.id)
    .bind(person)
    .bind(viewer.actor)
    .bind(agent)
    .bind(project)
    .bind(issue)
    .bind(note)
    .bind(start)
    .bind(end)
    .bind(&zone)
    .bind(day)
    .bind(timer)
    .bind(ended_by_next || was_cut)
    .bind(closed)
    .bind(billable)
    .bind(rate.map(|r| r as i32))
    .bind(currency)
    .bind(archived)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let saved = stored(tx, workspace, &[edit.id]).await?.pop();
    let saved = saved.ok_or(Unavailable)?;
    let mut frame = Frame::default();
    told(tx, workspace, &mut frame, old, &saved, back.is_none()).await?;
    // What gave way to it goes back with it, and never alone.
    for (was, is) in &others {
        told(tx, workspace, &mut frame, Some(was), is, false).await?;
    }
    frame.stage(tx, call.auth).await?;
    Ok(saved)
}
/// What an hour of this project costs now, and of which currency.
fn price(worth: Option<&TimeProject>) -> (Option<u32>, Option<String>) {
    let priced = worth.and_then(|w| Some((w.rate_cents?, w.currency.clone())));
    priced.unzip()
}

async fn save_worth(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: TimeProjectEdit,
) -> Result<TimeProject, ErrorCode> {
    let workspace = viewer.workspace;
    if !viewer.admin {
        return Err(Forbidden);
    }
    if crate::projects::projects(tx, workspace, &[edit.id])
        .await?
        .is_empty()
    {
        return Err(NotFound);
    }
    let before = worths(tx, workspace, &[edit.id]).await?.pop();
    let old = before.as_ref();
    guard(edit.expected, old.map(|w| w.rev))?;
    let row = sqlx::query(
        "INSERT INTO time_projects(workspace_id,id,billable,rate_cents,currency,budget_minutes) VALUES($1,$2,$3,$4,$5,$6)
         ON CONFLICT(workspace_id,id) DO UPDATE SET billable=excluded.billable,rate_cents=excluded.rate_cents,
           currency=excluded.currency,budget_minutes=excluded.budget_minutes,rev=time_projects.rev+1,updated_at=now() RETURNING *",
    )
    .bind(workspace)
    .bind(edit.id)
    .bind(edit.billable.or(old.map(|w| w.billable)).unwrap_or(false))
    .bind(edit.rate_cents.unwrap_or(old.and_then(|w| w.rate_cents)).map(|n| n as i32))
    .bind(edit.currency.or(old.map(|w| w.currency.clone())).unwrap_or_else(|| "EUR".into()))
    .bind(edit.budget_minutes.unwrap_or(old.and_then(|w| w.budget_minutes)).map(|n| n as i32))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let saved = worth(&row)?;
    let subject = object("time_project", saved.id);
    let was = old.map(json).transpose()?;
    let changes = diff(&subject, was.as_ref(), Some(&json(&saved)?));
    let mut frame = Frame::default();
    // The history of it holds the rate.
    let admins = Audience::actors(admins(tx, workspace).await?);
    frame.event("time.save", vec![subject], changes, old.is_some(), admins);
    frame.upsert("time_project", saved.id, saved.rev);
    frame.stage(tx, call.auth).await?;
    Ok(saved)
}

/// Days close and open here. A person hands in a week of their own and may take it back while it
/// waits. An admin settles days, and gives back a week that was handed in or settled.
async fn save_lock(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: TimeLockEdit,
) -> Result<TimeLock, ErrorCode> {
    use LockState::*;
    let workspace = viewer.workspace;
    if !viewer.human {
        return Err(Forbidden);
    }
    let own = edit.person == Some(viewer.owner);
    let state = edit.state.unwrap_or(Settled);
    let archived = edit.archived == Some(true);
    let before = locks(tx, workspace, &[edit.id]).await?.pop();
    let old = before.as_ref();
    if let Some(old) = old {
        // Somebody else's week looks missing.
        if !viewer.admin && old.person.is_some_and(|p| p != viewer.owner) {
            return Err(NotFound);
        }
        // Who decides about a week decides about the one they looked at. Another try has another id,
        // so nobody settles hours that changed in the meantime.
        if old.archived || (old.person, old.from, old.until) != (edit.person, edit.from, edit.until)
        {
            return Err(InvalidTransition);
        }
    }
    match (old.map(|o| o.state), state) {
        // Also an admin hands in nobody else's week.
        (None, HandedIn) if own && !archived => {
            hand_in(tx, workspace, viewer.owner, &edit).await?;
        }
        (Some(HandedIn), HandedIn) if own && archived => {}
        (_, HandedIn) => return Err(if own { InvalidTransition } else { Forbidden }),
        _ if !viewer.admin => return Err(Forbidden),
        (None | Some(HandedIn | Settled), Settled) => {}
        (Some(HandedIn | Settled), Returned) if !archived => {}
        _ => return Err(InvalidTransition),
    }
    if let Some(person) = edit.person
        && old.is_none()
        && accountable(tx, workspace, person).await.ok() != Some(person)
    {
        return Err(wrong("person"));
    }
    // The next word about a week that came back takes its place.
    let past: Vec<Id> = sqlx::query_scalar(
        "UPDATE time_locks SET archived_at=now(),rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND person_id=$2 AND from_day=$3
           AND until_day=$4 AND state='returned' AND archived_at IS NULL AND id<>$5 RETURNING id",
    )
    .bind(workspace)
    .bind(edit.person)
    .bind(edit.from)
    .bind(edit.until)
    .bind(edit.id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let row = sqlx::query(
        "INSERT INTO time_locks(workspace_id,id,person_id,from_day,until_day,archived_at,state,note)
         VALUES($1,$2,$3,$4,$5,CASE WHEN $6 THEN now() END,$7,$8)
         ON CONFLICT(workspace_id,id) DO UPDATE SET archived_at=excluded.archived_at,state=excluded.state,note=excluded.note,
           rev=time_locks.rev+1,updated_at=now() RETURNING *",
    )
    .bind(workspace)
    .bind(edit.id)
    .bind(edit.person)
    .bind(edit.from)
    .bind(edit.until)
    .bind(archived)
    .bind(match state {
        HandedIn => "handed_in",
        Settled => "settled",
        Returned => "returned",
    })
    .bind(edit.note.as_deref().map(str::trim).filter(|n| !n.is_empty()))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let saved = lock(&row)?;
    let mut frame = Frame::default();
    let subject = object("time_lock", saved.id);
    let was = old.map(json).transpose()?;
    let changes = diff(&subject, was.as_ref(), Some(&json(&saved)?));
    let audience = lock_audience(tx, workspace, saved.person).await?;
    frame.event("time.save", vec![subject], changes, false, audience.clone());
    for past in locks(tx, workspace, &past).await? {
        frame.remove("time_lock", past.id, past.rev, audience.clone());
    }
    if saved.archived {
        frame.remove("time_lock", saved.id, saved.rev, audience);
    } else {
        frame.upsert("time_lock", saved.id, saved.rev);
    }
    if archived || state == Returned {
        // Whoever settles these days again has seen what came late.
        sqlx::query(concat!(
            "UPDATE time_entries e SET late=false WHERE workspace_id=$1 AND late AND NOT ",
            closed!()
        ))
        .bind(workspace)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    // The entries of these days say something else now, although nobody wrote them.
    if let (Some(person), Some(from)) = (saved.person, saved.from) {
        // What an import may take back is the same as before.
        let touched: Vec<(Id, i64)> = sqlx::query_as(
            "WITH e AS (UPDATE time_entries SET rev=rev+1,updated_at=now()
               WHERE workspace_id=$1 AND person_id=$2 AND day BETWEEN $3 AND $4 AND archived_at IS NULL RETURNING id,rev),
             i AS (UPDATE time_imports SET rev=e.rev FROM e WHERE workspace_id=$1 AND entry_id=e.id AND time_imports.rev=e.rev-1)
             SELECT id,rev FROM e ORDER BY id",
        )
        .bind(workspace)
        .bind(person)
        .bind(from)
        .bind(saved.until)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for (id, rev) in touched {
            frame.upsert("time_entry", id, Rev::new(rev)?);
        }
        frame.stage(tx, call.auth).await?;
    } else {
        frame.stage(tx, call.auth).await?;
        bump_epoch(tx, workspace).await?;
    }
    Ok(saved)
}
/// What has to be true for a week that somebody says is done.
async fn hand_in(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    edit: &TimeLockEdit,
) -> Result<(), ErrorCode> {
    let from = edit.from.ok_or(InvalidInput)?;
    let time = now(tx).await?;
    let zone = last_zone(tx, workspace, person).await?;
    if from > day_in(tx, time, &zone).await? {
        return Err(wrong("from"));
    }
    let (runs, taken): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT FROM time_entries WHERE workspace_id=$1 AND person_id=$2 AND day BETWEEN $3 AND $4
             AND ended_at IS NULL AND NOT agent AND archived_at IS NULL),
           EXISTS(SELECT FROM time_locks WHERE workspace_id=$1 AND person_id=$2 AND from_day<=$3 AND until_day>=$4
             AND state<>'returned' AND archived_at IS NULL)",
    )
    .bind(workspace)
    .bind(person)
    .bind(from)
    .bind(edit.until)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if runs || taken {
        return Err(InvalidTransition);
    }
    Ok(())
}

// ---- Other programs ----

async fn bring(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    import: TimeImport,
) -> Result<TimeImported, ErrorCode> {
    if !viewer.human {
        return Err(Forbidden);
    }
    // A preview does the same work and takes it back, so it cannot count anything else.
    let mut step = sqlx::Connection::begin(&mut **tx).await.map_err(db)?;
    let mut frame = Frame::default();
    let only = Audience::actors([viewer.actor]);
    let event = frame.event("time.save", vec![], vec![], true, only);
    let done = write_rows(&mut step, viewer, &import, event, &mut frame).await?;
    if import.dry_run {
        step.rollback().await.map_err(db)?;
        return Ok(done);
    }
    step.commit().await.map_err(db)?;
    if done.created + done.updated > 0 {
        frame.stage(tx, call.auth).await?;
    }
    Ok(done)
}
/// The names one row goes by. A table without IDs names a line by what it says.
fn names(external_ref: &str) -> (&'static str, &'static str, bool) {
    match external_ref.starts_with("clockify-csv:") {
        true => ("table_ref", "table_print", true),
        false => ("external_ref", "print", false),
    }
}
/// When it was that a clock there showed these times. An hour that comes twice is the one that takes as
/// long as the other program says. If both do, only an entry that is here already can say which. None,
/// if nothing does.
async fn shown(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    row: &TimeRow,
    zone: &str,
    met: &[Id],
) -> Result<Option<(Time, Time)>, ErrorCode> {
    let mut both = vec![];
    for at in [row.start, row.end] {
        // One hour before and after shows the same where the clocks go back.
        let all: Vec<Time> = sqlx::query_scalar(
            "SELECT t.at FROM (SELECT ($1 AT TIME ZONE 'UTC') AT TIME ZONE $2 AS at) one,
               LATERAL (VALUES(one.at-interval '1 hour'),(one.at),(one.at+interval '1 hour')) t(at)
             WHERE t.at=one.at OR t.at AT TIME ZONE $2=$1 AT TIME ZONE 'UTC' ORDER BY 1",
        )
        .bind(at)
        .bind(zone)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        both.push(all);
    }
    let [starts, ends] = &both[..] else {
        return Err(Unavailable);
    };
    if let ([start], [end]) = (&starts[..], &ends[..]) {
        return Ok((start <= end).then_some((*start, *end)));
    }
    let pairs = starts.iter().flat_map(|a| ends.iter().map(|b| (*a, *b)));
    let fits: Vec<(Time, Time)> = pairs
        .filter(|(a, b)| Some((*b - *a).num_seconds()) == row.seconds.map(i64::from))
        .collect();
    if fits.len() < 2 {
        return Ok(fits.first().copied());
    }
    let (starts, ends): (Vec<Time>, Vec<Time>) = fits.into_iter().unzip();
    sqlx::query_as(
        "SELECT started_at,ended_at FROM time_entries WHERE workspace_id=$1 AND person_id=$2
           AND (started_at,ended_at) IN (SELECT * FROM unnest($3::timestamptz[],$4::timestamptz[]))
           AND (table_ref=$5 OR table_ref IS NULL AND external_ref ~ '^clockify:') AND id<>ALL($6)
         ORDER BY table_ref IS NULL,started_at LIMIT 1",
    )
    .bind(workspace)
    .bind(person)
    .bind(starts)
    .bind(ends)
    .bind(&row.external_ref)
    .bind(met)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}
async fn write_rows(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    import: &TimeImport,
    event: Id,
    frame: &mut Frame,
) -> Result<TimeImported, ErrorCode> {
    let workspace = viewer.workspace;
    let mut done = TimeImported {
        created: 0,
        updated: 0,
        unchanged: 0,
        locked: 0,
        unclear: 0,
    };
    let time = now(tx).await?;
    // Two equal lines are two entries, so one entry answers to one line.
    let mut met: std::collections::HashSet<Id> = std::collections::HashSet::new();
    for row in &import.rows {
        let person = row.person.unwrap_or(viewer.owner);
        if person != viewer.owner && !viewer.admin {
            return Err(Forbidden);
        }
        let zone = row.zone.as_ref().unwrap_or(&import.zone);
        day_in(tx, time, zone).await?;
        let span = match import.clock {
            Some(true) => {
                let met: Vec<Id> = met.iter().copied().collect();
                shown(tx, workspace, person, row, zone, &met).await?
            }
            _ => Some((row.start, row.end)),
        };
        let Some((start, end)) = span else {
            done.unclear += 1;
            continue;
        };
        let print =
            Sha256::digest(serde_json::to_vec(&(row, start, end)).map_err(|_| Unavailable)?);
        let print: String = print.iter().map(|b| format!("{b:02x}")).collect();
        let (name, said, table) = names(&row.external_ref);
        // The table that Clockify exports has no IDs. The same hours read with a key are the same
        // entry, and it keeps both names. An ID that is known is never another entry.
        let other = if table {
            "external_ref ~ '^clockify:'"
        } else {
            "external_ref IS NULL AND table_ref IS NOT NULL AND $2 ~ '^clockify:'"
        };
        let known: Option<(Id, Id, Option<String>)> = sqlx::query_as(&format!(
            "SELECT id,person_id,CASE WHEN {name}=$2 THEN {said} END FROM time_entries WHERE workspace_id=$1 AND ({name}=$2
               OR person_id=$3 AND started_at=$4 AND ended_at=$5 AND id<>ALL($6) AND {other})
             ORDER BY {name} IS NOT DISTINCT FROM $2 DESC,table_ref IS NOT NULL,id LIMIT 1"
        ))
        .bind(workspace)
        .bind(&row.external_ref)
        .bind(person)
        .bind(start)
        .bind(end)
        .bind(met.iter().copied().collect::<Vec<_>>())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if let Some((id, of, was)) = &known {
            // The name of the row belongs to somebody else's time. That is nobody's business here.
            if *of != viewer.owner && !viewer.admin {
                return Err(wrong("external_ref"));
            }
            met.insert(*id);
            if was.as_ref() == Some(&print) {
                done.unchanged += 1;
                continue;
            }
        }
        let before = match &known {
            Some((id, ..)) => stored(tx, workspace, &[*id]).await?.pop(),
            None => None,
        };
        if accountable(tx, workspace, person).await.ok() != Some(person) {
            return Err(wrong("person"));
        }
        let mut project = row.project;
        if let Some(issue) = row.issue {
            if !visible(tx, viewer, "issue", issue).await? {
                return Err(wrong("issue"));
            }
            project =
                sqlx::query_scalar("SELECT project_id FROM issues WHERE workspace_id=$1 AND id=$2")
                    .bind(workspace)
                    .bind(issue)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(db)?;
        } else if let Some(project) = project
            && crate::projects::projects(tx, workspace, &[project])
                .await?
                .is_empty()
        {
            return Err(wrong("project"));
        }
        let day = day_in(tx, start, zone).await?;
        let mut closed = is_closed(tx, workspace, person, day).await?;
        if let Some(b) = &before {
            closed |= is_closed(tx, workspace, b.person, b.day).await?;
        }
        if closed {
            done.locked += 1;
            continue;
        }
        match before {
            Some(_) => done.updated += 1,
            None => done.created += 1,
        }
        // What the other program says. Then what it had here, and only a new one asks the project.
        let (rate, currency) = match (&before, project) {
            _ if viewer.admin && row.rate_cents.is_some() => (row.rate_cents, row.currency.clone()),
            (Some(b), project) if b.project == project => (b.rate_cents, b.currency.clone()),
            (_, Some(project)) => price(worths(tx, workspace, &[project]).await?.first()),
            _ => (None, None),
        };
        let note = row.note.as_deref().map(str::trim);
        let id = known.map_or_else(uuid::Uuid::now_v7, |k| k.0);
        sqlx::query(
            "INSERT INTO time_imports(workspace_id,event_id,entry_id,rev,was)
             SELECT $1,$2,$3,coalesce(e.rev,0)+1,to_jsonb(e) FROM (SELECT) one
             LEFT JOIN time_entries e ON e.workspace_id=$1 AND e.id=$3",
        )
        .bind(workspace)
        .bind(event)
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        // One that somebody removed here stays removed.
        sqlx::query(&format!(
            "INSERT INTO time_entries(workspace_id,id,person_id,author_id,project_id,issue_id,note,started_at,ended_at,zone,day,
               billable,rate_cents,currency,{name},{said})
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
             ON CONFLICT(workspace_id,id) DO UPDATE SET person_id=excluded.person_id,project_id=excluded.project_id,
               issue_id=excluded.issue_id,note=excluded.note,started_at=excluded.started_at,ended_at=excluded.ended_at,
               zone=excluded.zone,day=excluded.day,billable=excluded.billable,rate_cents=excluded.rate_cents,
               currency=excluded.currency,{name}=excluded.{name},{said}=excluded.{said},
               rev=time_entries.rev+1,updated_at=now()"
        ))
        .bind(workspace)
        .bind(id)
        .bind(person)
        .bind(viewer.actor)
        .bind(project)
        .bind(row.issue)
        .bind(note.filter(|n| !n.is_empty()))
        .bind(start)
        .bind(end)
        .bind(zone)
        .bind(day)
        .bind(row.billable)
        .bind(rate.map(|r| r as i32))
        .bind(currency)
        .bind(&row.external_ref)
        .bind(&print)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        met.insert(id);
        let saved = stored(tx, workspace, &[id]).await?.pop();
        pass(
            tx,
            workspace,
            frame,
            before.as_ref(),
            &saved.ok_or(Unavailable)?,
        )
        .await?;
    }
    Ok(done)
}
/// Tells the copies. When it goes to another person every copy loads again, also one that is half
/// way through, because it may still hold the row of whoever had it.
async fn pass(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    before: Option<&TimeEntry>,
    after: &TimeEntry,
) -> Result<(), ErrorCode> {
    if before.is_some_and(|b| b.person != after.person) {
        bump_epoch(tx, workspace).await?;
    }
    let audience = audience(tx, workspace, after).await?;
    touch(frame, before, after, audience);
    Ok(())
}
/// Everything one import wrote goes back at once, or nothing does: what it brought is gone, as if it
/// had never been there, and what it changed is as before.
async fn undo_import(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    event: Id,
) -> Result<(), ErrorCode> {
    let workspace = viewer.workspace;
    if !viewer.human {
        return Err(Forbidden);
    }
    let rows: Vec<(Id, i64, Option<Id>, bool)> = sqlx::query_as(
        "SELECT entry_id,rev,(was->>'person_id')::uuid,was IS NULL FROM time_imports WHERE workspace_id=$1 AND event_id=$2 ORDER BY id",
    )
    .bind(workspace)
    .bind(event)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if rows.is_empty() {
        return Err(InvalidTransition);
    }
    let mut frame = Frame::default();
    let only = Audience::actors([viewer.actor]);
    frame.event("time.save", vec![], vec![], false, only);
    for (id, rev, was, new) in rows {
        let now = stored(tx, workspace, &[id]).await?.pop();
        let now = now.filter(|n| n.rev.get() == rev).ok_or(StaleRevision)?;
        // Whoever brought it may have been an admin then. What counts is today.
        let own = |person: Id| person == viewer.owner;
        if !viewer.admin && !(own(now.person) && was.is_none_or(own)) {
            return Err(Forbidden);
        }
        if is_closed(tx, workspace, now.person, now.day).await? {
            return Err(InvalidTransition);
        }
        if new {
            sqlx::query("DELETE FROM time_entries WHERE workspace_id=$1 AND id=$2")
                .bind(workspace)
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
            let audience = audience(tx, workspace, &now).await?;
            frame.remove("time_entry", id, now.rev, audience);
            continue;
        }
        sqlx::query(
            "UPDATE time_entries e SET person_id=w.person_id,project_id=w.project_id,issue_id=w.issue_id,note=w.note,
               started_at=w.started_at,ended_at=w.ended_at,zone=w.zone,day=w.day,billable=w.billable,rate_cents=w.rate_cents,
               currency=w.currency,external_ref=w.external_ref,print=w.print,table_ref=w.table_ref,table_print=w.table_print,
               rev=e.rev+1,updated_at=now()
             FROM time_imports i,jsonb_populate_record(NULL::time_entries,i.was) w
             WHERE i.workspace_id=$1 AND i.event_id=$2 AND i.entry_id=$3 AND e.workspace_id=$1 AND e.id=$3",
        )
        .bind(workspace)
        .bind(event)
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let was = stored(tx, workspace, &[id]).await?.pop();
        let was = was.ok_or(Unavailable)?;
        if is_closed(tx, workspace, was.person, was.day).await? {
            return Err(InvalidTransition);
        }
        // The import before this one finds its own work again.
        sqlx::query(
            "UPDATE time_imports SET rev=$4 WHERE workspace_id=$1 AND entry_id=$2 AND event_id<>$3 AND rev=$5",
        )
        .bind(workspace)
        .bind(id)
        .bind(event)
        .bind(was.rev.get())
        .bind(rev - 1)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        pass(tx, workspace, &mut frame, Some(&now), &was).await?;
    }
    frame.stage(tx, call.auth).await
}

// ---- The work of agents ----

/// Note what a session works on. Every beat comes through here, so the usual one only looks.
pub(crate) async fn beat(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    session: Id,
    working: bool,
    named: Option<Id>,
    seen: Option<Time>,
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    if viewer.human {
        return Ok(());
    }
    let workspace = viewer.workspace;
    let open: Option<(Id, Id)> = sqlx::query_as(
        "SELECT id,issue_id FROM time_entries WHERE workspace_id=$1 AND session_id=$2 AND agent AND ended_at IS NULL AND archived_at IS NULL",
    )
    .bind(workspace)
    .bind(session)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    // Today's programs do not name the issue. Then it is the one the agent has in progress, first the
    // one it is at already, and never one that another of its sessions works on.
    let issue: Option<Id> = match named {
        _ if !working => None,
        // Work that was accepted, or given away by this agent, is over, whatever the session still says.
        Some(issue) => sqlx::query_scalar(
            "SELECT i.id FROM issues i WHERE i.workspace_id=$1 AND i.id=$2 AND i.status NOT IN ('done','canceled') AND i.archived_at IS NULL
               AND (i.assignee_id IS NOT DISTINCT FROM $3 OR NOT EXISTS(
                 SELECT FROM audit_events a,jsonb_array_elements(a.safe_changes) c WHERE a.workspace_id=$1 AND a.subjects[1]='issue:'||$2::text
                   AND c->>'field'='assignee' AND c->>'before'=$3::text))",
        )
        .bind(workspace)
        .bind(issue)
        .bind(viewer.actor)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?,
        None => sqlx::query_scalar(
            "SELECT i.id FROM issues i WHERE i.workspace_id=$1 AND i.assignee_id=$2 AND i.status='in_progress' AND i.archived_at IS NULL
               AND NOT EXISTS(SELECT FROM time_entries e JOIN agent_sessions s ON s.workspace_id=$1 AND s.id=e.session_id
                 WHERE e.workspace_id=$1 AND e.issue_id=i.id AND e.agent AND e.ended_at IS NULL AND e.archived_at IS NULL
                   AND e.author_id=$2 AND e.session_id<>$3)
             ORDER BY i.id=$4 DESC NULLS LAST,i.updated_at DESC,i.id LIMIT 1",
        )
        .bind(workspace)
        .bind(viewer.actor)
        .bind(session)
        .bind(open.map(|o| o.1))
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?,
    };
    if open.map(|o| o.1) == issue && (open.is_none() || seen.is_none()) {
        return Ok(());
    }
    let time = now(tx).await?;
    if let Some((id, _)) = open {
        // After a silence nobody knows what it did, so its last word is the end.
        close(tx, workspace, id, seen.unwrap_or(time), frame).await?;
    }
    let Some(issue) = issue else { return Ok(()) };
    let known: Option<(Id,)> = sqlx::query_as(concat!(
        "UPDATE time_entries e SET ended_at=NULL,rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND archived_at IS NULL AND agent
           AND id=(SELECT id FROM time_entries WHERE workspace_id=$1 AND session_id=$2 ORDER BY started_at DESC LIMIT 1)
           AND issue_id=$3 AND ended_at>$4 AND NOT ",
        closed!(),
        " RETURNING id"
    ))
    .bind(workspace)
    .bind(session)
    .bind(issue)
    .bind(time - chrono::Duration::minutes(PAUSE))
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let id = match known {
        Some((id,)) => id,
        None => {
            let zone = last_zone(tx, workspace, viewer.owner).await?;
            let day = day_in(tx, time, &zone).await?;
            // On a closed day it is late as soon as it ends, and stands beside every sum.
            sqlx::query_scalar(
                "INSERT INTO time_entries(workspace_id,id,person_id,author_id,agent,session_id,project_id,issue_id,started_at,zone,day)
                 SELECT $1,$2,$3,$4,true,$5,project_id,id,$7,$8,$9 FROM issues WHERE workspace_id=$1 AND id=$6 RETURNING id",
            )
            .bind(workspace)
            .bind(uuid::Uuid::now_v7())
            .bind(viewer.owner)
            .bind(viewer.actor)
            .bind(session)
            .bind(issue)
            .bind(time)
            .bind(zone)
            .bind(day)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?
        }
    };
    let entry = stored(tx, workspace, &[id]).await?.pop();
    let entry = entry.ok_or(Unavailable)?;
    frame.upsert("time_entry", entry.id, entry.rev);
    Ok(())
}
async fn close(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Id,
    at: Time,
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    let rev: i64 = sqlx::query_scalar(concat!(
        "UPDATE time_entries e SET ended_at=greatest(started_at,$3),late=",
        closed!(),
        ",rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$2 RETURNING rev"
    ))
    .bind(workspace)
    .bind(id)
    .bind(at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    frame.upsert("time_entry", id, Rev::new(rev)?);
    Ok(())
}
/// The issue was given to somebody else or is over. The agent that had it stops here, or with its last
/// word if it had fallen silent, and does not wait for its next beat.
pub(crate) async fn let_go(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    issue: Id,
    had: Option<Id>,
) -> Result<(), ErrorCode> {
    let open: Vec<(Id, Time)> = sqlx::query_as(
        "SELECT e.id,CASE WHEN s.last_seen<=clock_timestamp()-make_interval(mins=>$4) THEN s.last_seen ELSE clock_timestamp() END
         FROM time_entries e JOIN agent_sessions s ON s.workspace_id=$1 AND s.id=e.session_id
         WHERE e.workspace_id=$1 AND e.issue_id=$2 AND e.agent AND e.ended_at IS NULL AND e.archived_at IS NULL
           AND ($3::uuid IS NULL OR e.author_id=$3) ORDER BY e.id",
    )
    .bind(viewer.workspace)
    .bind(issue)
    .bind(had)
    .bind(PAUSE as i32)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut frame = Frame::default();
    for (id, at) in open {
        close(tx, viewer.workspace, id, at, &mut frame).await?;
    }
    let origin = crate::sync::Origin {
        workspace: viewer.workspace,
        actor: viewer.actor,
        connection: Some(viewer.connection),
    };
    frame.stage_any(tx, origin).await
}
/// Agents that fell silent worked until their last word.
pub(crate) async fn sweep(tx: &mut Tx<'_>, workspace: Id, time: Time) -> Result<u32, ErrorCode> {
    let silent: Vec<(Id, Time, Id)> = sqlx::query_as(concat!(
        "SELECT e.id,s.last_seen,",
        human_of!("e.workspace_id", "e.author_id"),
        " FROM time_entries e JOIN agent_sessions s ON s.workspace_id=e.workspace_id AND s.id=e.session_id
          WHERE e.workspace_id=$1 AND e.agent AND e.ended_at IS NULL AND e.archived_at IS NULL AND s.last_seen<=$2 ORDER BY e.id"
    ))
    .bind(workspace)
    .bind(time - chrono::Duration::minutes(PAUSE))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let found = silent.len();
    for (id, at, actor) in silent {
        let mut frame = Frame::default();
        close(tx, workspace, id, at, &mut frame).await?;
        let origin = crate::sync::Origin {
            workspace,
            actor,
            connection: None,
        };
        frame.stage(tx, origin).await?;
    }
    found.try_into().map_err(|_| Unavailable)
}

/// Takes back one save. The entry gets everything it had, its price as well. If the save ended the
/// timer before it, that one goes on where it was: both or nothing.
pub(crate) async fn undo(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    event: &Event,
) -> Result<(), ErrorCode> {
    let Some(Change {
        subject: Ref::Object { id, .. },
        ..
    }) = event.changes.first()
    else {
        return undo_import(tx, call, viewer, event.id).await;
    };
    let mut steps = vec![(*id, event.changes.clone())];
    // One save is one commit, so whatever gave way to it stands beside it.
    let cuts: Vec<sqlx::types::Json<Vec<Change>>> = sqlx::query_scalar(
        "SELECT safe_changes FROM audit_events WHERE workspace_id=$1 AND sync_seq=$2 AND id<>$3 AND op='time.save'
           AND NOT undoable AND jsonb_array_length(safe_changes)>0 ORDER BY id",
    )
    .bind(viewer.workspace)
    .bind(event.seq.get())
    .bind(event.id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for sqlx::types::Json(changes) in cuts {
        if let Some(Change {
            subject: Ref::Object { id, .. },
            ..
        }) = changes.first()
        {
            steps.push((*id, changes));
        }
    }
    for (id, changes) in steps {
        let now = stored(tx, viewer.workspace, &[id]).await?.pop();
        let now = now.ok_or(StaleRevision)?;
        let before = crate::audit::reverted(json(&now)?, &changes)?;
        let mut patch = serde_json::json!({"id":id,"expected":now.rev});
        let was: TimeEntry;
        if changes
            .iter()
            .any(|c| c.field == "start" && c.before.is_none())
        {
            // There was none before, so it goes as it is.
            patch["archived"] = true.into();
            was = now;
        } else {
            was = crate::access::unjson(before)?;
            for change in &changes {
                if !matches!(change.field.as_str(), "cut" | "rate_cents" | "currency") {
                    patch[&change.field] = change.before.clone().unwrap_or_default();
                }
            }
        }
        let edit = crate::access::unjson(patch)?;
        save(tx, call, viewer, edit, Some(&was)).await?;
        // Only the first one is the inverse of the event. What follows are saves of their own.
        sqlx::query("SELECT set_config('zack.undo','',true)")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
    }
    Ok(())
}
/// Somebody who is no longer here works on nothing. Their agents neither.
pub async fn leave(tx: &mut Tx<'_>, workspace: Id, person: Id) -> Result<(), ErrorCode> {
    let open: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM time_entries WHERE workspace_id=$1 AND person_id=$2 AND ended_at IS NULL AND archived_at IS NULL ORDER BY id",
    )
    .bind(workspace)
    .bind(person)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let time = now(tx).await?;
    for id in open {
        // Every copy loads anew after this, so nothing has to be staged.
        close(tx, workspace, id, time, &mut Frame::default()).await?;
    }
    Ok(())
}
