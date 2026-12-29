//! The hours of v1 lie in the archive as they were. This makes entries of them, settings of the
//! projects and settled days. A second run finds them there and changes nothing.
use super::fail;
use crate::access::scope_tx;
use crate::sync::bump_epoch;
use serde::Serialize;
use sqlx::PgPool;
use zack_proto::Id;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Taken {
    pub found: i64,
    pub created: i64,
    pub already_there: i64,
}
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct HoursReport {
    pub applied: bool,
    pub entries: Taken,
    pub minutes: i64,
    /// Left in the archive: whose person is not here, or is an agent.
    pub without_person: i64,
    /// Left in the archive: a timer that nobody stopped.
    pub running: i64,
    /// Taken over without the project or issue, which is not here any more.
    pub without_place: i64,
    pub projects: Taken,
    pub settled: Taken,
}

/// What can become an entry. $1 is the workspace.
const ENTRIES: &str = "SELECT l.source_id::uuid AS id,p.id AS person,coalesce(a.id,p.id) AS author,
    coalesce(pr.id,i.project_id) AS project,i.id AS issue,
    nullif(btrim(left(l.data->>'description',4000)),'') AS note,
    (l.data->>'started_at')::timestamptz AS started,(l.data->>'ended_at')::timestamptz AS ended,
    coalesce((l.data->>'billable')::boolean,false) AS billable,(l.data->>'rate_cents')::integer AS rate,
    left(coalesce(l.data->>'external_ref','v1:'||l.source_id),200) AS ref,
    encode(sha256(convert_to(l.data::text,'UTF8')),'hex') AS print,
    (pr.id IS NULL AND l.data->>'project_id' IS NOT NULL OR i.id IS NULL AND l.data->>'task_id' IS NOT NULL) AS lost
  FROM legacy_records l
  LEFT JOIN actors p ON p.workspace_id=$1 AND p.id=(l.data->>'actor_id')::uuid AND p.kind='human'
  LEFT JOIN actors a ON a.workspace_id=$1 AND a.id=(l.data->>'created_by')::uuid
  LEFT JOIN projects pr ON pr.workspace_id=$1 AND pr.id=(l.data->>'project_id')::uuid
  LEFT JOIN issues i ON i.workspace_id=$1 AND i.id=(l.data->>'task_id')::uuid
  WHERE l.workspace_id=$1 AND l.source_table='time_entry' AND l.private_to IS NULL";

/// Does the whole work in one transaction. Without `apply` everything is taken back.
pub async fn migrate_v1_hours(
    pool: &PgPool,
    workspace: Id,
    zone: &str,
    apply: bool,
) -> Result<HoursReport, String> {
    let mut tx = pool.begin().await.map_err(|e| fail("connecting", &e))?;
    let lost = |_| "the workspace does not open".to_owned();
    scope_tx(&mut tx, workspace, None).await.map_err(lost)?;
    // Only the owner reads the archive.
    let owner: Option<Id> = sqlx::query_scalar(
        "SELECT id FROM actors WHERE workspace_id=$1 AND kind='human' AND role='owner' AND enabled AND archived_at IS NULL ORDER BY created_at,id LIMIT 1",
    )
    .bind(workspace)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| fail("looking for the owner", &e))?;
    let owner = owner.ok_or("there is no such workspace, or it has no owner")?;
    scope_tx(&mut tx, workspace, Some(owner))
        .await
        .map_err(lost)?;
    let known: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_timezone_names WHERE name=$1)")
            .bind(zone)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| fail("reading the time zones", &e))?;
    if !known {
        return Err(format!("{zone} is not a time zone"));
    }

    let mut report = HoursReport::default();
    let sums = format!(
        "SELECT count(*),count(*) FILTER (WHERE person IS NULL),count(*) FILTER (WHERE person IS NOT NULL AND ended IS NULL),
           count(*) FILTER (WHERE person IS NOT NULL AND ended IS NOT NULL AND lost) FROM ({ENTRIES}) e"
    );
    (
        report.entries.found,
        report.without_person,
        report.running,
        report.without_place,
    ) = sqlx::query_as(&sums)
        .bind(workspace)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| fail("reading the archive", &e))?;
    // An entry that came from Clockify keeps its name, so an import from there does not double it.
    let write = format!(
        "WITH s AS (SELECT data->>'currency' AS currency FROM legacy_records WHERE workspace_id=$1 AND source_table='time_settings' LIMIT 1),
         made AS (INSERT INTO time_entries(workspace_id,id,created_at,person_id,author_id,project_id,issue_id,note,
             started_at,ended_at,zone,day,billable,rate_cents,currency,external_ref,print)
           SELECT $1,id,started,person,author,project,issue,note,started,ended,$2,(started AT TIME ZONE $2)::date,billable,
             CASE WHEN rate>=0 THEN rate END,
             CASE WHEN rate>=0 THEN coalesce((SELECT currency FROM s WHERE currency ~ '^[A-Z]{{3}}$'),'EUR') END,ref,print
           FROM ({ENTRIES}) e WHERE person IS NOT NULL AND ended>=started
           ON CONFLICT DO NOTHING RETURNING started_at,ended_at)
         SELECT count(*),coalesce(sum(floor(extract(epoch FROM ended_at)/60)-floor(extract(epoch FROM started_at)/60)),0)::bigint FROM made"
    );
    (report.entries.created, report.minutes) = sqlx::query_as(&write)
        .bind(workspace)
        .bind(zone)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| fail("writing entries", &e))?;
    let left = report.without_person + report.running + report.entries.created;
    report.entries.already_there = report.entries.found - left;

    // The rate for everybody stood in the settings.
    report.projects = taken(
        &mut tx,
        workspace,
        "WITH s AS (SELECT data FROM legacy_records WHERE workspace_id=$1 AND source_table='time_settings' LIMIT 1),
         found AS (SELECT p.id,coalesce((l.data->>'billable')::boolean,false) AS billable,
             (l.data->>'hourly_rate_cents')::integer AS own,(SELECT (data->>'default_rate_cents')::integer FROM s) AS usual,
             nullif((l.data->>'budget_minutes')::integer,0) AS budget,(SELECT data->>'currency' FROM s) AS currency
           FROM legacy_records l JOIN projects p ON p.workspace_id=$1 AND p.id=l.source_id::uuid
           WHERE l.workspace_id=$1 AND l.source_table='project' AND l.private_to IS NULL
             AND ((l.data->>'billable')::boolean OR l.data->>'hourly_rate_cents' IS NOT NULL OR l.data->>'budget_minutes' IS NOT NULL)),
         made AS (INSERT INTO time_projects(workspace_id,id,billable,rate_cents,currency,budget_minutes)
           SELECT $1,id,billable,CASE WHEN billable THEN coalesce(own,usual) ELSE own END,
             CASE WHEN currency ~ '^[A-Z]{3}$' THEN currency ELSE 'EUR' END,budget
           FROM found ON CONFLICT DO NOTHING RETURNING 1)
         SELECT (SELECT count(*) FROM found),(SELECT count(*) FROM made)",
    )
    .await?;
    // Weeks of a person, approved or handed in, and the day until which everything was closed.
    report.settled = taken(
        &mut tx,
        workspace,
        "WITH found AS (SELECT l.source_id::uuid AS id,p.id AS person,(l.data->>'week')::date AS since,(l.data->>'week')::date+6 AS until,
             CASE l.data->>'state' WHEN 'approved' THEN 'settled' ELSE 'handed_in' END AS state
           FROM legacy_records l JOIN actors p ON p.workspace_id=$1 AND p.id=(l.data->>'actor_id')::uuid
           WHERE l.workspace_id=$1 AND l.source_table='time_week' AND l.data->>'state' IN ('approved','submitted')
           UNION ALL SELECT source_id::uuid,NULL,NULL,(data->>'locked_until')::date,'settled' FROM legacy_records
           WHERE workspace_id=$1 AND source_table='time_settings' AND data->>'locked_until' IS NOT NULL),
         made AS (INSERT INTO time_locks(workspace_id,id,person_id,from_day,until_day,state)
           SELECT $1,id,person,since,until,state FROM found ON CONFLICT DO NOTHING RETURNING 1)
         SELECT (SELECT count(*) FROM found),(SELECT count(*) FROM made)",
    )
    .await?;
    let new = report.entries.created + report.projects.created + report.settled.created;
    if !apply {
        return Ok(report);
    }
    if new > 0 {
        // No device has any of it, so every copy loads once more.
        let bumped = bump_epoch(&mut tx, workspace).await;
        bumped.map_err(|_| "the copies of the devices cannot be renewed".to_owned())?;
    }
    tx.commit().await.map_err(|e| fail("saving", &e))?;
    if new > 0 {
        crate::analyze(pool).await;
    }
    report.applied = true;
    Ok(report)
}
async fn taken(tx: &mut crate::Tx<'_>, workspace: Id, sql: &str) -> Result<Taken, String> {
    let (found, created): (i64, i64) = sqlx::query_as(sql)
        .bind(workspace)
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| fail("writing projects and settled days", &e))?;
    Ok(Taken {
        found,
        created,
        already_there: found - created,
    })
}
