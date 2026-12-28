//! A person's day. A plan stays on its original day until somebody changes it.
use super::*;

pub(crate) async fn today(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: IssueTodayInput,
) -> Result<IssueTodayOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let day = now(tx).await?.date_naive();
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
