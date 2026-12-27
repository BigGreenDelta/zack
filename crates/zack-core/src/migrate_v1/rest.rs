//! What v2 keeps in another shape than v1: done dates, resolved marks, the page hierarchy, "verified
//! on", open questions and page suggestions. The import brings it along. For a workspace that an
//! earlier importer brought over, [`migrate_v1_rest`] adds it later, together with the archive.
//!
//! Everything here is additive. Each row is written once under an entry in `migration_map`, so a
//! second run changes nothing, and what somebody changed or deleted in v2 is left alone. The only
//! rows that change are old versions, names and facts of the import, and only who may read them.

use super::history::Shown;
use super::{
    Item, Mapper, MigrationReport, archive, code, compile, derived, digest, fail, insert, list,
    open, text, time, uuid,
};
use crate::access::{object, scope_tx};
use crate::sync::{Audience, Frame, Origin, bump_epoch, next_seq};
use chrono::Duration;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use zack_proto::*;

const DONE: &str = "done dates";
const RESOLVED: &str = "resolved marks";
const HIERARCHY: &str = "page hierarchy";
const VERIFIED: &str = "verified dates";
const REQUESTS: &str = "open requests";
const SUGGESTIONS: &str = "page suggestions";

const ARCHIVED_PAGE: &str = "the page was already archived in v1";
const TOO_LARGE: &str = "the page would be larger than 256 KiB";

/// What happened to one kind of thing. The numbers add up to `found`.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Kind {
    pub found: u64,
    pub taken_over: u64,
    pub already_there: u64,
    /// Changed, archived or deleted in v2 since the import, so left alone.
    pub changed_in_v2: u64,
    /// Kept only in the archive, by reason.
    pub archive_only: BTreeMap<String, u64>,
}
/// Old rows of shared pages whose readers were corrected with the publish times of v1.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Readers {
    /// Written while the page was a draft, so back to its owner.
    pub withheld: u64,
    /// Held back by migration 0009, but published in v1.
    pub released: u64,
}
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Archived {
    pub found: u64,
    pub written: u64,
    pub already_there: u64,
}
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct RestReport {
    pub workspace: Id,
    pub dry_run: bool,
    /// True only after a commit, or when there was nothing left to do.
    pub applied: bool,
    pub kinds: BTreeMap<String, Kind>,
    pub readers: BTreeMap<String, Readers>,
    pub archive: BTreeMap<String, Archived>,
    /// Neither taken over nor archived: rows by reason and v1 table.
    pub not_possible: BTreeMap<String, BTreeMap<String, u64>>,
    /// Values in archived texts that looked like a token, a key or a password.
    pub removed_secrets: u64,
    pub blockers: Vec<String>,
}
impl RestReport {
    fn kind(&mut self, name: &str) -> &mut Kind {
        self.kinds.entry(name.into()).or_default()
    }
    pub(super) fn impossible(&mut self, reason: &str, table: &str, rows: u64) {
        *self
            .not_possible
            .entry(reason.into())
            .or_default()
            .entry(table.into())
            .or_default() += rows;
    }
    /// Rows this run wrote or changed.
    pub fn changes(&self) -> u64 {
        self.kinds.values().map(|k| k.taken_over).sum::<u64>()
            + self
                .readers
                .values()
                .map(|r| r.withheld + r.released)
                .sum::<u64>()
            + self.archive.values().map(|a| a.written).sum::<u64>()
    }
}

/// Who could read one imported row in v1.
pub(super) struct Verdict {
    pub table: &'static str,
    pub id: Id,
    pub shown: Shown,
}
/// What has to hold in v2 before a row may be added.
pub(super) enum Want {
    Issue(Id),
    Page(Id),
    Link {
        child: Id,
        parent: Id,
    },
    Request,
    /// The page as it was imported, with the suggested text.
    Text {
        page: Id,
        title: Option<String>,
        purpose: Option<&'static str>,
    },
    Never(&'static str),
}
pub(super) struct Extra {
    pub kind: &'static str,
    pub item: Item,
    pub want: Want,
}
pub(super) struct Plan<'a> {
    pub extras: Vec<Extra>,
    pub verdicts: Vec<Verdict>,
    pub archive: archive::Plan<'a>,
}
impl Plan<'_> {
    /// What a dry run without an imported workspace can say.
    pub fn outline(&self, report: &mut RestReport) {
        for extra in &self.extras {
            report.kind(extra.kind).found += 1;
        }
    }
}

fn day(time: Time) -> impl std::fmt::Display {
    time.format("%Y-%m-%d")
}

impl Mapper<'_> {
    fn extra(
        &mut self,
        kind: &'static str,
        (source, id): (&'static str, Id),
        from: &Value,
        (table, target): (&'static str, Ref),
        row: Value,
        want: Want,
    ) {
        let item = Item {
            source,
            id: id.to_string(),
            digest: digest(from),
            table,
            target,
            row,
        };
        self.extras.push(Extra { kind, item, want });
    }
    fn remark(
        &mut self,
        kind: &'static str,
        from: (&'static str, Id, &Value),
        (issue, author, at): (Id, Id, Time),
        body: String,
    ) {
        let (source, origin, row) = from;
        let id = derived(self.workspace, source, &origin.to_string());
        let comment = json!({"id":id,"created_at":at,"updated_at":at,"rev":1,"issue_id":issue,"author_id":author,"body":body});
        let target = ("comments", object("comment", id));
        self.extra(
            kind,
            (source, origin),
            row,
            target,
            comment,
            Want::Issue(issue),
        );
    }

    pub(super) fn done(&mut self, task: &Value, id: Id, person: Id) {
        let Some(at) = time(task, "done_at").filter(|_| task["status"] == "done") else {
            return;
        };
        let who = self.source.history.finished.get(&id).copied();
        let who = who
            .filter(|a| self.owners.contains_key(a))
            .unwrap_or(person);
        let body = format!("Done on {}. Carried over from Zack v1.", day(at));
        self.remark(DONE, ("task#done", id, task), (id, who, at), body);
    }
    pub(super) fn resolved(&mut self, comment: &Value, id: Id, issue: Id) {
        let Some(at) = time(comment, "resolved_at") else {
            return;
        };
        let author = uuid(comment, "author_id").unwrap_or(self.lead);
        let who = uuid(comment, "resolved_by").filter(|a| self.owners.contains_key(a));
        let handle = self.handles.get(&author).map_or("?", String::as_str);
        let written = time(comment, "created_at").unwrap_or(at);
        let body = format!(
            "Resolved on {}: the {} by @{handle} from {}. Carried over from Zack v1.",
            day(at),
            comment["kind"].as_str().unwrap_or("comment"),
            day(written)
        );
        let place = (issue, who.unwrap_or(author), at);
        self.remark(RESOLVED, ("comment#resolved", id, comment), place, body);
    }

    /// Where a page belongs, and when somebody last confirmed it.
    pub(super) fn placed(&mut self, doc: &Value, id: Id) {
        if let Some(parent) = uuid(doc, "parent_id") {
            let edge = derived(self.workspace, "doc#parent", &id.to_string());
            let target = ("memory_edges", object("page", id));
            let want = Want::Link { child: id, parent };
            let row = json!({"id":edge,"predicate":"part of"});
            self.extra(HIERARCHY, ("doc#parent", id), doc, target, row, want);
        }
        if let Some(at) = time(doc, "verified_at") {
            let who = uuid(doc, "verified_by")
                .or(uuid(doc, "updated_by"))
                .filter(|a| self.owners.contains_key(a))
                .unwrap_or(self.lead);
            let again = doc["verify_every_days"]
                .as_i64()
                .map(|n| format!(", to be checked again every {n} days"))
                .unwrap_or_default();
            let fact = derived(self.workspace, "doc#verified", &id.to_string());
            let row = json!({"id":fact,"created_at":at,"updated_at":at,"rev":1,"page_id":id,"author_id":who,"kind":"note",
                "text":format!("Verified on {}{again}. Carried over from Zack v1.",day(at)),
                "source_ref":object("page",id),"valid_from":at});
            let target = ("memory_facts", object("fact", fact));
            self.extra(
                VERIFIED,
                ("doc#verified", id),
                doc,
                target,
                row,
                Want::Page(id),
            );
        }
    }

    /// Questions nobody answered in time to v1's end. Everything else is history.
    pub(super) fn requests(&mut self) -> Result<(), String> {
        for r in self.source.rows("request") {
            let id = super::key(r)?;
            let question = &r["question"];
            let closed = ["answered_at", "stopped_at", "closed_at", "fallback_at"]
                .iter()
                .any(|f| !r[f].is_null());
            if closed || !question["withdrawal"].is_null() {
                continue;
            }
            let (asker, person) = (uuid(r, "requester_id"), uuid(r, "owner_id"));
            let deadline = time(r, "deadline");
            let active = |who: Option<Id>| who.is_some_and(|a| self.enabled.contains(&a));
            let session = ["handoff", "approval", "action", "prompt"]
                .iter()
                .any(|f| r[f].is_object());
            let want = if deadline.is_none_or(|d| d <= self.source.now) {
                Want::Never("its deadline has passed")
            } else if session {
                Want::Never("it belongs to a session of v1")
            } else if !active(asker) || !active(person) {
                Want::Never("the asker or the person asked is no longer active")
            } else if text(question, "question").is_none() {
                Want::Never("it has no question")
            } else {
                Want::Request
            };
            let mut asked = question["question"].as_str().unwrap_or_default().to_owned();
            for (field, name) in [
                ("activity", "Doing"),
                ("blocker", "Blocked by"),
                ("reason", "Why the recommendation"),
            ] {
                if let Some(value) = text(question, field) {
                    asked = format!("{asked}\n\n{name}: {value}");
                }
            }
            let options: Vec<&str> = list(question, "options")
                .filter(|o| !o.trim().is_empty())
                .collect();
            let recommended = text(question, "recommended").filter(|r| options.contains(r));
            let body = RequestBody::Ask {
                question: asked,
                options: (!options.is_empty())
                    .then(|| options.iter().map(|o| (*o).to_owned()).collect()),
                recommended: recommended.map(str::to_owned),
                fallback: text(question, "fallback").map(str::to_owned),
            };
            let issue = uuid(r, "task_id").filter(|t| self.imported.contains(t));
            let row = json!({"id":id,"created_at":r["created_at"],"updated_at":r["created_at"],"rev":1,"kind":"ask",
                "requester_id":asker,"target_id":person,"issue_id":issue,"state":"pending","body":body,"deadline":deadline});
            let target = ("requests", object("request", id));
            self.extra(REQUESTS, ("request", id), r, target, row, want);
        }
        Ok(())
    }

    /// A suggestion becomes the whole page with the suggested part in it, as v2 stores them.
    pub(super) fn suggestions(&mut self, pages: &HashSet<Id>) -> Result<(), String> {
        for s in self.source.rows("doc_suggestion") {
            if !s["resolved_at"].is_null() {
                continue;
            }
            let id = super::key(s)?;
            let page = uuid(s, "doc_id").filter(|d| pages.contains(d));
            let doc = page.and_then(|p| {
                let docs = self.source.rows("doc");
                docs.iter().find(|d| uuid(d, "id") == Some(p))
            });
            // `base` names the suggested fields and holds what they said at the time.
            let (mut next, mut stale, mut fields) = (doc.cloned().unwrap_or_default(), false, 0);
            for (old, new) in [
                ("title", "title"),
                ("bodyMd", "body_md"),
                ("standMd", "stand_md"),
                ("agentNotes", "agent_notes"),
                ("kind", "kind"),
            ] {
                let Some(before) = s["base"].get(old) else {
                    continue;
                };
                fields += 1;
                stale |= next[new] != *before;
                next[new] = s[new].clone();
            }
            let markdown = compile(&next);
            let reviewer =
                uuid(s, "recipient_id").filter(|r| self.enabled.contains(r) && self.is_human(*r));
            let want = match (page, doc) {
                (Some(page), Some(doc)) => {
                    if !doc["archived_at"].is_null() {
                        Want::Never(ARCHIVED_PAGE)
                    } else if !s["merge_doc_id"].is_null() {
                        Want::Never("v2 cannot merge two pages")
                    } else if fields == 0 {
                        Want::Never("it changes only what v2 has no field for")
                    } else if stale {
                        Want::Never("the page had already changed in v1")
                    } else if reviewer.is_none() {
                        Want::Never("the person who decides is no longer active")
                    } else if markdown.len() > 256 * 1024 {
                        Want::Never(TOO_LARGE)
                    } else {
                        Want::Text {
                            page,
                            title: s["base"]
                                .get("title")
                                .and_then(|_| text(s, "title"))
                                .map(|t| super::cut(t.trim(), 180)),
                            purpose: s["base"].get("kind").map(|_| match s["kind"].as_str() {
                                Some("playbook") => "procedure",
                                _ => "knowledge",
                            }),
                        }
                    }
                }
                _ => Want::Never("its page was not imported"),
            };
            let reviewer = reviewer.unwrap_or(self.lead);
            let author = uuid(s, "author_id");
            let handle = author
                .and_then(|a| self.handles.get(&a))
                .map_or("?", String::as_str);
            // v2 applies nothing for an author who left, so the reviewer stands in and the note says who it was.
            let active = author.filter(|a| self.enabled.contains(a));
            let note = format!(
                "Suggested by @{handle} in Zack v1.{}",
                text(s, "reason")
                    .map(|r| format!(" {}", super::cut(r, 3800)))
                    .unwrap_or_default()
            );
            let evidence =
                json!({"note":note,"source_ref":object("page",page.unwrap_or_default())});
            let row = json!({"id":id,"created_at":s["created_at"],"updated_at":s["created_at"],"rev":1,"kind":"suggestion",
                "target_id":page,"op":"page.save","frozen_input":{"markdown":markdown},"evidence":evidence,
                "author_id":active.unwrap_or(reviewer),"reviewer_id":reviewer,"state":"pending",
                "expires_at":self.source.now+Duration::hours(168)});
            let target = ("proposals", object("proposal", id));
            self.extra(SUGGESTIONS, ("doc_suggestion", id), s, target, row, want);
        }
        Ok(())
    }
    fn is_human(&self, actor: Id) -> bool {
        self.owners.get(&actor) == Some(&actor)
    }
}

/// Complete a workspace that was imported before. A dry run does the whole work and takes it back,
/// so its report is what a real run would do. Keys are not touched and none is needed.
pub async fn migrate_v1_rest(
    source_dsn: &str,
    pool: &PgPool,
    dry_run: bool,
) -> Result<RestReport, String> {
    let mut connection = super::connect(source_dsn).await?;
    let mut snapshot = open(&mut connection).await?;
    let mut read = MigrationReport::default();
    let source = super::read(&mut snapshot, &mut read).await?;
    let mapped = super::map(&source, &mut read, None)?;
    let workspace = read.workspace;
    let mut report = RestReport {
        workspace,
        dry_run,
        blockers: std::mem::take(&mut read.blockers),
        ..RestReport::default()
    };

    let what = "opening the workspace";
    let mut tx = pool.begin().await.map_err(|e| fail(what, &e))?;
    // Work waits for this transaction. It must not wait for somebody else's in turn.
    sqlx::query("SET LOCAL lock_timeout='15s'")
        .execute(&mut *tx)
        .await
        .map_err(|e| fail(what, &e))?;
    scope_tx(&mut tx, workspace, None)
        .await
        .map_err(code(what))?;
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(|e| fail(what, &e))?;
    let known: Vec<(String, String, Vec<u8>)> = sqlx::query_as(
        "SELECT source_table,source_id,digest FROM migration_map WHERE workspace_id=$1 AND source_instance=$2",
    )
    .bind(workspace)
    .bind(workspace.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| fail(what, &e))?;
    if known.is_empty() {
        return Err("this v1 workspace was never imported here, run migrate-v1 first".into());
    }
    // The texts and times below have to belong to the rows that were imported.
    let known: std::collections::HashMap<_, _> =
        known.into_iter().map(|(t, id, d)| ((t, id), d)).collect();
    let (mut other, mut missing) = (0_u64, 0_u64);
    for item in &mapped.items {
        match known.get(&(item.source.to_owned(), item.id.clone())) {
            Some(digest) if digest[..] == item.digest => {}
            Some(_) => other += 1,
            None => missing += 1,
        }
    }
    if other + missing > 0 {
        report.blockers.push(format!(
            "this is not the v1 copy that was imported: {other} rows differ and {missing} were never imported"
        ));
    }
    if !report.blockers.is_empty() {
        return Ok(report);
    }

    fill(&mut tx, &mut snapshot, workspace, mapped.plan, &mut report).await?;
    if dry_run {
        tx.rollback().await.map_err(|e| fail(what, &e))?;
        return Ok(report);
    }
    let changes = report.changes();
    if changes == 0 {
        tx.rollback().await.map_err(|e| fail(what, &e))?;
    } else {
        record(&mut tx, workspace, mapped.lead, changes).await?;
        tx.commit()
            .await
            .map_err(|e| fail("recording the import", &e))?;
    }
    report.applied = true;
    Ok(report)
}

/// One event for the whole import. Replicas start over, because rows of any age changed.
pub(super) async fn record(
    tx: &mut crate::Tx<'_>,
    workspace: Id,
    lead: Id,
    rows: u64,
) -> Result<(), String> {
    let finish = "recording the import";
    let subject = object("actor", lead);
    let change = Change {
        subject: subject.clone(),
        field: "imported".into(),
        before: None,
        after: Some(json!(rows)),
    };
    let mut frame = Frame::default();
    frame.event(
        "migrate.v1",
        vec![subject],
        vec![change],
        false,
        Audience::workspace(),
    );
    let origin = Origin {
        workspace,
        actor: lead,
        connection: None,
    };
    frame.stage(tx, origin).await.map_err(code(finish))?;
    next_seq(tx, workspace).await.map_err(code(finish))?;
    bump_epoch(tx, workspace).await.map_err(code(finish))
}

/// Everything of the plan that is not there yet. The caller holds the workspace lock.
pub(super) async fn fill(
    tx: &mut crate::Tx<'_>,
    snapshot: &mut PgConnection,
    workspace: Id,
    plan: Plan<'_>,
    report: &mut RestReport,
) -> Result<(), String> {
    readers(tx, workspace, &plan.verdicts, report).await?;
    let instance = workspace.to_string();
    let known: HashSet<(String, String)> = sqlx::query_as::<_, (String, String)>(
        "SELECT source_table,source_id FROM migration_map WHERE workspace_id=$1 AND source_instance=$2",
    )
    .bind(workspace)
    .bind(&instance)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| fail("reading earlier imports", &e))?
    .into_iter()
    .collect();
    for extra in plan.extras {
        let what = format!("{} {}", extra.item.source, extra.item.id);
        let outcome = if known.contains(&(extra.item.source.to_owned(), extra.item.id.clone())) {
            Outcome::There
        } else {
            add(tx, workspace, &extra)
                .await
                .map_err(|e| fail(&what, &e))?
        };
        let kind = report.kind(extra.kind);
        kind.found += 1;
        match outcome {
            Outcome::There => kind.already_there += 1,
            Outcome::Changed => kind.changed_in_v2 += 1,
            Outcome::Never(reason) => *kind.archive_only.entry(reason.into()).or_default() += 1,
            Outcome::Added(index) => {
                kind.taken_over += 1;
                super::remember(tx, workspace, &instance, &extra.item)
                    .await
                    .map_err(|e| fail(&what, &e))?;
                if let Some((entity, id)) = index {
                    match zack_memory::index::refresh(tx, workspace, entity, id).await {
                        // Archived records stay out of search.
                        Ok(_) | Err(ErrorCode::NotFound) => {}
                        Err(e) => return Err(format!("indexing {what}: {e:?}")),
                    }
                }
            }
        }
    }
    archive::write(tx, snapshot, workspace, plan.archive, &known, report).await
}

/// Correct who may read old rows, in both directions. Rows v2 wrote have other ids.
async fn readers(
    tx: &mut crate::Tx<'_>,
    workspace: Id,
    verdicts: &[Verdict],
    report: &mut RestReport,
) -> Result<(), String> {
    let mut names = BTreeSet::new();
    for table in ["page_versions", "page_aliases", "memory_facts"] {
        let ids = |shown: Shown| -> Vec<Id> {
            verdicts
                .iter()
                .filter(|v| v.table == table && v.shown == shown)
                .map(|v| v.id)
                .collect()
        };
        // A name that somebody shared the page under in v2 is shared on purpose, and one that
        // another page took over in the meantime stays with that page.
        let (kept, free, name) = if table == "page_aliases" {
            (
                "AND NOT EXISTS (SELECT FROM page_versions v WHERE v.workspace_id=$1 AND v.page_id=t.page_id AND v.slug=t.slug AND v.scope='workspace')
                 AND NOT EXISTS (SELECT FROM page_aliases o WHERE o.workspace_id=$1 AND o.slug=t.slug AND o.scope='private' AND o.owner_id=t.owner_id)",
                "AND NOT EXISTS (SELECT FROM page_aliases o WHERE o.workspace_id=$1 AND o.slug=t.slug AND o.scope='workspace')",
                "t.slug",
            )
        } else {
            ("", "", "NULL::text")
        };
        let entry = report.readers.entry(table.into()).or_default();
        for (shown, sql) in [
            (
                Shown::Draft,
                format!(
                    "UPDATE {table} t SET scope='private',audience_verified=true
                     WHERE t.workspace_id=$1 AND t.id=ANY($2) AND t.scope='workspace' {kept} RETURNING {name}"
                ),
            ),
            (
                Shown::Shared,
                format!(
                    "UPDATE {table} t SET scope='workspace',audience_verified=true FROM pages p
                     WHERE t.workspace_id=$1 AND t.id=ANY($2) AND t.scope='private' AND NOT t.audience_verified
                     AND p.workspace_id=$1 AND p.id=t.page_id AND p.scope='workspace' {free} RETURNING {name}"
                ),
            ),
        ] {
            let changed: Vec<Option<String>> = sqlx::query_scalar(&sql)
                .bind(workspace)
                .bind(ids(shown))
                .fetch_all(&mut **tx)
                .await
                .map_err(|e| fail("correcting who reads old rows", &e))?;
            let rows = changed.len() as u64;
            if shown == Shown::Draft {
                entry.withheld = rows;
            } else {
                entry.released = rows;
            }
            names.extend(changed.into_iter().flatten());
        }
    }
    if !names.is_empty() {
        // Text that uses one of these names now leads somewhere, or no longer does.
        let names: Vec<String> = names.into_iter().collect();
        zack_memory::links::revisit(tx, workspace, &names, None)
            .await
            .map_err(code("deriving links"))?;
    }
    Ok(())
}

enum Outcome {
    There,
    Changed,
    Never(&'static str),
    /// With the record that search has to learn about.
    Added(Option<(EntityKind, Id)>),
}

struct Place {
    rev: i64,
    imported: Option<i64>,
    archived: bool,
    private: bool,
    owner: Id,
    updated_at: Time,
    fields: Value,
}
async fn place(
    tx: &mut crate::Tx<'_>,
    workspace: Id,
    page: Id,
) -> Result<Option<Place>, sqlx::Error> {
    type Row = (i64, Option<i64>, bool, bool, Id, Time, Value);
    let row: Option<Row> = sqlx::query_as(
        "SELECT p.rev,v.rev,p.archived_at IS NOT NULL,p.scope='private',p.owner_id,p.updated_at,
            jsonb_strip_nulls(jsonb_build_object('id',p.id,'expected',p.rev::text,'slug',p.slug,'title',p.title,
                'project',p.project_id,'purpose',p.purpose,'scope',p.scope))
         FROM pages p LEFT JOIN page_versions v ON v.workspace_id=$1 AND v.id=$3 WHERE p.workspace_id=$1 AND p.id=$2",
    )
    .bind(workspace)
    .bind(page)
    .bind(derived(workspace, "page-version", &page.to_string()))
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(
        |(rev, imported, archived, private, owner, updated_at, fields)| Place {
            rev,
            imported,
            archived,
            private,
            owner,
            updated_at,
            fields,
        },
    ))
}
impl Place {
    /// An archived page is gone for readers of v2. Whether v1 or somebody in v2 did it decides why.
    fn gone(&self) -> Outcome {
        if self.imported == Some(self.rev) {
            Outcome::Never(ARCHIVED_PAGE)
        } else {
            Outcome::Changed
        }
    }
}

async fn add(tx: &mut crate::Tx<'_>, workspace: Id, extra: &Extra) -> Result<Outcome, sqlx::Error> {
    let mut row = extra.item.row.clone();
    row["workspace_id"] = json!(workspace);
    let Ref::Object { id, .. } = extra.item.target else {
        return Err(sqlx::Error::RowNotFound);
    };
    let index = match &extra.want {
        Want::Never(reason) => return Ok(Outcome::Never(reason)),
        Want::Request => None,
        Want::Issue(issue) => {
            let there: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND id=$2)",
            )
            .bind(workspace)
            .bind(issue)
            .fetch_one(&mut **tx)
            .await?;
            if !there {
                return Ok(Outcome::Changed);
            }
            Some((EntityKind::Comment, id))
        }
        Want::Page(page) => match place(tx, workspace, *page).await? {
            None => return Ok(Outcome::Changed),
            Some(p) if p.archived => return Ok(p.gone()),
            Some(_) => Some((EntityKind::Fact, id)),
        },
        Want::Text {
            page,
            title,
            purpose,
        } => {
            let Some(p) = place(tx, workspace, *page).await? else {
                return Ok(Outcome::Changed);
            };
            // Accepting it replaces the whole text, so it has to rest on the text v1 had.
            if p.archived || p.imported != Some(p.rev) {
                return Ok(if p.archived {
                    p.gone()
                } else {
                    Outcome::Changed
                });
            }
            let mut input = p.fields;
            input["markdown"] = row["frozen_input"]["markdown"].take();
            input["evidence"] = row["evidence"].clone();
            if let Some(title) = title {
                input["title"] = json!(title);
            }
            if let Some(purpose) = purpose {
                input["purpose"] = json!(purpose);
            }
            if serde_json::from_value::<PageSaveInput>(input.clone()).is_err() {
                return Ok(Outcome::Never("it does not fit a proposal"));
            }
            row["frozen_input"] = input;
            row["base_rev"] = json!(p.rev);
            None
        }
        Want::Link { child, parent } => return link(tx, workspace, *child, *parent, &row).await,
    };
    insert(tx, extra.item.table, &row, None).await?;
    Ok(Outcome::Added(index))
}

/// The same edge `graph.link` would record, with the child as its source.
async fn link(
    tx: &mut crate::Tx<'_>,
    workspace: Id,
    child: Id,
    parent: Id,
    row: &Value,
) -> Result<Outcome, sqlx::Error> {
    let (Some(c), Some(p)) = (
        place(tx, workspace, child).await?,
        place(tx, workspace, parent).await?,
    ) else {
        return Ok(Outcome::Changed);
    };
    for end in [&c, &p] {
        if end.archived {
            return Ok(end.gone());
        }
    }
    let owner = match (c.private, p.private) {
        (true, true) if c.owner != p.owner => {
            return Ok(Outcome::Never("two private pages of different people"));
        }
        (true, _) => Some(c.owner),
        (_, true) => Some(p.owner),
        _ => None,
    };
    let source = object("page", child).to_string();
    // Somebody may have linked the two again in v2. Then theirs counts, also when they removed it.
    let added = sqlx::query(
        "INSERT INTO memory_edges(workspace_id,id,from_id,to_id,predicate,source_ref,source_rev,source_at,scope,owner_id)
         SELECT $1,$2,a.id,b.id,$5,$6,$7,$8,CASE WHEN $9::uuid IS NULL THEN 'workspace' ELSE 'private' END,$9
         FROM memory_entities a JOIN memory_entities b ON b.workspace_id=$1 AND b.kind='page' AND b.object_id=$4
         WHERE a.workspace_id=$1 AND a.kind='page' AND a.object_id=$3
         ON CONFLICT (workspace_id,from_id,to_id,predicate,source_ref,owner_id) DO NOTHING",
    )
    .bind(workspace)
    .bind(row["id"].as_str().and_then(|id| id.parse::<Id>().ok()))
    .bind(child)
    .bind(parent)
    .bind(row["predicate"].as_str())
    .bind(source)
    .bind(c.rev)
    .bind(c.updated_at)
    .bind(owner)
    .execute(&mut **tx)
    .await?;
    Ok(if added.rows_affected() == 1 {
        Outcome::Added(None)
    } else {
        Outcome::There
    })
}
