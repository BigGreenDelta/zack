//! Taking a run back: what it made goes, what it changed is as it was. What somebody changed or needs
//! since stays, and the run says so.
use super::super::merge::{self, Unmixed};
use super::blend::{STAGE, same};
use super::settle::owns;
use super::write::{dates, flatten, seen, table, touch, update};
use super::{Next, ORDER, Run, finish};
use crate::Tx;
use crate::access::{Viewer, db, refuse, unjson, wire};
use crate::sync::Frame;
use serde_json::{Map, Value, json};
use zack_proto::{ErrorCode::*, *};

/// So many records in one step.
const CHUNK: i64 = 200;

pub(super) async fn begin(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    let newer: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM import_before b JOIN import_before n ON n.workspace_id=$1 AND n.id=b.id AND n.run_id<>b.run_id
             JOIN crm_imports r ON r.workspace_id=$1 AND r.id=n.run_id
           WHERE b.workspace_id=$1 AND b.run_id=$2 AND n.rev>b.rev AND NOT n.undone AND r.state<>'undone')
           OR EXISTS(SELECT FROM import_seen s JOIN crm_imports r ON r.workspace_id=$1 AND r.id=s.run_id
             WHERE s.workspace_id=$1 AND s.was_run=$2 AND s.run_id<>$2 AND r.state<>'undone')",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if newer {
        return Err(refuse(
            InvalidTransition,
            "A newer import changed the same records.".into(),
            "Take the newer one back first.",
        ));
    }
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT kind,count(*) FROM import_before WHERE workspace_id=$1 AND run_id=$2 AND NOT undone GROUP BY kind",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for count in run.counts.values_mut() {
        // It tells how far taking back is from here on.
        (count.all, count.done) = (0, 0);
    }
    for (kind, n) in counts {
        run.count(crate::access::unwire(&kind)?).all = u32::try_from(n).unwrap_or(u32::MAX);
    }
    run.problems.clear();
    run.problems_count = 0;
    (run.place.step, run.place.after, run.place.last) = (0, 0, None);
    (run.state, run.was, run.waits, run.ended) = (ImportState::Undoing, None, None, None);
    Ok(())
}

/// What the run did to a record, and the record now.
struct Row {
    id: Id,
    was: Option<Map<String, Value>>,
    wrote: Map<String, Value>,
    rev: i64,
    now: Map<String, Value>,
}
impl Row {
    fn now_rev(&self) -> Option<i64> {
        self.now.get("rev").and_then(Value::as_i64)
    }
    fn gone(&self) -> bool {
        self.now.get("archived_at").is_some_and(|v| !v.is_null())
    }
    fn name(&self) -> Option<String> {
        let name = self.now.get("name").or_else(|| self.now.get("title"))?;
        Some(super::values::cut(name.as_str()?, 180).0)
    }
}

pub(super) async fn advance(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
) -> Result<Next, ErrorCode> {
    // Whatever points at something goes before it.
    while let Some(&of) = ORDER.iter().rev().nth(run.place.step) {
        let rows = rows(tx, run, of).await?;
        let Some(last) = rows.last().map(|r| r.id) else {
            links(tx, run, of).await?;
            (run.place.step, run.place.last) = (run.place.step + 1, None);
            continue;
        };
        run.place.last = Some(last);
        run.count(of).done += u32::try_from(rows.len()).unwrap_or(0);
        let mut undone: Vec<Id> = vec![];
        let mut back = vec![];
        // The revision that each had, and the one it has now.
        let mut revs: Vec<(Id, Option<i64>, i64)> = vec![];
        // Somebody may have shared it since, or taken it back for themselves.
        let seen = match owns(of).is_some() || matches!(of, ImportKind::Note | ImportKind::Task) {
            true => seen(tx, viewer, run, of, rows.iter().map(|r| r.id).collect()).await?,
            false => rows.iter().map(|r| (r.id, true)).collect(),
        };
        for row in &rows {
            let why = match &row.was {
                // Somebody removed it before, or made it one with another record.
                None if row.gone() => {
                    let mixed = match owns(of) {
                        Some(kind) => {
                            merge::unmix(tx, run.auth.workspace, kind, (row.id, row.rev)).await?
                        }
                        None => Unmixed::Never,
                    };
                    if let Unmixed::Gone(Some((id, rev))) = mixed {
                        touch(tx, run.auth.workspace, frame, of, id, rev).await?;
                    }
                    matches!(mixed, Unmixed::Stays).then_some(ImportWhy::ChangedSince)
                }
                None if row.now_rev() != Some(row.rev) => Some(ImportWhy::ChangedSince),
                Some(_) if seen.get(&row.id) != Some(&true) => Some(ImportWhy::ChangedSince),
                None if used(tx, run, of, row).await? => Some(ImportWhy::UsedSince),
                None => {
                    let rev = archive(tx, run, frame, of, row).await?;
                    revs.push((row.id, row.now_rev(), rev));
                    None
                }
                Some(was) => match of {
                    ImportKind::Field | ImportKind::Pipeline => {
                        match setup(tx, run, frame, of, row, was).await? {
                            Ok(rev) => {
                                revs.push((row.id, row.now_rev(), rev));
                                None
                            }
                            Err(why) => Some(why),
                        }
                    }
                    _ => {
                        let (flat, stays) = restored(of, row, was);
                        back.push((row.id, flat));
                        // What nobody touched of it is as it was, so it is known as before too.
                        undone.push(row.id);
                        stays.then_some(ImportWhy::ChangedSince)
                    }
                },
            };
            match why {
                Some(why) => {
                    // What only one person sees by now has no name for anybody else who reads this.
                    let name = row.name().filter(|_| seen.get(&row.id) == Some(&true));
                    run.problem(of, (None, name), why, None);
                }
                None => undone.push(row.id),
            }
        }
        for (id, rev) in update(tx, run.auth.workspace, of, back).await? {
            touch(tx, run.auth.workspace, frame, of, id, rev).await?;
            let held = rows.iter().find(|r| r.id == id).and_then(Row::now_rev);
            revs.push((id, held, rev));
        }
        settled(tx, run, of, &undone, &revs).await?;
        return Ok(Next::More);
    }
    if dates(tx, run, frame, run.place.step - ORDER.len()).await? {
        return Ok(Next::More);
    }
    finish(tx, run, ImportState::Undone).await?;
    Ok(Next::Rest)
}
/// These are through. A record that is as it was before the run is so for the runs before it as well:
/// they still know it as the one that nobody changed since.
async fn settled(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
    undone: &[Id],
    revs: &[(Id, Option<i64>, i64)],
) -> Result<(), ErrorCode> {
    let revs = revs
        .iter()
        .map(|(id, held, rev)| json!({"i": id, "h": held, "r": rev}));
    sqlx::query(
        "WITH n AS (SELECT * FROM jsonb_to_recordset($5) n(i uuid,h bigint,r bigint)),
           mine AS (UPDATE import_before b SET undone=true,rev=COALESCE((SELECT r FROM n WHERE i=b.id),b.rev)
             WHERE b.workspace_id=$1 AND b.run_id=$2 AND b.kind=$3 AND b.id=ANY($4))
         UPDATE import_before o SET rev=n.r FROM n,import_before b
         WHERE b.workspace_id=$1 AND b.run_id=$2 AND b.kind=$3 AND b.id=n.i AND b.rev=n.h
           AND o.workspace_id=$1 AND o.run_id<>$2 AND o.kind=$3 AND o.id=n.i AND o.rev=b.from_rev",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(undone)
    .bind(revs.collect::<Value>())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

async fn rows(tx: &mut Tx<'_>, run: &Run, of: ImportKind) -> Result<Vec<Row>, ErrorCode> {
    let rows: Vec<(Id, Option<Value>, Value, i64, Value)> = sqlx::query_as(&format!(
        "SELECT b.id,b.was,b.wrote,b.rev,to_jsonb(k) FROM import_before b JOIN {} k ON k.workspace_id=$1 AND k.id=b.id
         WHERE b.workspace_id=$1 AND b.run_id=$2 AND b.kind=$3 AND NOT b.undone AND ($4::uuid IS NULL OR b.id>$4) ORDER BY b.id LIMIT $5",
        table(of).1
    ))
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(run.place.last)
    .bind(CHUNK)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |(id, was, wrote, rev, now): (Id, Option<Value>, Value, i64, Value)| {
        Ok(Row {
            id,
            was: was.map(unjson).transpose()?,
            wrote: unjson(wrote)?,
            rev,
            now: unjson(now)?,
        })
    };
    rows.into_iter().map(one).collect()
}

/// The record with everything back that nobody changed since, and whether something of it stays.
fn restored(of: ImportKind, row: &Row, was: &Map<String, Value>) -> (Map<String, Value>, bool) {
    let mut flat = flatten(of, row.now.clone());
    let mut stays = false;
    let null = Value::Null;
    let held = |flat: &Map<String, Value>, column: &str| {
        same(
            flat.get(column).unwrap_or(&null),
            row.wrote.get(column).unwrap_or(&null),
        )
    };
    // A stage goes back with its day, or not at all.
    let placed = held(&flat, "stage_id") && held(&flat, "pipeline_id");
    for (column, old) in was {
        let free = match STAGE.contains(&&**column) {
            true => placed,
            false => held(&flat, column),
        };
        match free {
            true if old.is_null() => drop(flat.remove(column)),
            true => drop(flat.insert(column.clone(), old.clone())),
            false => stays = true,
        }
    }
    (flat, stays)
}

/// Whether anything that is still there points at a record that the run made.
async fn used(tx: &mut Tx<'_>, run: &Run, of: ImportKind, row: &Row) -> Result<bool, ErrorCode> {
    let workspace = run.auth.workspace;
    let sql = match of {
        ImportKind::Note => return crate::access::cited(tx, workspace, "contact_note", row.id).await,
        ImportKind::Contact => "SELECT EXISTS(SELECT FROM deals WHERE workspace_id=$1 AND contacts @> ARRAY[$2] AND archived_at IS NULL)
            OR EXISTS(SELECT FROM contact_notes WHERE workspace_id=$1 AND contacts @> ARRAY[$2] AND archived_at IS NULL)
            OR EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND about_contacts @> ARRAY[$2] AND archived_at IS NULL)",
        ImportKind::Company => "SELECT EXISTS(SELECT FROM contacts WHERE workspace_id=$1 AND companies @> ARRAY[$2] AND archived_at IS NULL)
            OR EXISTS(SELECT FROM deals WHERE workspace_id=$1 AND companies @> ARRAY[$2] AND archived_at IS NULL)
            OR EXISTS(SELECT FROM contact_notes WHERE workspace_id=$1 AND companies @> ARRAY[$2] AND archived_at IS NULL)
            OR EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND about_companies @> ARRAY[$2] AND archived_at IS NULL)",
        ImportKind::Deal => "SELECT EXISTS(SELECT FROM contact_notes WHERE workspace_id=$1 AND deals @> ARRAY[$2] AND archived_at IS NULL)
            OR EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND about_deals @> ARRAY[$2] AND archived_at IS NULL)",
        ImportKind::Task => "SELECT EXISTS(SELECT FROM comments WHERE workspace_id=$1 AND issue_id=$2 AND archived_at IS NULL)
            OR EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND parent_id=$2 AND archived_at IS NULL)
            OR EXISTS(SELECT FROM time_entries WHERE workspace_id=$1 AND issue_id=$2)
            OR EXISTS(SELECT FROM attachments WHERE workspace_id=$1 AND issue_id=$2)",
        ImportKind::Pipeline => "SELECT EXISTS(SELECT FROM deals WHERE workspace_id=$1 AND pipeline_id=$2 AND archived_at IS NULL)
            OR NOT EXISTS(SELECT FROM crm_pipelines WHERE workspace_id=$1 AND id<>$2 AND archived_at IS NULL)",
        ImportKind::Field => {
            let (of, key) = (row.now.get("of").and_then(Value::as_str), row.now.get("key").and_then(Value::as_str));
            let table = match of {
                Some("contact") => "contacts",
                Some("company") => "companies",
                _ => "deals",
            };
            return sqlx::query_scalar(&format!(
                "SELECT EXISTS(SELECT FROM {table} WHERE workspace_id=$1 AND archived_at IS NULL AND fields ? $2)
                   OR EXISTS(SELECT FROM crm_pipelines WHERE workspace_id=$1 AND archived_at IS NULL AND strpos(stages::text,'\"fields.'||$2||'\"')>0)"
            ))
            .bind(workspace)
            .bind(key)
            .fetch_one(&mut **tx)
            .await
            .map_err(db);
        }
    };
    let points: bool = sqlx::query_scalar(sql)
        .bind(workspace)
        .bind(row.id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    if points || of == ImportKind::Pipeline {
        return Ok(points);
    }
    crate::access::cited(tx, workspace, table(of).0, row.id).await
}

async fn archive(
    tx: &mut Tx<'_>,
    run: &Run,
    frame: &mut Frame,
    of: ImportKind,
    row: &Row,
) -> Result<i64, ErrorCode> {
    let rev: i64 = sqlx::query_scalar(&format!(
        "UPDATE {} SET archived_at=clock_timestamp(),rev=rev+1,updated_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2 RETURNING rev",
        table(of).1
    ))
    .bind(run.auth.workspace)
    .bind(row.id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    touch(tx, run.auth.workspace, frame, of, row.id, rev).await?;
    Ok(rev)
}

/// New options of a field and new stages of a pipeline. The revision, or why they stay, if they do.
async fn setup(
    tx: &mut Tx<'_>,
    run: &Run,
    frame: &mut Frame,
    of: ImportKind,
    row: &Row,
    was: &Map<String, Value>,
) -> Result<Result<i64, ImportWhy>, ErrorCode> {
    let column = if of == ImportKind::Field {
        "options"
    } else {
        "stages"
    };
    if row.now.get(column) != row.wrote.get(column) {
        return Ok(Err(ImportWhy::ChangedSince));
    }
    let old = was.get(column).ok_or(Unavailable)?;
    if of == ImportKind::Pipeline {
        let ids = |all: &Value| -> Vec<Id> {
            let all = all.as_array().into_iter().flatten();
            all.filter_map(|s| s["id"].as_str()?.parse().ok()).collect()
        };
        let kept = ids(old);
        let new: Vec<Id> = ids(&row.wrote["stages"])
            .into_iter()
            .filter(|id| !kept.contains(id))
            .collect();
        let needs: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM deals WHERE workspace_id=$1 AND stage_id=ANY($2) AND archived_at IS NULL)",
        )
        .bind(run.auth.workspace)
        .bind(&new)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if needs {
            return Ok(Err(ImportWhy::UsedSince));
        }
        // Deals that are gone with the run still stand in a stage, so they get one that is there.
        sqlx::query(
            "UPDATE deals d SET stage_id=(SELECT (s->>'id')::uuid FROM jsonb_array_elements($4) WITH ORDINALITY x(s,n)
                 WHERE s->>'kind'=d.state ORDER BY n LIMIT 1)
             WHERE d.workspace_id=$1 AND d.pipeline_id=$2 AND d.stage_id=ANY($3)",
        )
        .bind(run.auth.workspace)
        .bind(row.id)
        .bind(&new)
        .bind(old)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    let rev: i64 = sqlx::query_scalar(&format!(
        "UPDATE {} SET {column}=$3,rev=rev+1,updated_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2 RETURNING rev",
        table(of).1
    ))
    .bind(run.auth.workspace)
    .bind(row.id)
    .bind(old)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    touch(tx, run.auth.workspace, frame, of, row.id, rev).await?;
    Ok(Ok(rev))
}

/// The other program is known as it was before the run: a link that it made goes, and one that it
/// changed says again what it said. Only what stays is known as before.
async fn links(tx: &mut Tx<'_>, run: &Run, of: ImportKind) -> Result<(), ErrorCode> {
    let kinds = match of {
        ImportKind::Pipeline => vec!["pipeline".to_owned(), "stage".to_owned()],
        of => vec![wire(&of)],
    };
    // The stages of a pipeline have links of their own.
    let stays: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM import_before WHERE workspace_id=$1 AND run_id=$2 AND kind=$3 AND NOT undone
         UNION SELECT (jsonb_path_query(wrote,'$.stages[*].id')#>>'{}')::uuid FROM import_before
           WHERE workspace_id=$1 AND run_id=$2 AND kind=$3 AND kind='pipeline' AND NOT undone",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for sql in [
        "DELETE FROM import_links l WHERE l.workspace_id=$1 AND l.run_id=$2 AND l.kind=ANY($3) AND l.id<>ALL($4)
           AND NOT EXISTS(SELECT FROM import_seen s WHERE s.workspace_id=$1 AND s.run_id=$2 AND s.source=l.source AND s.account=l.account
             AND s.kind=l.kind AND s.outside_id=l.outside_id)",
        // Where a record was merged into another one since, its ids stay with that one.
        "UPDATE import_links l SET seen=s.was,run_id=s.was_run,updated_at=now(),id=COALESCE((SELECT m.keep_id FROM crm_merges m
             WHERE m.workspace_id=$1 AND m.gone_id=s.id AND m.undone_at IS NULL LIMIT 1),s.id) FROM import_seen s
         WHERE s.workspace_id=$1 AND s.run_id=$2 AND s.kind=ANY($3) AND l.workspace_id=$1 AND l.run_id=$2 AND l.id<>ALL($4)
           AND s.source=l.source AND s.account=l.account AND s.kind=l.kind AND s.outside_id=l.outside_id",
        // Another run can know a record too that is gone with this one.
        "DELETE FROM import_links l USING import_before b WHERE b.workspace_id=$1 AND b.run_id=$2 AND b.kind=ANY($3) AND b.undone AND b.was IS NULL
           AND l.workspace_id=$1 AND l.kind=b.kind AND l.id=b.id AND l.id<>ALL($4)",
    ] {
        sqlx::query(sql)
            .bind(run.auth.workspace)
            .bind(run.id)
            .bind(&kinds)
            .bind(&stays)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
    }
    Ok(())
}
