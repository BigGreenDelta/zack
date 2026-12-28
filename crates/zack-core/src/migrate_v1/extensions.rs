//! The second migration chain in extended v1 databases. See docs/V1_EXTENSIONS.md.
//! Only exact names are recognised. Use the original primary keys for replay, including
//! reservations and joins that have no id column.
use super::{
    Mapper, MigrationReport, Source, archive, derived, digest, fail, key, object, time, uuid,
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::{HashMap, HashSet};
use zack_proto::{Id, Ref};

const ARCHIVE: &[(&str, &[&str])] = &[
    ("ours_agent_alias", &["handle"]),
    ("ours_agent_project", &["agent_id", "project_id"]),
    ("ours_agent_rules", &["id"]),
    ("ours_agent_set", &["agent_id"]),
    ("ours_chore", &["id"]),
    ("ours_chore_access", &["id"]),
    ("ours_chore_agent", &["agent_id"]),
    ("ours_chore_pick", &["id"]),
    ("ours_deleted_project", &["id"]),
    ("ours_file_ref", &["file_id", "source", "row_id"]),
    ("ours_group", &["id"]),
    ("ours_group_member", &["group_id", "actor_id"]),
    ("ours_group_project", &["group_id", "project_id"]),
    ("ours_inbox_setting", &["actor_id"]),
    ("ours_prefix_claim", &["prefix"]),
    ("ours_project_grouping", &["id"]),
    ("ours_project_prefix", &["id"]),
    ("ours_task_field", &["id"]),
    ("ours_task_field_value", &["id"]),
    ("ours_task_number", &["project_id", "task_id"]),
    ("ours_telegram_link", &["id"]),
];

const OMIT: &[&str] = &[
    "ours_connection_cli",
    "ours_line",
    "ours_line_agent",
    "ours_line_file",
    "ours_line_work",
    "ours_sign_in_name",
    "ours_telegram_code",
    "ours_text_draft",
    "ours_token_limit",
];

pub(super) fn known(table: &str) -> bool {
    ARCHIVE.iter().any(|(t, _)| *t == table) || OMIT.contains(&table)
}

type Rows = HashMap<&'static str, Vec<Value>>;

pub(super) async fn read(
    connection: &mut PgConnection,
    tables: &[String],
    values: &mut Rows,
    report: &mut MigrationReport,
) -> Result<(), String> {
    if !tables.iter().any(|t| known(t)) {
        return Ok(());
    }
    // A filtered source could hide a grant, an override or a number reservation.
    sqlx::query("SET LOCAL row_security = off")
        .execute(&mut *connection)
        .await
        .map_err(|e| fail("checking source visibility", &e))?;
    for &(table, _) in ARCHIVE {
        if !tables.iter().any(|t| t == table) {
            continue;
        }
        let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT to_jsonb(t) FROM {table} t"))
            .fetch_all(&mut *connection)
            .await
            .map_err(|e| fail(table, &e))?;
        let entry = report.tables.entry(table.into()).or_default();
        entry.destination = Some("legacy_records");
        entry.read = rows.len() as u64;
        values.insert(table, rows);
    }
    for &table in OMIT {
        if tables.iter().any(|t| t == table) {
            let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
                .fetch_one(&mut *connection)
                .await
                .map_err(|e| fail(table, &e))?;
            report.excluded.insert(table.into(), n.unsigned_abs());
        }
    }
    if tables.iter().any(|t| t == "ours_token_limit") {
        let ids = sqlx::query_scalar("SELECT to_jsonb(token_id) FROM ours_token_limit")
            .fetch_all(connection)
            .await
            .map_err(|e| fail("ours_token_limit", &e))?;
        values.insert("ours_token_limit", ids);
    }
    Ok(())
}

pub(super) fn prepare(values: &mut Rows, report: &mut MigrationReport) -> Result<(), String> {
    // Never turn a temporary, restricted credential into a normal v2 token.
    if let Some(ids) = values.remove("ours_token_limit")
        && let Some(tokens) = values.get_mut("api_token")
    {
        tokens.retain(|t| {
            if ids.contains(&t["id"]) {
                report.skip("api_token", "limited v1 tokens stay behind");
                return false;
            }
            true
        });
    }
    // v1 creates this singleton on first vault use. A restored copy without a vault
    // must choose the same workspace on every run. Never invent an encryption identity.
    if values.contains_key("ours_group")
        && values.get("key_workspace").is_some_and(Vec::is_empty)
        && values.get("key_version").is_none_or(Vec::is_empty)
    {
        let first = values["actor"]
            .iter()
            .filter(|a| a["kind"] == "human" && a["role"] == "owner")
            .min_by_key(|a| (time(a, "created_at"), uuid(a, "id")))
            .and_then(|a| uuid(a, "id"))
            .ok_or("the v1 database has no workspace identity or owner")?;
        let identity = derived(first, "v1", "unused vault");
        values.insert("key_workspace", vec![json!({"identity":identity})]);
        report.note("unused vault: workspace identity derived from the first owner");
    }
    Ok(())
}

/// V2 projects, labels and proposals are shared. Making just the page or issue private
/// cannot reproduce v1 project boundaries. Check even when importing contacts alone.
pub(super) fn check_access(source: &Source, report: &mut MigrationReport) -> Result<(), String> {
    if !source.tables.iter().any(|t| known(t)) {
        return Ok(());
    }
    for table in [
        "ours_group_project",
        "ours_agent_set",
        "ours_agent_project",
        "ours_token_limit",
    ] {
        if !source.tables.contains(table) {
            report.block(table, "", "cannot verify access without this table");
        }
    }
    let projects = source.rows("project");
    let mut open = HashSet::new();
    for project in projects {
        let id = key(project)?;
        // acl.chain in v1 stops after ten ancestors. Group rules replace the
        // entire parent level. An agent's own project list inherits separately.
        let mut chain = vec![id];
        let mut parent = uuid(project, "parent_id");
        while let Some(p) = parent
            && chain.len() <= 10
        {
            if chain.contains(&p) {
                report.block("project", &id.to_string(), "cyclic project hierarchy");
                break;
            }
            chain.push(p);
            parent = projects
                .iter()
                .find(|r| uuid(r, "id") == Some(p))
                .and_then(|r| uuid(r, "parent_id"));
        }
        let grants = source.rows("ours_group_project");
        let level = chain
            .iter()
            .find(|p| grants.iter().any(|r| uuid(r, "project_id") == Some(**p)));
        let everyone = level.is_some_and(|p| {
            grants.iter().any(|r| {
                uuid(r, "project_id") == Some(*p)
                    && r["group_id"] == "00000000-0000-4000-8000-000000000005"
                    && matches!(r["level"].as_str(), Some("view" | "edit"))
            })
        });
        let agents = source.rows("ours_agent_set").iter().all(|agent| {
            source.rows("ours_agent_project").iter().any(|grant| {
                grant["agent_id"] == agent["agent_id"]
                    && uuid(grant, "project_id").is_some_and(|p| chain.contains(&p))
                    && matches!(grant["level"].as_str(), Some("view" | "edit"))
            })
        });
        if everyone && agents {
            open.insert(id);
        } else {
            let why = if everyone {
                "hidden from a limited agent"
            } else {
                "not shared with Everyone"
            };
            report.block("project", &id.to_string(), why);
        }
    }
    let mut hidden = HashSet::<Id>::new();
    for table in ["doc", "task", "comment"] {
        for row in source.rows(table) {
            let restricted = if table == "comment" {
                uuid(row, "task_id").is_some_and(|t| hidden.contains(&t))
            } else {
                uuid(row, "project_id").is_some_and(|p| !open.contains(&p))
            };
            if restricted {
                let id = key(row)?;
                if table == "task" {
                    hidden.insert(id);
                }
                report.block(table, &id.to_string(), "restricted project audience");
            }
        }
    }
    Ok(())
}

pub(super) fn map(mapper: &mut Mapper<'_>) -> Result<(), String> {
    if mapper.source.tables.contains("ours_task_number") {
        aliases(mapper)?;
    }
    for &(table, fields) in ARCHIVE {
        for row in mapper.source.rows(table) {
            let parts: Vec<_> = fields.iter().map(|f| &row[*f]).collect();
            if parts.iter().any(|v| v.is_null()) {
                return Err(format!("{table} has an incomplete primary key"));
            }
            // Never echo a handle or another natural key in diagnostics.
            let name = hex::encode(digest(&json!(parts)));
            let id = derived(mapper.workspace, table, &name);
            let reader = match table {
                "ours_inbox_setting" | "ours_telegram_link" => Some("actor_id"),
                "ours_chore_access" => Some("person_id"),
                _ => None,
            };
            let person = reader
                .map(|field| {
                    mapper
                        .human(uuid(row, field))
                        .ok_or_else(|| format!("{table} has no known reader"))
                })
                .transpose()?;
            let mut data = row.clone();
            mapper.report.rest.removed_secrets += archive::scrub(&mut data);
            let record = json!({"id":id,"source_table":table,"source_id":name,
                "at":row["created_at"],"private_to":person,"data":data});
            mapper.push(
                table,
                row,
                name,
                "legacy_records",
                object("legacy_record", id),
                record,
            );
        }
    }
    Ok(())
}

/// Join reservations to *all* claims on the numbering project. A move keeps the
/// old reservation, and a rename keeps both claims, even after a project is gone.
fn aliases(mapper: &mut Mapper<'_>) -> Result<(), String> {
    let source = mapper.source;
    let tasks: HashMap<_, _> = mapper
        .items
        .iter()
        .filter(|item| item.source == "task")
        .filter_map(|item| Some((item.id.parse::<Id>().ok()?, item.target.clone())))
        .collect();
    let mut seen = HashSet::new();
    let mut add = |source: &'static str, name: String, target: &Ref| {
        if !seen.insert((source, name.clone())) {
            mapper.report.block(source, "", "ambiguous task alias");
            return;
        }
        let entry = mapper.report.tables.entry(source.into()).or_default();
        entry.read += 1;
        entry.destination = Some("migration_map");
        // The normal import receipt is the mapping. It also detects reassignment.
        mapper.push(
            source,
            &json!(target),
            name,
            "migration_map",
            target.clone(),
            Value::Null,
        );
    };
    for task in source.rows("task") {
        if let Some(target) = tasks.get(&key(task)?) {
            let number = task["num"].to_string();
            add("task#key", format!("Z-{number}"), target);
            add("task#number", number, target);
        }
    }
    for row in source.rows("ours_task_number") {
        let task = uuid(row, "task_id").ok_or("invalid task reservation")?;
        let Some(target) = tasks.get(&task) else {
            // Deleted tasks still own their numbers in the archive.
            continue;
        };
        let number = row["number"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or("invalid task number")?;
        let mut found = false;
        for claim in source
            .rows("ours_prefix_claim")
            .iter()
            .filter(|r| r["project_id"] == row["project_id"])
        {
            let prefix = claim["prefix"].as_str().ok_or("missing prefix")?;
            add("task#key", format!("{prefix}-{number}"), target);
            found = true;
        }
        if !found {
            return Err(format!("task {task} has a number without a prefix claim"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zack_proto::Id;

    #[test]
    fn no_token_promotion_or_identity_guess_for_encrypted_data() {
        let mut report = MigrationReport::default();
        let mut rows = Rows::from([
            ("ours_group", vec![]),
            ("ours_token_limit", vec![json!(1)]),
            ("api_token", vec![json!({"id":1}), json!({"id":2})]),
            (
                "actor",
                vec![json!({"id":Id::new_v4(),"kind":"human","role":"owner"})],
            ),
            ("key_workspace", vec![]),
            ("key_version", vec![json!({})]),
        ]);
        prepare(&mut rows, &mut report).unwrap();
        assert_eq!(rows["api_token"], [json!({"id":2})]);
        assert_eq!(report.tables["api_token"].skipped, 1);
        assert!(rows["key_workspace"].is_empty());
        rows.remove("key_version");
        let mut copy = rows.clone();
        prepare(&mut rows, &mut report).unwrap();
        prepare(&mut copy, &mut report).unwrap();
        assert!(uuid(&rows["key_workspace"][0], "identity").is_some());
        assert_eq!(rows["key_workspace"], copy["key_workspace"]);
    }

    #[test]
    fn only_the_thirty_known_tables_are_accepted() {
        let all: std::collections::HashSet<_> = ARCHIVE
            .iter()
            .map(|(t, _)| *t)
            .chain(OMIT.iter().copied())
            .collect();
        assert_eq!(all.len(), 30);
        assert_eq!(all.len(), ARCHIVE.len() + OMIT.len());
        assert!(!known("ours_future"));
    }
}
