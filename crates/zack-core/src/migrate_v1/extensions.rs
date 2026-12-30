//! The second migration chain in extended v1 databases.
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
    if report
        .excluded
        .get("ours_text_draft")
        .is_some_and(|&n| n > 0)
    {
        // Only the target leaves the source database. Older schemas have
        // fewer kinds, so select the matching column by name.
        let drafts: Vec<(String, Id)> = sqlx::query_as(
            "SELECT kind, (to_jsonb(d)->>(CASE WHEN kind='page' THEN 'doc_id' ELSE kind||'_id' END))::uuid
             FROM ours_text_draft d",
        )
        .fetch_all(&mut *connection)
        .await
        .map_err(|e| fail("ours_text_draft", &e))?;
        for (kind, id) in drafts {
            report.note(&format!("unpublished draft for {kind} {id} stays in v1"));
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
    for table in ["ours_project_prefix", "ours_prefix_claim"] {
        if let Some(rows) = values.get_mut(table) {
            for row in rows {
                if let Some(prefix) = row["prefix"].as_str() {
                    row["prefix"] = json!(prefix.to_ascii_uppercase());
                }
            }
        }
    }
    // v1 creates this singleton on first vault use. A restored copy without a vault
    // must choose the same workspace on every run. Never invent an encryption identity.
    if values.contains_key("ours_group")
        && values.get("key_workspace").is_some_and(Vec::is_empty)
        && values.get("key_version").is_none_or(Vec::is_empty)
    {
        let identity =
            unused_vault(values).ok_or("the v1 database has no workspace identity or owner")?;
        values.insert("key_workspace", vec![json!({"identity":identity})]);
        report.note("unused vault: workspace identity derived from the first owner");
    }
    Ok(())
}

fn unused_vault(values: &Rows) -> Option<Id> {
    let first = values
        .get("actor")?
        .iter()
        .filter(|a| a["kind"] == "human" && a["role"] == "owner")
        .min_by_key(|a| (time(a, "created_at"), uuid(a, "id")))
        .and_then(|a| uuid(a, "id"))?;
    Some(derived(first, "v1", "unused vault"))
}

/// First vault use creates a random identity in v1. Do not import that copy
/// beside a previous import that had to derive its workspace ID.
pub(super) async fn check_workspace(
    source: &Source,
    target: Option<&sqlx::PgPool>,
    report: &mut MigrationReport,
) -> Result<(), String> {
    if source.tables.contains("ours_group")
        && let Some(pool) = target
        && let Some(previous) = unused_vault(&source.values)
        && previous != report.workspace
    {
        let what = "checking for imports before first vault use";
        let mut tx = pool.begin().await.map_err(|e| fail(what, &e))?;
        super::scope_tx(&mut tx, previous, None)
            .await
            .map_err(super::code(what))?;
        let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM workspaces WHERE id=$1)")
            .bind(previous)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| fail(what, &e))?;
        if found {
            report.block(
                "workspace",
                &previous.to_string(),
                "already imported before first vault use, refusing to create a second workspace",
            );
        }
    }
    Ok(())
}

const EVERYONE: Id = uuid::uuid!("00000000-0000-4000-8000-000000000005");

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    None,
    View,
    Edit,
}

fn level(grant: &Value) -> Level {
    match grant["level"].as_str() {
        // V2 has no project administration level. Admin already includes edit.
        Some("edit" | "admin") => Level::Edit,
        Some("view") => Level::View,
        _ => Level::None,
    }
}

// acl.chain stops after ten ancestors. A deleted parent still carries settings.
fn chain(source: &Source, id: Id) -> Vec<Id> {
    std::iter::successors(Some(id), |p| {
        source
            .rows("project")
            .iter()
            .chain(source.rows("ours_deleted_project"))
            .find(|r| uuid(r, "id") == Some(*p))
            .and_then(|r| uuid(r, "parent_id"))
    })
    .take(11)
    .collect()
}

// The first level with any settings replaces all parent grants.
fn grants(source: &Source, chain: &[Id]) -> HashMap<Id, Level> {
    for &id in chain {
        let settings: HashMap<_, _> = source
            .rows("ours_group_project")
            .iter()
            .filter(|r| uuid(r, "project_id") == Some(id))
            .filter_map(|r| Some((uuid(r, "group_id")?, level(r))))
            .collect();
        if !settings.is_empty() {
            return settings;
        }
    }
    HashMap::new()
}

/// V1 keeps a deleted project's grants and parent for its event history.
pub(super) fn restricted_history(source: &Source) -> HashSet<Id> {
    let mut deleted: HashSet<_> = source
        .rows("ours_deleted_project")
        .iter()
        .filter_map(|r| uuid(r, "id"))
        .filter(|&id| {
            !source
                .rows("project")
                .iter()
                .any(|p| uuid(p, "id") == Some(id))
        })
        .filter(|&id| grants(source, &chain(source, id)).get(&EVERYONE) != Some(&Level::Edit))
        .collect();
    if !deleted.is_empty() {
        // V1 marks history whose project can no longer be identified with this ID.
        deleted.insert(Id::nil());
    }
    deleted
}

pub(super) struct Actor {
    id: Id,
    agent: bool,
    owner: bool,
    groups: Vec<Id>,
    // No list inherits everything. An empty list grants nothing.
    limits: Option<HashMap<Id, Level>>,
}

impl Actor {
    fn access(&self, settings: &HashMap<Id, Level>, chain: &[Id]) -> Level {
        let person = if self.owner {
            Level::Edit
        } else {
            self.groups
                .iter()
                .filter_map(|g| settings.get(g))
                .copied()
                .max()
                .unwrap_or(Level::None)
        };
        match &self.limits {
            None => person,
            Some(limits) => person.min(
                chain
                    .iter()
                    .find_map(|p| limits.get(p))
                    .copied()
                    .unwrap_or(Level::None),
            ),
        }
    }

    fn gain(&self, old: Level) -> Option<String> {
        let kind = if self.agent { "agent" } else { "person" };
        let from = match old {
            Level::None => "none",
            Level::View => "view",
            Level::Edit => return None,
        };
        Some(format!("{kind} {} from {from} to edit", self.id))
    }
}

fn actors(mapper: &Mapper<'_>) -> Vec<Actor> {
    let source = mapper.source;
    let mut actors = Vec::new();
    for &id in &mapper.enabled {
        let person = mapper.owners[&id];
        let owner = source
            .rows("actor")
            .iter()
            .any(|r| uuid(r, "id") == Some(person) && r["role"] == "owner");
        let mut groups = vec![EVERYONE];
        groups.extend(
            source
                .rows("ours_group_member")
                .iter()
                .filter(|r| uuid(r, "actor_id") == Some(person))
                .filter_map(|r| uuid(r, "group_id")),
        );
        let limited = source
            .rows("ours_agent_set")
            .iter()
            .any(|r| uuid(r, "agent_id") == Some(id));
        let limits = limited.then(|| {
            source
                .rows("ours_agent_project")
                .iter()
                .filter(|r| uuid(r, "agent_id") == Some(id))
                .filter_map(|r| Some((uuid(r, "project_id")?, level(r))))
                .collect()
        });
        actors.push(Actor {
            id,
            agent: id != person,
            owner,
            groups,
            limits,
        });
    }
    actors.sort_by_key(|a| a.id);
    actors
}

#[derive(Default)]
struct Counts {
    tasks: usize,
    pages: usize,
    comments: usize,
}

impl Counts {
    fn summary(&self) -> String {
        let count = |n, noun| format!("{n} {noun}{}", if n == 1 { "" } else { "s" });
        format!(
            "{}, {}, {}",
            count(self.tasks, "task"),
            count(self.pages, "page"),
            count(self.comments, "comment")
        )
    }
}

fn project_counts(source: &Source) -> Result<HashMap<Id, Counts>, String> {
    let mut counts: HashMap<Id, Counts> = HashMap::new();
    let mut projects = HashMap::new();
    for task in source.rows("task") {
        if let Some(p) = uuid(task, "project_id") {
            counts.entry(p).or_default().tasks += 1;
            projects.insert(key(task)?, p);
        }
    }
    for doc in source.rows("doc") {
        if let Some(p) = uuid(doc, "project_id") {
            counts.entry(p).or_default().pages += 1;
        }
    }
    for comment in source.rows("comment") {
        if let Some(&p) = uuid(comment, "task_id").and_then(|t| projects.get(&t)) {
            counts.entry(p).or_default().comments += 1;
        }
    }
    Ok(counts)
}

fn warn_settings(report: &mut MigrationReport, people: impl Iterator<Item = Id>) {
    if people.collect::<HashSet<_>>().len() > 1 {
        report.notes.insert(
            "Members with Edit in v1 can rename and archive projects in v2".into(),
            1,
        );
    }
}

/// V2 shares projects with every enabled actor. Even agents that need approval
/// to commit work can comment. Check even when importing contacts alone.
pub(super) fn check_access(mapper: &mut Mapper<'_>) -> Result<Vec<Actor>, String> {
    let source = mapper.source;
    if !source.tables.iter().any(|t| known(t)) {
        return Ok(Vec::new());
    }
    let actors = actors(mapper);
    let report = &mut *mapper.report;
    warn_settings(report, actors.iter().filter(|a| !a.agent).map(|a| a.id));
    for table in [
        "ours_group_member",
        "ours_group_project",
        "ours_agent_set",
        "ours_agent_project",
        "ours_token_limit",
    ] {
        if !source.tables.contains(table) {
            report.block(table, "", "cannot verify access without this table");
        }
    }
    // acl.outside allows agents with their own lists to read but not write here.
    let outside: Vec<_> = actors
        .iter()
        .filter(|a| a.limits.is_some())
        .filter_map(|a| a.gain(Level::View))
        .collect();
    if !outside.is_empty() {
        report
            .blockers
            .push(format!("outside projects: {}", outside.join(", ")));
    }
    check_projects(source, report, &actors, None)?;
    Ok(actors)
}

fn check_projects(
    source: &Source,
    report: &mut MigrationReport,
    actors: &[Actor],
    touched: Option<&HashSet<Id>>,
) -> Result<(), String> {
    let mut counts = project_counts(source)?;
    for project in source.rows("project") {
        let id = key(project)?;
        if touched.is_some_and(|projects| !projects.contains(&id)) {
            continue;
        }
        let chain = chain(source, id);
        let settings = grants(source, &chain);
        let gains: Vec<_> = actors
            .iter()
            .filter_map(|a| a.gain(a.access(&settings, &chain)))
            .collect();
        let summary = counts.remove(&id).unwrap_or_default().summary();
        let warning = format!(
            "project {id}: {summary}. People invited later will be able to see and edit this project"
        );
        if !gains.is_empty() {
            report.notes.remove(&warning);
            let prefix = format!("project {id}: {summary}. ");
            if let Some(line) = report
                .blockers
                .iter_mut()
                .find(|line| line.starts_with(&prefix))
            {
                line.push_str(&format!(", {}", gains.join(", ")));
                continue;
            }
            report.block(
                "project",
                &id.to_string(),
                &format!("{summary}. {}", gains.join(", ")),
            );
        } else if touched.is_none() && settings.get(&EVERYONE) != Some(&Level::Edit) {
            report.note(&warning);
        }
    }
    Ok(())
}

// Only new rows expose more content. Follow comments and notes back to their
// source project even when their issue or contact was imported on an earlier run.
fn new_projects(source: &Source, fresh: &[super::Item]) -> HashSet<Id> {
    let mut projects = HashSet::new();
    let mut parents = HashSet::new();
    for item in fresh.iter().filter(|i| !i.table.is_empty()) {
        let row = &item.row;
        if item.table == "projects" {
            projects.extend(uuid(row, "id"));
        }
        projects.extend(uuid(row, "project_id"));
        projects.extend(uuid(&row["frozen_input"]["fields"], "project"));
        for (table, field) in [
            ("task", "issue_id"),
            ("doc", "page_id"),
            ("crm_contact", "contact_id"),
        ] {
            parents.extend(uuid(row, field).map(|id| (table, id)));
        }
        if matches!(item.source, "timeline_entry" | "timeline#details") {
            parents.extend(uuid(row, "id").map(|id| ("timeline_entry", id)));
        }
        if item.table == "issue_relations" {
            for field in ["from_id", "to_id"] {
                parents.extend(uuid(row, field).map(|id| ("task", id)));
            }
        }
    }
    for table in ["timeline_entry", "task", "doc", "crm_contact"] {
        for row in source.rows(table) {
            if uuid(row, "id").is_some_and(|id| parents.contains(&(table, id))) {
                projects.extend(uuid(row, "project_id"));
                if table == "timeline_entry" {
                    parents.extend(uuid(row, "task_id").map(|id| ("task", id)));
                }
            }
        }
    }
    projects
}

pub(super) async fn check_target(
    tx: &mut crate::Tx<'_>,
    report: &mut MigrationReport,
    plan: &super::rest::Plan<'_>,
    fresh: &[super::Item],
) -> Result<(), String> {
    let source = plan.archive.source;
    if !source.tables.iter().any(|t| known(t)) {
        return Ok(());
    }
    let target: Vec<(Id, Id, bool)> = sqlx::query_as(
        "SELECT a.id,p.id,p.role='owner' FROM actors a JOIN actors p
         ON p.workspace_id=a.workspace_id AND p.id=coalesce(a.owner_id,a.id)
         WHERE a.workspace_id=$1 AND a.enabled AND a.archived_at IS NULL ORDER BY a.id",
    )
    .bind(report.workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| fail("reading enabled workspace actors", &e))?;
    let people = plan.actors.iter().filter(|a| !a.agent).map(|a| a.id);
    let invited = target
        .iter()
        .filter(|(id, person, _)| id == person)
        .map(|&(id, _, _)| id);
    warn_settings(report, people.chain(invited));
    let mut extra = Vec::new();
    for (id, person, owner) in target {
        if owner || plan.actors.iter().any(|a| a.id == id) {
            continue;
        }
        // A disabled v1 person has no active memberships. New agents follow
        // their person, including any groups that person still has in v1.
        let human = plan.actors.iter().find(|a| a.id == person);
        extra.push(Actor {
            id,
            agent: id != person,
            owner: human.is_some_and(|a| a.owner),
            groups: human.map_or_else(|| vec![EVERYONE], |a| a.groups.clone()),
            limits: None,
        });
    }
    if extra.is_empty() {
        return Ok(());
    }
    let touched = new_projects(source, fresh);
    check_projects(source, report, &extra, Some(&touched))
}

pub(super) fn map(mapper: &mut Mapper<'_>) -> Result<(), String> {
    // Only an explicit choice to keep tasks carries over. Remember it like any other imported row
    // so a later change in this workspace wins on a repeat.
    for row in mapper.source.rows("ours_task_expiry") {
        let entry = mapper
            .report
            .tables
            .entry("ours_task_expiry".into())
            .or_default();
        entry.destination = Some("workspace_parts");
        if row["never"] == true {
            mapper.push(
                "ours_task_expiry",
                row,
                key(row)?,
                "workspace_parts",
                object("workspace_parts", mapper.workspace),
                json!({}),
            );
        } else {
            entry.skipped += 1;
        }
    }
    for (project, keys) in project_keys(mapper.source)? {
        if let Err(reason) =
            super::issue_keys::validate_issue_prefixes(keys.current, &keys.previous)
        {
            mapper.report.block("project", &project.to_string(), reason);
        }
    }
    if mapper.source.tables.contains("ours_task_number") || !mapper.drafts.is_empty() {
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
            // Wiki jobs name only pages. Their serialized prompts and answers can
            // include private evidence without any reference back to the chat.
            if table == "ours_chore"
                && !mapper.chats.ids.is_empty()
                && (row["subject"]["kind"] == "wiki"
                    || mapper.chats.citation(&row["subject"]).is_some())
            {
                data["request"] = Value::Null;
                data["answer"] = Value::Null;
                data["reason"] = Value::Null;
            }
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
    let mut missing = vec![];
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
            missing.push(task);
        }
    }
    for task in missing {
        mapper
            .report
            .block("task", &task.to_string(), "a number has no prefix claim");
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct ProjectKeys<'a> {
    pub(super) current: Option<&'a str>,
    pub(super) previous: Vec<String>,
    pub(super) numbers: Vec<(Id, u32)>,
}

fn project_keys(
    source: &Source,
) -> Result<std::collections::BTreeMap<Id, ProjectKeys<'_>>, String> {
    let mut keys = std::collections::BTreeMap::new();
    if !source.tables.contains("ours_task_number") {
        return Ok(keys);
    }
    for row in source.rows("project") {
        keys.insert(key(row)?, ProjectKeys::default());
    }
    for row in source.rows("ours_project_prefix") {
        let project = uuid(row, "project_id").ok_or("missing prefix owner")?;
        let prefix = super::text(row, "prefix").ok_or("missing prefix")?;
        if let Some(live) = keys.get_mut(&project) {
            live.current = Some(prefix);
        } else {
            keys.entry(project)
                .or_default()
                .previous
                .push(prefix.to_owned());
        }
    }
    for row in source.rows("ours_prefix_claim") {
        let project = uuid(row, "project_id").ok_or("missing prefix owner")?;
        let prefix = super::text(row, "prefix").ok_or("missing prefix")?;
        let entry = keys.entry(project).or_default();
        if entry.current != Some(prefix) && !entry.previous.iter().any(|p| p == prefix) {
            entry.previous.push(prefix.to_owned());
        }
    }
    for row in source.rows("ours_task_number") {
        let project = uuid(row, "project_id").ok_or("missing numbering project")?;
        let issue = uuid(row, "task_id").ok_or("missing reservation owner")?;
        let number = row["number"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or("invalid v1 number")?;
        keys.entry(project)
            .or_default()
            .numbers
            .push((issue, number));
    }
    Ok(keys)
}

/// Compare both directions before writing. Reservations for deleted issues
/// have no issue or spelling to compare in migration_map.
pub(super) async fn conflicts(
    tx: &mut crate::Tx<'_>,
    report: &mut MigrationReport,
    source: &Source,
) -> Result<(), String> {
    if !source.tables.contains("ours_task_number") {
        return Ok(());
    }
    let ws = report.workspace;
    let problem = |e: sqlx::Error| fail("checking reserved project keys", &e);
    let existing: Vec<(Id, Id, i64)> =
        sqlx::query_as("SELECT project_id,issue_id,number FROM issue_keys WHERE workspace_id=$1")
            .bind(ws)
            .fetch_all(&mut **tx)
            .await
            .map_err(problem)?;
    let mut issues = HashMap::new();
    let mut numbers = HashMap::new();
    for (project, issue, n) in existing {
        issues.insert((project, issue), n);
        numbers.insert((project, n), issue);
    }
    let mut prefixes: HashMap<String, Id> =
        sqlx::query_as("SELECT prefix,project_id FROM project_prefixes WHERE workspace_id=$1")
            .bind(ws)
            .fetch_all(&mut **tx)
            .await
            .map_err(problem)?
            .into_iter()
            .collect();
    for (project, keys) in project_keys(source)? {
        for (issue, n) in keys.numbers {
            let n = i64::from(n);
            if issues
                .insert((project, issue), n)
                .is_some_and(|old| old != n)
                || numbers
                    .insert((project, n), issue)
                    .is_some_and(|old| old != issue)
            {
                report.block(
                    "project",
                    &project.to_string(),
                    &format!("number {n} conflicts with an existing reservation"),
                );
            }
        }
        for prefix in keys
            .current
            .into_iter()
            .chain(keys.previous.iter().map(String::as_str))
        {
            if prefixes
                .insert(prefix.to_owned(), project)
                .is_some_and(|old| old != project)
            {
                report.block(
                    "project",
                    &project.to_string(),
                    "a prefix is reserved by another project",
                );
            }
        }
    }
    Ok(())
}

pub(super) async fn restore_keys(
    tx: &mut crate::Tx<'_>,
    workspace: Id,
    source: &Source,
) -> Result<u64, String> {
    super::issue_keys::restore(tx, workspace, project_keys(source)?).await
}

/// Only the current version has a check in v1. An automatic fact scan
/// does not say a person checked the page.
pub(super) fn review(doc: &Value, mapper: &mut Mapper<'_>) -> Value {
    let checked_at = time(doc, "verified_at");
    let checked_by = uuid(doc, "verified_by").filter(|id| mapper.owners.contains_key(id));
    if !doc["verified_by"].is_null() && checked_by.is_none() {
        mapper
            .report
            .note("page checkers known only to the archive");
    }
    let anchor = checked_at
        .or_else(|| time(doc, "stand_updated_at"))
        .or_else(|| time(doc, "updated_at"));
    let due = !doc["stale_flagged_at"].is_null()
        || super::text(doc, "fact_flag").is_some()
        || anchor
            .zip(doc["verify_every_days"].as_i64())
            .is_some_and(|(at, days)| {
                mapper.source.now.signed_duration_since(at).num_days() >= days
            });
    let fixed = doc["fixed"] == true;
    if !fixed && !due && checked_at.is_none() && checked_by.is_none() {
        return Value::Null;
    }
    json!(zack_proto::PageReview {
        checked_at,
        checked_by,
        fixed,
        due
    })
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
