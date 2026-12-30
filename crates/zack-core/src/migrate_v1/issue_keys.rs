//! Project numbers from a previous installation.
use super::{extensions::ProjectKeys, fail};
use crate::Tx;
use std::collections::{BTreeMap, BTreeSet};
use zack_proto::{Id, valid_issue_prefix};

/// Dry runs can report this reason with the source project id, without writing anything.
pub(super) fn validate_issue_prefixes(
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

pub(super) async fn restore(
    tx: &mut Tx<'_>,
    workspace: Id,
    keys: BTreeMap<Id, ProjectKeys<'_>>,
) -> Result<u64, String> {
    let mut changed = 0;
    let mut revisit = BTreeSet::new();
    let mut activate = Vec::new();
    for (project, keys) in keys {
        let previous = keys.previous;
        let current = keys.current;
        for (issue, number) in keys.numbers {
            let added = sqlx::query(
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
            .map_err(|e| fail(&format!("reserving project {project} number {number}"), &e))?
            .rows_affected();
            changed += added;
            if added > 0 {
                revisit.insert(project);
            }
        }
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
            .map_err(|e| fail(&format!("reserving a prefix for project {project}"), &e))?
            .rows_affected();
            changed += added;
            if added > 0 {
                revisit.insert(project);
                if current == Some(prefix) {
                    activate.push((project, prefix.to_owned()));
                }
            }
        }
    }
    // Every reservation precedes the trigger that allocates missing numbers.
    for (project, prefix) in activate {
        sqlx::query(
            "UPDATE projects SET prefix=$3 WHERE workspace_id=$1 AND id=$2 AND prefix IS NULL",
        )
        .bind(workspace)
        .bind(project)
        .bind(prefix)
        .execute(&mut **tx)
        .await
        .map_err(|e| fail("setting the project prefix", &e))?;
    }
    for project in revisit {
        zack_memory::index::revisit_project_keys(tx, workspace, project)
            .await
            .map_err(super::code("indexing project keys"))?;
    }
    Ok(changed)
}
