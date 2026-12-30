//! A v1 filing job can be for any document. Only promote chat saves with
//! a human author or a verified human behind the saving agent.
use super::*;

/// Counts of v1 parts by their original state and app, including repeats.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Report {
    pub by_app: BTreeMap<String, u64>,
    pub by_state: BTreeMap<String, u64>,
    pub archive_only: BTreeMap<&'static str, u64>,
    pub deleted_in_v2: u64,
    pub removed_owner: u64,
    pub duplicate_addresses: u64,
}

/// Keep just the header and a fingerprint in the plan, like file contents.
/// The rest of the text stays in the read-only snapshot until insert.
pub(super) async fn read(
    snapshot: &mut PgConnection,
    tables: &HashSet<String>,
) -> Result<Vec<Value>, String> {
    let meeting = if tables.contains("meeting") {
        "s.id IN (SELECT source_id FROM meeting WHERE source_id IS NOT NULL)"
    } else {
        "false"
    };
    sqlx::query_scalar(&format!(
        "SELECT jsonb_build_object('id',id,'created_at',created_at,'kind',kind,
         'title',title,'created_by',created_by,'meta',meta,'meeting',{meeting},
         'header',left(text,8192),'length',length(text),
         'digest',chr(92)||'x'||encode(sha256(convert_to(text,'UTF8')),'hex'))
         FROM source s ORDER BY id"
    ))
    .fetch_all(snapshot)
    .await
    .map_err(|e| fail("reading saved chat headers", &e))
}

#[derive(Default)]
struct Header<'a> {
    app: Option<&'a str>,
    folder: Option<&'a str>,
    start: Option<Time>,
    end: Option<Time>,
}

// The v1 CLI wrote these two lines in the preamble. Never use anything
// from the conversation to establish identity, session or ownership.
fn header<'a>(row: &'a Value, session: &str) -> Header<'a> {
    let mut parsed = Header::default();
    let mut lines = row["header"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .take_while(|l| *l != "---");
    let Some(from) = lines.find_map(|l| l.strip_prefix("From: ")) else {
        return parsed;
    };
    let Some((app, folder)) = from.split_once(&format!(", session {session}, folder ")) else {
        return parsed;
    };
    parsed.app = (!app.trim().is_empty()).then_some(app);
    parsed.folder = Some(folder);
    let minute = |s| {
        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
            .ok()
            .map(|t| t.and_utc())
    };
    if let Some((a, b)) = lines
        .next()
        .and_then(|l| l.strip_prefix("Covers: "))
        .and_then(|l| l.split_once(" UTC, "))
        .and_then(|(t, _)| t.split_once(" to "))
    {
        parsed.start = minute(a);
        parsed.end = minute(b);
    }
    parsed
}

type Pages = HashMap<Id, BTreeSet<Id>>;

// v1's pagesFrom looks for the UUID in either citation field. Index each
// citation once, including older labels containing a URL or surrounding text.
fn pages(source: &Source) -> Pages {
    let mut index = Pages::new();
    for entry in source.rows("doc_entry") {
        // A saved chat can have delegates and a different owner from the
        // page. Its page list and filing state must not reveal a pending fact.
        if entry["review_state"] != "accepted" {
            continue;
        }
        let Some(page) = uuid(entry, "doc_id") else {
            continue;
        };
        for field in ["source", "source_ref"] {
            let Some(label) = text(entry, field) else {
                continue;
            };
            for token in label.split(|c: char| !c.is_ascii_hexdigit() && c != '-') {
                if let Ok(id) = token.parse() {
                    index.entry(id).or_default().insert(page);
                }
            }
        }
    }
    index
}

fn chat(
    row: &Value,
    people: &HashMap<Id, Id>,
    jobs: &HashMap<Id, Option<&Value>>,
    pages: &Pages,
) -> Result<Value, &'static str> {
    let id = uuid(row, "id").ok_or("missing source id")?;
    let meta = &row["meta"];
    let job = match jobs.get(&id) {
        Some(None) => return Err("ambiguous filing owner"),
        other => other.copied().flatten(),
    };
    let actor = uuid(row, "created_by").ok_or("missing creator")?;
    let owner = people.get(&actor).ok_or("no human owner")?;
    if job.is_some_and(|j| uuid(&j["subject"], "person") != Some(*owner)) {
        return Err("filing owner does not match creator");
    }
    if row["kind"] != "transcript" || row["meeting"] == true || !meta["meetingId"].is_null() {
        return Err("document or meeting");
    }
    let session = text(meta, "session");
    if meta["origin"] != "fast-save"
        && !(job.is_some()
            && meta["origin"].is_null()
            && session.is_some()
            && meta["part"].is_number())
    {
        return Err("no chat marker");
    }
    // A save from before multipart chats is a session of its own.
    let single = format!("source:{id}");
    let session = match session {
        Some(s) if s.len() <= 720 => s,
        None if meta["session"].is_null() && meta["part"].is_null() => &single,
        _ => return Err("invalid session"),
    };
    let part = if meta["part"].is_null() {
        1
    } else {
        meta["part"]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or("invalid part")?
    };
    if !matches!(row["length"].as_i64(), Some(1..=2_000_000)) || text(row, "title").is_none() {
        return Err("invalid transcript or title");
    }
    let created = time(row, "created_at").ok_or("missing creation date")?;
    let h = header(row, session);
    let started = time(meta, "startedAt").or(h.start);
    let ended = time(meta, "endedAt")
        .or_else(|| time(meta, "meetingDate"))
        .or(h.end);
    if matches!((started, ended), (Some(a),Some(b)) if a>b) {
        return Err("reversed chat dates");
    }
    let filed = pages.get(&id).cloned().unwrap_or_default();
    let state = match job.map(|j| &j["state"]) {
        Some(s) if matches!(s.as_str(), Some("waiting" | "leased" | "answered")) => "waiting",
        Some(s) if matches!(s.as_str(), Some("failed" | "obsolete")) => "failed",
        Some(s) if s != "done" => return Err("unknown filing state"),
        None if meta["awaitingIntake"] == true => "waiting",
        _ if filed.is_empty() => "skipped",
        _ => "filed",
    };
    let urgent = job
        .and_then(|j| j["urgent"].as_bool())
        .unwrap_or(meta["urgent"] == true);
    Ok(
        json!({"id":id,"owner_id":owner,"actor_id":actor,"title":row["title"],
        "app":text(meta,"app").or(h.app).unwrap_or("unknown"),
        "folder":text(meta,"folder").or(h.folder),"session":session,"part":part,
        "started_at":started,"ended_at":ended,"note":meta["note"].as_str(),"digest":row["digest"],
        "created_at":created,"updated_at":job.and_then(|j|time(j,"finished_at")).unwrap_or(created),
        "urgent":urgent,"state":state,"page_ids":filed,"result":job.and_then(|j|text(j,"reason"))}),
    )
}

pub(super) fn map(mapper: &mut Mapper<'_>) {
    let source = mapper.source;
    if source.rows("source").is_empty() {
        return;
    }
    let counts = mapper.report.tables.entry("source".into()).or_default();
    counts.destination = Some("saved_chats");
    counts.read = source.rows("source").len() as u64;
    let mut report = Report::default();
    // Do not use mapper.human here. It assigns an orphaned bot to the
    // workspace owner solely to preserve attribution for historical rows.
    let actors = source.rows("actor");
    let humans: HashSet<_> = actors
        .iter()
        .filter(|a| a["kind"] == "human")
        .filter_map(|a| uuid(a, "id"))
        .collect();
    let removed: HashSet<_> = actors
        .iter()
        .filter(|a| a["kind"] == "human" && time(a, "removed_at").is_some())
        .filter_map(|a| uuid(a, "id"))
        .collect();
    let people = actors
        .iter()
        .filter_map(|a| {
            let id = uuid(a, "id")?;
            let person = match a["kind"].as_str()? {
                "agent" => uuid(a, "owner_id")?,
                "human" => id,
                _ => return None,
            };
            humans.contains(&person).then_some((id, person))
        })
        .collect();
    let mut jobs = HashMap::new();
    for job in source.rows("ours_chore") {
        if (job["subject"]["kind"] == "file" || job["job"] == "file")
            && let Some(id) = uuid(&job["subject"], "source")
        {
            jobs.entry(id)
                .and_modify(|entry| *entry = None)
                .or_insert(Some(job));
        }
    }
    let pages = pages(source);
    let start = mapper.items.len();
    for row in source.rows("source") {
        match chat(row, &people, &jobs, &pages) {
            Ok(mut saved) => {
                for field in ["title", "note", "folder", "result", "app"] {
                    if let Some(value) = saved[field].as_str() {
                        let (clean, removed) = secrets::censor(value, "[removed]");
                        mapper.report.rest.removed_secrets += removed;
                        saved[field] = json!(clean);
                    }
                }
                if text(&saved, "session").is_some_and(|s| secrets::censor(s, "").1 != 0) {
                    mapper.report.block(
                        "source",
                        &key(row).unwrap().to_string(),
                        "a session identifier contains a secret",
                    );
                }
                if uuid(&saved, "owner_id").is_some_and(|owner| removed.contains(&owner)) {
                    report.removed_owner += 1;
                }
                let id = uuid(row, "id").unwrap();
                // Never print a free-form transcript line or path as a report key.
                let app = saved["app"]
                    .as_str()
                    .filter(|s| {
                        matches!(*s, "Claude Code" | "Codex" | "Claude" | "Orca" | "unknown")
                    })
                    .unwrap_or("other");
                *report.by_app.entry(app.into()).or_default() += 1;
                *report
                    .by_state
                    .entry(saved["state"].as_str().unwrap().into())
                    .or_default() += 1;
                mapper.push("source", row, id, "saved_chats", object("saved", id), saved);
            }
            Err(why) => {
                *report.archive_only.entry(why).or_default() += 1;
                mapper.report.tables.get_mut("source").unwrap().skipped += 1;
            }
        }
    }
    // Reconciliation keeps the first identical upload. Prefer its filed copy and pages.
    mapper.items[start..].sort_by_key(|item| item.row["state"] != "filed");
    mapper.chats = References::new(source, &mapper.items[start..]);
    mapper.report.saved_chats = Some(report);
}

pub(super) async fn copy(
    tx: &mut crate::Tx<'_>,
    snapshot: &mut PgConnection,
    row: Value,
) -> Result<u64, sqlx::Error> {
    let transcript: String = sqlx::query_scalar("SELECT text FROM source WHERE id=$1")
        .bind(uuid(&row, "id"))
        .fetch_one(snapshot)
        .await?;
    let (transcript, removed) = secrets::censor(&transcript, "[removed]");
    sqlx::query(
        "INSERT INTO saved_chats(workspace_id,id,owner_id,actor_id,app,session,part,digest,title,folder,
         started_at,ended_at,note,transcript,urgent,state,result,page_ids,created_at,updated_at)
         SELECT workspace_id,id,owner_id,actor_id,app,session,part,digest,title,folder,
         started_at,ended_at,note,$2,urgent,state,result,page_ids,created_at,updated_at
         FROM jsonb_populate_record(NULL::saved_chats,$1)"
    ).bind(row).bind(transcript).execute(&mut **tx).await?;
    Ok(removed)
}

// The same workspace lock protects saved.add, saved.delete and an apply.
// Use exactly the operation's two identities: session hash for deletion,
// and owner/session/part/UTF-8 digest for a retried upload.
pub(super) async fn reconcile(
    tx: Option<&mut crate::Tx<'_>>,
    report: &mut MigrationReport,
    items: &mut Vec<Item>,
) -> Result<(), String> {
    if !items.iter().any(|i| i.table == "saved_chats") {
        return Ok(());
    }
    let mut deleted = HashSet::new();
    let mut ids = HashMap::new();
    let mut parts = HashMap::new();
    if let Some(tx) = tx {
        let problem = |e: sqlx::Error| fail("checking saved chats", &e);
        let rows: Vec<(Id, Vec<u8>)> = sqlx::query_as(
            "SELECT owner_id,session_hash FROM deleted_saved_sessions WHERE workspace_id=$1",
        )
        .bind(report.workspace)
        .fetch_all(&mut **tx)
        .await
        .map_err(problem)?;
        deleted.extend(rows);
        let rows: Vec<(Id,Id,String,i32,String)> = sqlx::query_as(
            "SELECT id,owner_id,session,part,encode(digest,'hex') FROM saved_chats WHERE workspace_id=$1"
        ).bind(report.workspace).fetch_all(&mut **tx).await.map_err(problem)?;
        for (id, owner, session, part, hash) in rows {
            ids.insert(id, (owner, false));
            parts.insert((owner, session, part, hash), id);
        }
        // A second address still names the same live chat after v1 edits its metadata.
        let aliases: Vec<(Id, Id)> = sqlx::query_as(
            "SELECT m.source_id::uuid,c.owner_id FROM migration_map m
             JOIN saved_chats c ON c.workspace_id=m.workspace_id AND m.target_ref='saved:'||c.id
             WHERE m.workspace_id=$1 AND m.source_instance=$2 AND m.source_table='source'
             AND m.source_id<>c.id::text",
        )
        .bind(report.workspace)
        .bind(&report.source_instance)
        .fetch_all(&mut **tx)
        .await
        .map_err(problem)?;
        for (id, owner) in aliases {
            ids.entry(id).or_insert((owner, true));
        }
    }
    items.retain_mut(|item| {
        if item.table != "saved_chats" {
            return true;
        }
        let row = &item.row;
        let id = uuid(row, "id").unwrap();
        let owner = uuid(row, "owner_id").unwrap();
        let session = row["session"].as_str().unwrap();
        if deleted.contains(&(owner, Sha256::digest(session.as_bytes()).to_vec())) {
            report.saved_chats.as_mut().unwrap().deleted_in_v2 += 1;
            report.skip("source", "session deleted in v2");
            return false;
        }
        if let Some(&(existing, alias)) = ids.get(&id) {
            if owner != existing {
                report.block(
                    "source",
                    &item.id,
                    "saved id already belongs to another person",
                );
            } else {
                if alias {
                    report.saved_chats.as_mut().unwrap().duplicate_addresses += 1;
                }
                report.tables.entry("source".into()).or_default().unchanged += 1;
            }
            return false;
        }
        let part = row["part"].as_i64().unwrap() as i32;
        let hash = row["digest"].as_str().unwrap().trim_start_matches("\\x");
        let original = *parts
            .entry((owner, session.to_owned(), part, hash.to_owned()))
            .or_insert(id);
        if original != id {
            report.saved_chats.as_mut().unwrap().duplicate_addresses += 1;
            // Preserve the second address without saving the same text twice.
            item.table = "migration_map";
            item.target = object("saved", original);
        }
        true
    });
    Ok(())
}

/// The source check can quote a fact that quotes another fact. Follow those
/// references once, including the batch links left by doc.import, before
/// mapping either the live rows or their history.
#[derive(Default)]
pub(super) struct References {
    pub(super) ids: HashSet<Id>,
    origins: HashMap<Id, Id>,
    labels: HashSet<String>,
    intake: HashMap<i64, Id>,
    extractors: HashSet<Id>,
}

fn ids_in(value: &str) -> impl Iterator<Item = Id> + '_ {
    value
        .split(|c: char| !c.is_ascii_hexdigit() && c != '-')
        .filter_map(|token| token.parse().ok())
}

// Accepting a correction of the source check writes a reviewed entry outside
// of any batch. A filed or remembered correction is a fact of its own.
pub(super) fn checked(row: &Value) -> bool {
    row["kind"] == "correction"
        && (text(row, "reviewed_by").is_some() || text(row, "reviewedBy").is_some())
        && text(row, "import_id").is_none()
        && text(row, "importId").is_none()
}

impl References {
    fn references<'a>(&'a self, row: &'a Value) -> impl Iterator<Item = Id> + 'a {
        [
            "source_ref",
            "sourceRef",
            "source",
            "ref",
            "source_id",
            "sourceId",
            "import_id",
            "importId",
        ]
        .into_iter()
        .filter_map(|field| text(row, field))
        .flat_map(|label| {
            let task = label.strip_prefix("Z-").and_then(|n| n.parse::<i64>().ok());
            ids_in(label).chain(task.and_then(|n| self.intake.get(&n).copied()))
        })
    }

    fn new(source: &Source, saved: &[Item]) -> Self {
        let mut refs = Self::default();
        for item in saved {
            if let Some(id) = uuid(&item.row, "id") {
                refs.ids.insert(id);
                refs.origins.insert(id, id);
            }
        }
        if refs.ids.is_empty() {
            return refs;
        }
        for actor in source.rows("actor") {
            if actor["kind"] == "agent"
                && actor["owner_id"].is_null()
                && matches!(text(actor, "name"), Some("Zack AI" | "Zack KI"))
                && let Some(id) = uuid(actor, "id")
            {
                refs.extractors.insert(id);
            }
        }
        let mut children: HashMap<Id, Vec<Id>> = HashMap::new();
        for task in source.rows("task") {
            if let Some(chat) = refs.intake_chat(task)
                && let Some(n) = task["num"].as_i64()
            {
                refs.intake.insert(n, chat);
            }
        }
        // A later source check can cite the extraction comment itself.
        for comment in source.rows("comment") {
            if uuid(comment, "author_id").is_some_and(|id| refs.extractors.contains(&id))
                && let (Some(task), Some(id)) = (uuid(comment, "task_id"), uuid(comment, "id"))
            {
                children.entry(task).or_default().push(id);
            }
        }
        let rows = source
            .rows("memory_import")
            .iter()
            .chain(source.rows("doc_entry"))
            .chain(source.rows("task"));
        for row in rows {
            if let Some(id) = uuid(row, "id") {
                for parent in refs.references(row) {
                    children.entry(parent).or_default().push(id);
                }
            }
        }
        let mut pending: Vec<_> = refs.ids.iter().copied().collect();
        pending.sort_unstable();
        while let Some(parent) = pending.pop() {
            let origin = refs.origins[&parent];
            for &child in children.get(&parent).into_iter().flatten() {
                if let std::collections::hash_map::Entry::Vacant(slot) = refs.origins.entry(child) {
                    slot.insert(origin);
                    pending.push(child);
                }
            }
        }
        for row in source.rows("doc_entry") {
            if refs.citation(row).is_some()
                && let Some(label) = text(row, "source")
            {
                refs.labels.insert(label.to_owned());
            }
        }
        refs
    }

    // The older intake task only has the source id in its command. On
    // extraction failure the handoff carries a source id as well.
    pub(super) fn intake_chat(&self, task: &Value) -> Option<Id> {
        let body = text(task, "body")?;
        (body.contains("source.get ") || body.contains("zack source get "))
            .then(|| ids_in(body).find(|id| self.ids.contains(id)))?
    }

    // The extraction job puts a verbatim passage in a comment, even on a
    // draft. Only its system author writes these comments.
    pub(super) fn evidence(&self, comment: &Value) -> bool {
        uuid(comment, "author_id")
            .or_else(|| uuid(comment, "authorId"))
            .is_some_and(|id| self.extractors.contains(&id))
            && uuid(comment, "task_id")
                .or_else(|| uuid(comment, "taskId"))
                .is_some_and(|id| self.origins.contains_key(&id))
    }

    pub(super) fn hidden(&self, kind: &str, row: &Value) -> &'static [&'static str] {
        match kind {
            "task" if self.intake_chat(row).is_some() => &["title"],
            "comment" if self.evidence(row) => &["body", "patch"],
            // A failed source check keeps a reason but no source id. The page
            // still carries its due flag. The digest repeats the same words.
            "doc"
                if !self.ids.is_empty()
                    && (text(row, "fact_flag").is_some() || text(row, "factFlag").is_some()) =>
            {
                &["fact_flag", "factFlag"]
            }
            "doc_entry" if self.citation(row).is_some() => {
                if checked(row) {
                    &["source", "source_ref", "sourceRef", "quote", "text"]
                } else {
                    &["source", "source_ref", "sourceRef", "quote"]
                }
            }
            "doc_suggestion" if self.private_suggestion(row) => &["correction", "reason"],
            "memory_import" if self.citation(row).is_some() => &["label", "sidecar"],
            "idea" if self.citation(row).is_some() => &["source_quote", "sourceQuote"],
            "win" | "portfolio_suggestion" if self.citation(row).is_some() => &["evidence"],
            "timeline" | "timeline_entry" if self.citation(row).is_some() => &["title"],
            _ => &[],
        }
    }

    pub(super) fn citation(&self, row: &Value) -> Option<Id> {
        self.references(row)
            .find_map(|id| self.origins.get(&id).copied())
    }

    // doc.remember can propose just an edit to agent notes. Then only the
    // prefix of the reason identifies the source, without even an entry id.
    fn private_suggestion(&self, row: &Value) -> bool {
        self.citation(&row["correction"]).is_some()
            || self.citation(row).is_some()
            || [row, &row["base"]].into_iter().any(|part| {
                list(part, "stand_sources")
                    .chain(list(part, "standSources"))
                    .flat_map(ids_in)
                    .any(|id| self.origins.contains_key(&id))
            })
            || text(row, "reason").is_some_and(|reason| {
                reason
                    .match_indices(": ")
                    .any(|(end, _)| self.labels.contains(&reason[..end]))
            })
    }

    pub(super) fn reason<'a>(&self, row: &'a Value) -> Option<&'a str> {
        text(row, "reason").filter(|_| !self.private_suggestion(row))
    }
}

/// Both the fact and the winning upload have been written. Only a new fact
/// may create a citation. Never recreate an erased chat to satisfy a link.
pub(super) async fn cite(
    tx: &mut crate::Tx<'_>,
    report: &mut MigrationReport,
    plan: &archive::Plan<'_>,
    items: &[Item],
) -> Result<(), String> {
    if plan.chats.ids.is_empty() {
        return Ok(());
    }
    let fresh: HashSet<_> = items
        .iter()
        .filter(|i| i.table == "memory_facts")
        .filter_map(|i| uuid(&i.row, "id"))
        .collect();
    let problem = |e: sqlx::Error| fail("linking a saved chat", &e);
    for entry in plan.source.rows("doc_entry") {
        let id = key(entry)?;
        if !fresh.contains(&id) {
            continue;
        }
        let Some(address) = plan.chats.citation(entry) else {
            continue;
        };
        let quote = text(entry, "quote");
        let saved: Option<(Id, Option<String>)> = sqlx::query_as(
            "SELECT c.id,CASE WHEN $3 THEN c.transcript END FROM migration_map m
             JOIN saved_chats c ON c.workspace_id=m.workspace_id AND m.target_ref='saved:'||c.id
             JOIN memory_facts f ON f.workspace_id=c.workspace_id AND f.id=$4
             WHERE (f.unconfirmed_digest IS NULL OR f.owner_id=c.owner_id)
             AND m.workspace_id=$1 AND m.source_instance=$1::uuid::text
             AND m.source_table='source' AND m.source_id=$2",
        )
        .bind(report.workspace)
        .bind(address.to_string())
        .bind(quote.is_some())
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(problem)?;
        let Some((chat, transcript)) = saved else {
            report.note("citations to deleted chats left out");
            continue;
        };
        let location = quote
            .zip(transcript)
            .and_then(|(q, t)| zack_memory::saved::location(&t, q).ok());
        if quote.is_some() && location.is_none() {
            report.note("saved citations without a matching passage");
        }
        sqlx::query("INSERT INTO saved_citations(workspace_id,fact_id,chat_id,location) VALUES ($1,$2,$3,$4)")
            .bind(report.workspace).bind(id).bind(chat).bind(location)
            .execute(&mut **tx).await.map_err(problem)?;
    }
    Ok(())
}

/// The history holds snapshots of the same rows in the spelling of the v1 code.
pub(super) fn strip(kind: &str, row: &mut Value, chats: &References) -> bool {
    let remove: &[&str] = match kind {
        // Digest lines copy the label and quote but omit the source id. The summary
        // repeats every label. Keep the page, action and unrelated lines.
        "memory_digest" if !chats.ids.is_empty() => {
            let mut changed = false;
            for line in row
                .get_mut("lines")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                let private_pair = line["data"]["pairs"].as_array().is_some_and(|pairs| {
                    pairs.iter().any(|pair| {
                        ["a", "b"].iter().any(|k| {
                            pair[k]
                                .as_i64()
                                .is_some_and(|n| chats.intake.contains_key(&n))
                        })
                    })
                });
                if line["data"]["kind"] == "doc_correction"
                    || line["data"]["kind"] == "fact_flag"
                    || line["kind"] == "fact_flag"
                    || !line["correction"].is_null()
                    || private_pair
                {
                    if let Some(data) = line["data"].as_object_mut() {
                        data.remove("source");
                        data.remove("flag");
                        if private_pair {
                            data.remove("pairs");
                        }
                    }
                    if let Some(fields) = line.as_object_mut() {
                        fields.remove("label");
                        fields.remove("correction");
                    }
                    changed = true;
                }
            }
            if !changed {
                return false;
            }
            &["summary_text", "summaryText"]
        }
        "memory_import" if chats.citation(row).is_none() => {
            if let Some(items) = row.get_mut("sidecar").and_then(Value::as_array_mut) {
                let len = items.len();
                items.retain(|item| chats.citation(item).is_none());
                return items.len() != len;
            }
            return false;
        }
        _ => chats.hidden(kind, row),
    };
    if let Some(fields) = row.as_object_mut() {
        for &field in remove {
            fields.remove(field);
        }
    }
    !remove.is_empty()
}
