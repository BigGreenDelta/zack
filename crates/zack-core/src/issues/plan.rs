//! A person's day. A plan stays on its original day until somebody changes it.
use super::*;

// Use the person's existing quiet-hours zone, including for their agents. An explicit
// zone applies to this read only. Postgres applies the offset in effect at this instant.
async fn local_day(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    zone: Option<&str>,
) -> Result<Date, ErrorCode> {
    if let Some(zone) = zone {
        return sqlx::query_scalar(
            "SELECT (clock_timestamp() AT TIME ZONE name)::date FROM pg_timezone_names WHERE name=$1",
        )
        .bind(zone)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or(InvalidInput);
    }
    sqlx::query_scalar(
        "SELECT (clock_timestamp() AT TIME ZONE slack_zone)::date FROM actors WHERE workspace_id=$1 AND id=$2",
    )
    .bind(viewer.workspace)
    .bind(viewer.owner)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(InvalidInput)
}

pub(crate) async fn today(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: IssueTodayInput,
) -> Result<IssueTodayOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let day = local_day(tx, &viewer, input.zone.as_deref()).await?;
    let limit = page_size(input.limit)?;
    let cursors = Cursor::new(call.auth, &("issue.today", day))?;
    let after: Option<(i32, i64)> = cursors.read(input.cursor.as_deref())?;
    let mut rows = sqlx::query(concat!(
        "WITH found AS (
           SELECT i.id,i.number,count(*) OVER () AS total,
             CASE WHEN i.due_on <= $5 THEN 1 WHEN i.planned_on = $5 THEN 2 ELSE 3 END AS rank
           FROM issues i WHERE i.workspace_id=$1 AND i.assignee_id=$2
             AND i.status NOT IN ('done','canceled') AND NOT i.withdrawn
             AND (i.planned_on <= $5 OR i.due_on <= $5) AND ",
        issue_live!(),
        " AND ",
        issue_visible!(),
        "
         )
         SELECT ",
        issue_columns!(),
        ",f.rank,f.total FROM found f
         JOIN issues i ON i.workspace_id=$1 AND i.id=f.id
         WHERE $6::integer IS NULL OR (f.rank,f.number)>($6,$7)
         ORDER BY f.rank,f.number LIMIT $8"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(day)
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(IssueTodayOutput {
        day,
        cursor: match rows.last() {
            Some(r) if more => {
                Some(cursors.write(&(r.get::<i32, _>("rank"), r.get::<i64, _>("number")))?)
            }
            _ => None,
        },
        items: rows.iter().map(issue).collect::<Result<_, _>>()?,
        total_count: total(&rows)?,
    })
}

pub(crate) async fn next(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: IssueNextInput,
) -> Result<IssueNextOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let day = local_day(tx, &viewer, input.zone.as_deref()).await?;
    let row = sqlx::query(concat!(
        "SELECT ",
        issue_columns!(),
        ",
            CASE WHEN i.due_on < $5 THEN 1 WHEN i.due_on = $5 THEN 2
                 WHEN i.status='in_progress' THEN 3 WHEN i.planned_on < $5 THEN 4
                 WHEN i.planned_on = $5 THEN 5 WHEN i.planned_on IS NULL THEN 6 ELSE 7 END AS rank
         FROM issues i WHERE i.workspace_id=$1 AND i.assignee_id=$2
           AND i.status NOT IN ('done','canceled') AND NOT i.withdrawn
           AND ($6 OR i.status<>'in_review') AND ",
        issue_live!(),
        " AND ",
        issue_visible!(),
        " AND i.id NOT IN (",
        blocked_issues!(),
        ")
         ORDER BY rank,array_position(ARRAY['urgent','high','medium','low','none'],i.priority),
           i.due_on,i.planned_on,i.number LIMIT 1"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(day)
    .bind(viewer.human)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let reason = match row.as_ref().map(|r| r.get::<i32, _>("rank")) {
        Some(1) => "Overdue",
        Some(2) => "Due today",
        Some(3) => "Already in progress",
        Some(4) => "Carried over",
        Some(5) => "Planned for today",
        Some(6) => "Highest priority without a planned day",
        Some(_) => "Only work planned for later is available",
        None => "No open, unblocked issue assigned to you",
    };
    Ok(IssueNextOutput {
        issue: row.as_ref().map(issue).transpose()?,
        reason: reason.into(),
    })
}
