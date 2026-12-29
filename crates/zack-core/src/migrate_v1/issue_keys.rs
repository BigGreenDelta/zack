//! Project numbers from a previous installation.
use crate::{Tx, access::db};
use zack_proto::{ErrorCode, Id, valid_issue_prefix};

/// Dry runs can report this reason with the source project id, without writing anything.
pub fn validate_issue_prefixes(
    current: Option<&str>,
    previous: &[String],
) -> Result<(), &'static str> {
    for prefix in current
        .into_iter()
        .chain(previous.iter().map(String::as_str))
    {
        if matches!(prefix, "Z" | "ZCK") {
            return Err("Z and ZCK are reserved issue prefixes");
        }
        if !valid_issue_prefix(prefix) {
            return Err(
                "issue prefixes need 2 to 10 uppercase ASCII letters or digits, starting with a letter",
            );
        }
    }
    Ok(())
}

/// Under the workspace lock, insert new projects without prefixes, then call once
/// per project before inserting issues, even on repeat imports. For deleted projects
/// pass None and all claims as previous. Include stable ids for drafts, deleted
/// issues and issues now in another project. Add the returned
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
    restore(tx, workspace, project, current, previous, numbers)
        .await
        .map_err(|(code, _)| code)
}

pub(super) async fn restore(
    tx: &mut Tx<'_>,
    workspace: Id,
    project: Id,
    current: Option<&str>,
    previous: &[String],
    numbers: &[(Id, u32)],
) -> Result<u64, (ErrorCode, Option<u32>)> {
    validate_issue_prefixes(current, previous).map_err(|_| (ErrorCode::InvalidInput, None))?;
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
        .map_err(|e| (db(e), Some(number)))?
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
        .map_err(|e| (db(e), None))?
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
            .map_err(|e| (db(e), None))?;
        }
    }
    if changed > 0 {
        zack_memory::index::revisit_project_keys(tx, workspace, project)
            .await
            .map_err(|e| (e, None))?;
    }
    Ok(changed)
}
