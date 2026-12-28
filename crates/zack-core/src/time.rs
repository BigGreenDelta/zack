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

/// The columns of an entry `e`, with what follows from them.
const COLUMNS: &str = "e.*,(extract(epoch FROM (e.started_at AT TIME ZONE e.zone)-(e.started_at AT TIME ZONE 'UTC'))/60)::int AS start_offset,
    (extract(epoch FROM (e.ended_at AT TIME ZONE e.zone)-(e.ended_at AT TIME ZONE 'UTC'))/60)::int AS end_offset,
    e.ended_at IS NOT NULL AND EXISTS(SELECT FROM time_locks _l WHERE _l.workspace_id=e.workspace_id AND _l.archived_at IS NULL
        AND (_l.person_id IS NULL OR _l.person_id=e.person_id) AND e.day<=_l.until_day AND (_l.from_day IS NULL OR e.day>=_l.from_day)) AS locked";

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
        billable: row.get("billable"),
        rate_cents: cents(row, "rate_cents")?,
        locked: row.get("locked"),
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
fn lock(row: &PgRow) -> TimeLock {
    TimeLock {
        id: row.get("id"),
        person: row.get("person_id"),
        from: row.get("from_day"),
        until: row.get("until_day"),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    }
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
        entry.rate_cents = None;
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
    if matches!(field, "rate_cents" | "budget_minutes") {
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
         SELECT s.person_id,s.project_id,s.agent,round(sum(seconds))::bigint AS seconds,
           coalesce(round(sum(seconds) FILTER (WHERE s.billable)),0)::bigint AS billable_seconds,
           round(sum(round(seconds*coalesce(s.rate_cents,p.rate_cents)/3600)) FILTER (WHERE s.billable))::bigint AS cents,coalesce(p.currency,'EUR') AS currency
         FROM spent s LEFT JOIN time_projects p ON p.workspace_id=$1 AND p.id=s.project_id
         GROUP BY s.person_id,s.project_id,s.agent,p.currency ORDER BY 4 DESC,1,2"
    ))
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
                seconds: short(row.get("seconds"))?,
                billable_seconds: short(row.get("billable_seconds"))?,
                currency: cents.map(|_| row.get("currency")),
                cents,
            })
        })
        .collect::<Result<_, ErrorCode>>()?;
    let locks = sqlx::query(
        "SELECT * FROM time_locks WHERE workspace_id=$1 AND archived_at IS NULL AND ($3 OR person_id IS NULL OR person_id=$2)
         ORDER BY until_day,id",
    )
    .bind(viewer.workspace)
    .bind(viewer.owner)
    .bind(viewer.admin)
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
        locks: locks.iter().map(lock).collect(),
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
        let mut entry = save(tx, call, &viewer, edit).await?;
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
async fn day_in(tx: &mut Tx<'_>, at: Time, zone: &str) -> Result<Date, ErrorCode> {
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
async fn settled(tx: &mut Tx<'_>, workspace: Id, person: Id, day: Date) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM time_locks WHERE workspace_id=$1 AND archived_at IS NULL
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
async fn last_zone(tx: &mut Tx<'_>, workspace: Id, person: Id) -> Result<String, ErrorCode> {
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
const SAID: [&str; 10] = [
    "issue",
    "project",
    "note",
    "start",
    "end",
    "billable",
    "agent",
    "cut",
    "rate_cents",
    "archived",
];
/// One entry in the history and in every copy that may have it.
async fn told(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    before: Option<&TimeEntry>,
    after: &TimeEntry,
) -> Result<(), ErrorCode> {
    let subject = object("time_entry", after.id);
    let old = before.map(json).transpose()?;
    let mut changes = diff(&subject, old.as_ref(), Some(&json(after)?));
    changes.retain(|c| SAID.contains(&c.field.as_str()));
    let audience = audience(tx, workspace, after).await?;
    frame.event("time.save", vec![subject], changes, true, audience.clone());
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
    sqlx::query(
        "UPDATE time_entries SET ended_at=greatest(started_at,$3),cut=true,rev=rev+1,updated_at=now()
         WHERE workspace_id=$1 AND id=$2",
    )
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
           AND archived_at IS NULL AND (started_at,id)>($3,$4) ORDER BY started_at,id LIMIT 1",
    )
    .bind(workspace)
    .bind(person)
    .bind(start)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}

async fn save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: TimeEdit,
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
    // An agent changes only what it wrote. It may stop the timer of its person.
    let halts = stops.is_some() && old.is_some_and(|o| o.end.is_none() && !o.agent);
    if let Some(old) = old
        && !viewer.human
        && (old.author != viewer.actor || old.agent)
        && !halts
    {
        return Err(Forbidden);
    }
    // A stop holds for the timer, whatever else was said about it in the meantime.
    // One that was over when it arrived has the revision its device expects, and is no less late.
    let late = stops.is_some()
        && old
            .is_some_and(|o| o.timer && (o.rev != edit.expected || o.cut && o.rev == Rev::from(1)));
    if !late || edit.expected == Rev::ZERO {
        guard(edit.expected, old.map(|o| o.rev))?;
    }
    let creates = old.is_none();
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
    let moved = old.is_none_or(|o| o.project != project);
    // An agent notes hours. That somebody pays for them is the word of a person.
    if !viewer.human && edit.billable == Some(true) {
        return Err(Forbidden);
    }
    let usual = viewer.human && worth.as_ref().is_some_and(|w| w.billable);
    let billable = match (edit.billable, old) {
        (Some(said), _) => said,
        (None, Some(old)) if !moved && !taken => old.billable,
        _ => usual,
    } && !agent;
    let rate = match old.and_then(|o| o.rate_cents) {
        Some(rate) if !moved => Some(rate),
        _ => worth.and_then(|w| w.rate_cents),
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
    // The clock of a device may be ahead of ours. Nobody loses their hours for that.
    if end.is_none() {
        start = start.min(time);
    }
    if stops.is_some() && timer {
        end = end.map(|end| end.min(time).max(start));
    }
    let mut ended_by_next = false;
    let runs = |end: Option<Time>| end.is_none() && !agent && !archived;
    let reopened = old.is_some_and(|o| !runs(o.end) || o.archived || o.agent);
    if timer && !agent && !archived && (creates || stops.is_some() && late || runs(end)) {
        let next = next_start(tx, workspace, person, start, edit.id).await?;
        if let Some(next) = next.filter(|next| end.is_none_or(|end| end > *next)) {
            // Something else runs or ran since, so this one cannot go on.
            if reopened {
                return Err(InvalidTransition);
            }
            (end, ended_by_next) = (Some(next), true);
        }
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
    let frozen = old.is_some_and(|o| o.locked)
        // Whoever forgot a timer in days that are settled by now can still stop it.
        || end.is_some() && !halts && !(creates && timer) && settled(tx, workspace, person, day).await?;
    if frozen {
        return Err(InvalidTransition);
    }

    // The one before ends first, or there would be two for a moment.
    let mut others = vec![];
    if timer && !agent && !archived && (creates || runs(end)) {
        let open: Vec<Id> = sqlx::query_scalar(
            "SELECT id FROM time_entries WHERE workspace_id=$1 AND person_id=$2 AND timer AND NOT agent AND archived_at IS NULL
               AND (started_at,id)<($3,$4) AND (ended_at IS NULL OR $5 AND ended_at>$3) ORDER BY started_at,id",
        )
        .bind(workspace)
        .bind(person)
        .bind(start)
        .bind(edit.id)
        .bind(creates)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for other in stored(tx, workspace, &open).await? {
            if other.locked {
                continue;
            }
            // To let an old one go on is no reason to stop what runs now.
            if reopened {
                return Err(InvalidTransition);
            }
            let ended = cut(tx, workspace, other.id, start).await?;
            others.push((other, ended));
        }
    }
    let was_cut = old.is_some_and(|o| o.cut && end == o.end);
    sqlx::query(
        "INSERT INTO time_entries(workspace_id,id,person_id,author_id,agent,project_id,issue_id,note,started_at,ended_at,zone,day,
           timer,cut,billable,rate_cents,archived_at,session_id)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,CASE WHEN $17 THEN now() END,
           (SELECT session_id FROM time_entries WHERE workspace_id=$1 AND id=$2))
         ON CONFLICT(workspace_id,id) DO UPDATE SET agent=excluded.agent,project_id=excluded.project_id,issue_id=excluded.issue_id,
           note=excluded.note,started_at=excluded.started_at,ended_at=excluded.ended_at,zone=excluded.zone,day=excluded.day,
           timer=excluded.timer,cut=excluded.cut,billable=excluded.billable,rate_cents=excluded.rate_cents,
           archived_at=CASE WHEN $17 THEN COALESCE(time_entries.archived_at,now()) END,rev=time_entries.rev+1,updated_at=now()",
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
    .bind(billable)
    .bind(rate.map(|r| r as i32))
    .bind(archived)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let saved = stored(tx, workspace, &[edit.id]).await?.pop();
    let saved = saved.ok_or(Unavailable)?;
    let mut frame = Frame::default();
    told(tx, workspace, &mut frame, old, &saved).await?;
    for (was, is) in &others {
        told(tx, workspace, &mut frame, Some(was), is).await?;
    }
    frame.stage(tx, call.auth).await?;
    Ok(saved)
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

async fn save_lock(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    edit: TimeLockEdit,
) -> Result<TimeLock, ErrorCode> {
    let workspace = viewer.workspace;
    if !viewer.admin {
        return Err(Forbidden);
    }
    if let Some(person) = edit.person
        && accountable(tx, workspace, person).await.ok() != Some(person)
    {
        return Err(wrong("person"));
    }
    let row = sqlx::query(
        "INSERT INTO time_locks(workspace_id,id,person_id,from_day,until_day,archived_at)
         VALUES($1,$2,$3,$4,$5,CASE WHEN $6 THEN now() END)
         ON CONFLICT(workspace_id,id) DO UPDATE SET person_id=excluded.person_id,from_day=excluded.from_day,
           until_day=excluded.until_day,archived_at=excluded.archived_at RETURNING *",
    )
    .bind(workspace)
    .bind(edit.id)
    .bind(edit.person)
    .bind(edit.from)
    .bind(edit.until)
    .bind(edit.archived == Some(true))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let saved = lock(&row);
    let subject = object("time_lock", saved.id);
    let changes = diff(&subject, None, Some(&json(&saved)?));
    let mut frame = Frame::default();
    let admins = Audience::actors(admins(tx, workspace).await?);
    frame.event("time.save", vec![subject], changes, false, admins);
    frame.stage(tx, call.auth).await?;
    // It says something about entries that were not written themselves.
    bump_epoch(tx, workspace).await?;
    Ok(saved)
}

// ---- Other programs ----

async fn bring(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    import: TimeImport,
) -> Result<TimeImported, ErrorCode> {
    let workspace = viewer.workspace;
    if !viewer.human {
        return Err(Forbidden);
    }
    let mut done = TimeImported {
        created: 0,
        updated: 0,
        unchanged: 0,
        locked: 0,
    };
    let mut frame = Frame::default();
    let time = now(tx).await?;
    day_in(tx, time, &import.zone).await?;
    for row in &import.rows {
        let person = row.person.unwrap_or(viewer.owner);
        if person != viewer.owner && !viewer.admin {
            return Err(Forbidden);
        }
        let print = Sha256::digest(serde_json::to_vec(row).map_err(|_| Unavailable)?);
        let print: String = print.iter().map(|b| format!("{b:02x}")).collect();
        // The table that Clockify exports has no IDs. The same hours read with a key are the same entry.
        let known: Option<(Id, Id, String)> = sqlx::query_as(
            "SELECT id,person_id,print FROM time_entries WHERE workspace_id=$1 AND (external_ref=$2
               OR person_id=$3 AND started_at=$4 AND ended_at=$5 AND external_ref ~ '^clockify(-csv)?:'
                 AND $2 ~ '^clockify(-csv)?:' AND split_part(external_ref,':',1)<>split_part($2,':',1))
             ORDER BY external_ref=$2 DESC,id LIMIT 1",
        )
        .bind(workspace)
        .bind(&row.external_ref)
        .bind(person)
        .bind(row.start)
        .bind(row.end)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if let Some((_, of, was)) = &known {
            // The name of the row belongs to somebody else's time. That is nobody's business here.
            if *of != viewer.owner && !viewer.admin {
                return Err(wrong("external_ref"));
            }
            if *was == print {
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
        let day = day_in(tx, row.start, &import.zone).await?;
        if before.as_ref().is_some_and(|b| b.locked) || settled(tx, workspace, person, day).await? {
            done.locked += 1;
            continue;
        }
        match before {
            Some(_) => done.updated += 1,
            None => done.created += 1,
        }
        if import.dry_run {
            continue;
        }
        let rate = match (viewer.admin, project) {
            (true, _) if row.rate_cents.is_some() => row.rate_cents,
            (_, Some(project)) => worths(tx, workspace, &[project])
                .await?
                .pop()
                .and_then(|w| w.rate_cents),
            _ => None,
        };
        let note = row.note.as_deref().map(str::trim);
        let id = known.map_or_else(uuid::Uuid::now_v7, |k| k.0);
        // One that somebody removed here stays removed.
        sqlx::query(
            "INSERT INTO time_entries(workspace_id,id,person_id,author_id,project_id,issue_id,note,started_at,ended_at,zone,day,
               billable,rate_cents,external_ref,print)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
             ON CONFLICT(workspace_id,id) DO UPDATE SET person_id=excluded.person_id,project_id=excluded.project_id,
               issue_id=excluded.issue_id,note=excluded.note,started_at=excluded.started_at,ended_at=excluded.ended_at,
               zone=excluded.zone,day=excluded.day,billable=excluded.billable,rate_cents=excluded.rate_cents,
               external_ref=excluded.external_ref,print=excluded.print,
               rev=time_entries.rev+1,updated_at=now()",
        )
        .bind(workspace)
        .bind(id)
        .bind(person)
        .bind(viewer.actor)
        .bind(project)
        .bind(row.issue)
        .bind(note.filter(|n| !n.is_empty()))
        .bind(row.start)
        .bind(row.end)
        .bind(&import.zone)
        .bind(day)
        .bind(row.billable)
        .bind(rate.map(|r| r as i32))
        .bind(&row.external_ref)
        .bind(&print)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let saved = stored(tx, workspace, &[id]).await?.pop();
        let saved = saved.ok_or(Unavailable)?;
        // Whoever had it before has it no longer.
        if let Some(before) = before.as_ref().filter(|b| b.person != saved.person) {
            let left = audience(tx, workspace, before).await?;
            frame.remove("time_entry", saved.id, saved.rev, left);
        }
        let audience = audience(tx, workspace, &saved).await?;
        touch(&mut frame, before.as_ref(), &saved, audience);
    }
    if done.created + done.updated > 0 && !import.dry_run {
        let only = Audience::actors([viewer.actor]);
        frame.event("time.save", vec![], vec![], false, only);
        frame.stage(tx, call.auth).await?;
    }
    Ok(done)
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
        Some(issue) => Some(issue),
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
    let known: Option<(Id,)> = sqlx::query_as(
        "UPDATE time_entries SET ended_at=NULL,rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND archived_at IS NULL AND agent
           AND id=(SELECT id FROM time_entries WHERE workspace_id=$1 AND session_id=$2 ORDER BY started_at DESC LIMIT 1)
           AND issue_id=$3 AND ended_at>$4 RETURNING id",
    )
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
    let rev: i64 = sqlx::query_scalar(
        "UPDATE time_entries SET ended_at=greatest(started_at,$3),rev=rev+1,updated_at=now()
         WHERE workspace_id=$1 AND id=$2 RETURNING rev",
    )
    .bind(workspace)
    .bind(id)
    .bind(at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    frame.upsert("time_entry", id, Rev::new(rev)?);
    Ok(())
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

/// The save that takes these changes back.
pub(crate) fn undoes(id: Id, rev: Rev, changes: &[Change]) -> Result<TimeSaveInput, ErrorCode> {
    let mut patch = serde_json::json!({"id":id,"expected":rev});
    if changes
        .iter()
        .any(|c| c.field == "start" && c.before.is_none())
    {
        patch["archived"] = true.into();
    } else {
        for change in changes {
            if !matches!(change.field.as_str(), "cut" | "rate_cents") {
                patch[&change.field] = change.before.clone().unwrap_or_default();
            }
        }
    }
    let entry = crate::access::unjson(patch)?;
    Ok(TimeSaveInput {
        entry: Some(entry),
        project: None,
        lock: None,
        import: None,
    })
}
