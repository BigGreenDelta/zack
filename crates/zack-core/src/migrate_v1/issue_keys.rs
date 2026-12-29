//! Project numbers from a previous installation.
use crate::{Tx, access::db};
use zack_proto::{ErrorCode, Id};

/// Call once per project after inserting all issues, under the importer's workspace lock.
/// Supply mapped issue ids, including issues now in another project. Add the returned
/// count to the import so it records the change and refreshes replicas. On any error
/// roll back the import. Exact repeats leave both newer names and numbers alone.
pub async fn import_issue_keys(
    tx: &mut Tx<'_>,
    workspace: Id,
    project: Id,
    current: Option<&str>,
    previous: &[String],
    numbers: &[(Id, u32)],
) -> Result<u64, ErrorCode> {
    let mut changed = 0;
    // Insert exact pairs only. A different issue with this number, or a different
    // number for this issue in the same project, fails the unique constraint.
    for &(issue, number) in numbers {
        changed += sqlx::query(
            "INSERT INTO issue_keys(workspace_id,project_id,issue_id,number)
             SELECT $1,$2,$3,$4 WHERE NOT EXISTS(SELECT FROM issue_keys
                WHERE workspace_id=$1 AND project_id=$2 AND issue_id=$3 AND number=$4)",
        )
        .bind(workspace)
        .bind(project)
        .bind(issue)
        .bind(i64::from(number))
        .execute(&mut **tx)
        .await
        .map_err(db)?
        .rows_affected();
    }
    // Choose the current prefix last, so automatic numbering starts above the import.
    for prefix in current
        .into_iter()
        .chain(previous.iter().map(String::as_str))
    {
        let added = sqlx::query(
            "INSERT INTO project_prefixes(workspace_id,project_id,prefix)
             SELECT $1,$2,$3 WHERE NOT EXISTS(SELECT FROM project_prefixes
                WHERE workspace_id=$1 AND project_id=$2 AND prefix=$3)",
        )
        .bind(workspace)
        .bind(project)
        .bind(prefix)
        .execute(&mut **tx)
        .await
        .map_err(db)?
        .rows_affected();
        changed += added;
        if added > 0 && current == Some(prefix) {
            sqlx::query(
                "UPDATE projects SET prefix=$3 WHERE workspace_id=$1 AND id=$2 AND prefix IS NULL",
            )
            .bind(workspace)
            .bind(project)
            .bind(prefix)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        }
    }
    if changed > 0 {
        zack_memory::index::revisit_project_keys(tx, workspace, project).await?;
    }
    Ok(changed)
}
