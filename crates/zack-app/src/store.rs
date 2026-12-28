//! Local replica in SQLite: `replica`, `pending`, `checkpoint`, `conflicts`. Nothing else is persisted,
//! and secret values never reach this file.
use rusqlite::{Connection, OpenFlags, OptionalExtension, Result, TransactionBehavior, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use zack_proto::{REPLICA_KINDS, ReplicaRow, Rev};

pub const SCHEMA: &str = r#"
 CREATE TABLE IF NOT EXISTS replica(
  kind TEXT NOT NULL,id TEXT NOT NULL,rev TEXT NOT NULL,json TEXT NOT NULL CHECK(json_valid(json)),
  PRIMARY KEY(kind,id)
 );
 CREATE TABLE IF NOT EXISTS pending(
  key TEXT PRIMARY KEY NOT NULL,op TEXT NOT NULL,input TEXT NOT NULL CHECK(json_valid(input)),
  base_rev TEXT NOT NULL,order_no INTEGER UNIQUE NOT NULL
 );
 CREATE TABLE IF NOT EXISTS checkpoint(
  workspace TEXT PRIMARY KEY NOT NULL,seq TEXT NOT NULL,epoch TEXT NOT NULL,
  origin TEXT,workspace_id TEXT,actor_id TEXT,connection_id TEXT,proven TEXT
 );
 CREATE TABLE IF NOT EXISTS conflicts(
  key TEXT PRIMARY KEY NOT NULL,local TEXT NOT NULL,remote TEXT NOT NULL
 );
"#;

/// The replica's one checkpoint row. It also says whose replica this is.
pub const MAIN: &str = "main";

/// Whose replica this is. Cached rows and queued writes belong to exactly one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Canonical, see `sync::canonical_origin`.
    pub origin: String,
    pub workspace_id: String,
    pub actor_id: String,
    pub connection_id: String,
}
impl Identity {
    /// A hash over all four parts. JSON keeps the borders between them unambiguous.
    pub fn file_name(&self) -> String {
        let parts = [
            &self.origin,
            &self.workspace_id,
            &self.actor_id,
            &self.connection_id,
        ];
        format!("{}.sqlite3", hex(serde_json::json!(parts).to_string()))
    }
}
/// SHA-256 in lowercase hex.
pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn init(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(SCHEMA)?;
    // Replicas from before the server had to confirm a login.
    let known = tx
        .prepare("SELECT 1 FROM pragma_table_info('checkpoint') WHERE name='proven'")?
        .exists([])?;
    if !known {
        tx.execute_batch("ALTER TABLE checkpoint ADD COLUMN proven TEXT")?;
    }
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('pending') WHERE name='undo_after'")?
        .exists([])?
    {
        tx.execute_batch("ALTER TABLE pending ADD COLUMN undo_after INTEGER NOT NULL DEFAULT 0")?;
    }
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('checkpoint') WHERE name='kinds'")?
        .exists([])?
    {
        tx.execute_batch("ALTER TABLE checkpoint ADD COLUMN kinds TEXT")?;
    }
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('pending') WHERE name='attempt'")?
        .exists([])?
    {
        tx.execute_batch("ALTER TABLE pending ADD COLUMN attempt TEXT")?;
    }
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('pending') WHERE name='before_json'")?
        .exists([])?
    {
        tx.execute_batch("ALTER TABLE pending ADD COLUMN before_json TEXT")?;
    }
    for table in ["pending", "checkpoint"] {
        if !tx
            .prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name='restores'")?
            .exists([table])?
        {
            // A pre-upgrade edit has no trustworthy restore counter.
            tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN restores TEXT"))?;
        }
    }
    // 0.1.0 used an invalid mode and included null optional create fields.
    // These bytes could never produce a receipt. Keep the local identity.
    tx.execute_batch(
        "UPDATE pending SET input=json_set(json_patch('{}',input),'$.mode','commit')
         WHERE op='issue.create' AND json_extract(input,'$.mode')='create';
         UPDATE conflicts SET local=json_set(json_patch('{}',local),'$.input.mode','commit')
         WHERE json_extract(local,'$.op')='issue.create' AND json_extract(local,'$.input.mode')='create';"
    )?;
    tx.commit()
}

/// Strict decoding against the shared protocol types.
pub fn decode(json: &str) -> serde_json::Result<ReplicaRow> {
    serde_json::from_str(json)
}

/// One replicated object. `data` stays JSON, so a newer server can add fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: String,
    pub id: String,
    pub rev: String,
    pub data: Value,
}
impl Row {
    /// None unless every field is there and usable.
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self {
            kind: kind(v)?,
            id: id(v)?,
            rev: rev(v)?,
            data: v.get("data").filter(|d| d.is_object())?.clone(),
        })
    }
}
fn kind(v: &Value) -> Option<String> {
    let s = v.get("kind")?.as_str()?;
    (!s.is_empty()).then(|| s.into())
}
/// Object IDs are UUIDs. They are kept in the one spelling the server uses, so a removal always finds
/// the row it is about.
fn id(v: &Value) -> Option<String> {
    let id = uuid::Uuid::parse_str(v.get("id")?.as_str()?).ok()?;
    Some(id.to_string())
}
fn rev(v: &Value) -> Option<String> {
    let rev: Rev = v.get("rev")?.as_str()?.parse().ok()?;
    Some(rev.to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Delta {
    Upsert(Row),
    Remove { kind: String, id: String },
}
impl Delta {
    pub fn parse(v: &Value) -> Option<Self> {
        match v.get("type")?.as_str()? {
            "upsert" => Row::parse(v.get("row")?).map(Delta::Upsert),
            "remove" => {
                rev(v)?;
                Some(Delta::Remove {
                    kind: kind(v)?,
                    id: id(v)?,
                })
            }
            _ => None,
        }
    }
}

/// A local write waiting for the server.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub key: String,
    pub op: String,
    pub input: Value,
    pub base_rev: String,
}

pub(crate) struct View {
    pub rows: Vec<Row>,
    pub pending: Vec<Pending>,
    pub restores: Option<String>,
}

pub(crate) struct Delivery {
    pub write: Pending,
    pub attempt: String,
    pub restores: Option<String>,
}

pub(crate) enum Resolution {
    Done,
    Rebase,
    Compare,
}

impl Pending {
    /// Only user-authored text can be copied out of a refused edit.
    pub(crate) fn draft_text(&self) -> Option<String> {
        let v = &self.input;
        let mut parts = match self.op.as_str() {
            "issue.update" => vec![&v["patch"]["title"], &v["patch"]["body"]],
            "issue.create" => vec![&v["fields"]["title"], &v["fields"]["body"]],
            "issue.comment" => vec![&v["body"]],
            "page.save" => vec![&v["title"], &v["markdown"]],
            "project.save" => vec![&v["name"], &v["goal"]],
            "request.ask" => vec![&v["question"]],
            "request.answer" => vec![&v["reply"]["text"]],
            _ => vec![],
        };
        parts.extend([&v["evidence"]["source_ref"], &v["evidence"]["note"]]);
        let text = parts
            .into_iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        (!text.is_empty()).then(|| text.join("\n\n"))
    }

    fn issue_patch(&self) -> Option<Value> {
        match self.op.as_str() {
            "issue.update" => Some(self.input["patch"].clone()),
            "issue.transition" => Some(serde_json::json!({"status":self.input["status"]})),
            _ => None,
        }
    }
    /// Comments must wait for the issue they belong to. Keep operations
    /// without a known object in their own ordered lane.
    pub fn subject(&self) -> &str {
        self.input["issue"]
            .as_str()
            .or_else(|| self.input["id"].as_str())
            .unwrap_or_default()
    }
}

/// A cache from before replicas were bound to an identity. It says nothing about its owner, so its
/// writes are only ever shown, never sent and never moved to another store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legacy {
    pub path: PathBuf,
    /// How many edits never reached a server. `None` when the file cannot be read.
    pub unsent: Option<usize>,
}
impl Legacy {
    pub fn notice(&self) -> String {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        match self.unsent {
            Some(n) => format!(
                "{n} unsent offline edit{} found in legacy cache {name} — export or inspect before discarding",
                if n == 1 { "" } else { "s" }
            ),
            None => format!(
                "Legacy cache {name} cannot be read and may hold unsent offline edits — inspect before discarding"
            ),
        }
    }
}
/// Legacy caches in `dir` with unsent edits. `open` is the replica in use. Bound replicas are named
/// after a hash, everything else is from before.
pub fn legacy(dir: &Path, open: &Path) -> Vec<Legacy> {
    let bound = |p: &Path| {
        p.file_stem().is_some_and(|s| {
            s.len() == 64 && s.to_string_lossy().bytes().all(|b| b.is_ascii_hexdigit())
        })
    };
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<Legacy> = files
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sqlite3") && p.is_file())
        .filter(|p| p.file_name() != open.file_name() && !bound(p))
        .map(|path| {
            let unsent = unsent(&path).map(|q| q.len());
            if let Err(e) = &unsent {
                tracing::warn!("{} not read: {e}", path.display());
            }
            Legacy {
                path,
                unsent: unsent.ok(),
            }
        })
        .filter(|l| l.unsent != Some(0))
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}
/// The queued writes of any replica file, in order. Opened read-only: nothing is claimed, migrated
/// or sent.
pub fn unsent(path: &Path) -> Result<Vec<Pending>> {
    // Not `immutable`: after a crash the newest edits are still in the write-ahead log.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    let any = db
        .prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='pending'")?
        .exists([])?;
    if any { queue(&db) } else { Ok(vec![]) }
}
fn queue(db: &Connection) -> Result<Vec<Pending>> {
    let mut q = db.prepare_cached("SELECT key,op,input,base_rev FROM pending ORDER BY order_no")?;
    q.query_map([], pending_row)?.collect()
}
fn pending_row(r: &rusqlite::Row<'_>) -> Result<Pending> {
    Ok(Pending {
        key: r.get(0)?,
        op: r.get(1)?,
        input: json(r.get(2)?),
        base_rev: r.get(3)?,
    })
}

/// The replica holds workspace content, so only this user may enter its folder.
fn private_dir(dir: &Path) {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    if let Err(e) = b.create(dir) {
        tracing::warn!("{} not created: {e}", dir.display());
    }
}

pub struct Store {
    db: Connection,
}
impl Store {
    pub fn open(path: Option<&Path>) -> Result<Self> {
        let mut db = match path {
            Some(p) => {
                // The first start has no folder yet. If this fails, opening reports the path.
                if let Some(dir) = p.parent() {
                    private_dir(dir);
                }
                Connection::open(p)?
            }
            None => Connection::open_in_memory()?,
        };
        db.pragma_update(None, "journal_mode", "WAL")?;
        init(&mut db)?;
        Ok(Self { db })
    }

    /// Claim an empty store for `who`. False when it already holds anything of somebody else, or
    /// of nobody known.
    pub fn bind(&mut self, who: &Identity) -> Result<bool> {
        // Takes the write lock first, so two starts cannot both find the store empty.
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO checkpoint(workspace,seq,epoch,origin,workspace_id,actor_id,connection_id)
             SELECT ?1,'0','',?2,?3,?4,?5
             WHERE NOT EXISTS(SELECT 1 FROM checkpoint) AND NOT EXISTS(SELECT 1 FROM replica)
              AND NOT EXISTS(SELECT 1 FROM pending) AND NOT EXISTS(SELECT 1 FROM conflicts)",
            params![
                MAIN,
                who.origin,
                who.workspace_id,
                who.actor_id,
                who.connection_id
            ],
        )?;
        tx.commit()?;
        self.belongs_to(who)
    }
    pub fn belongs_to(&self, who: &Identity) -> Result<bool> {
        self.db
            .prepare_cached(
                "SELECT 1 FROM checkpoint WHERE workspace=?1
                 AND origin=?2 AND workspace_id=?3 AND actor_id=?4 AND connection_id=?5",
            )?
            .exists(params![
                MAIN,
                who.origin,
                who.workspace_id,
                who.actor_id,
                who.connection_id
            ])
    }

    /// The server confirmed that this installation is the one the store is bound to, and served it.
    pub fn prove(&mut self, installation: &str) -> Result<()> {
        self.db.execute(
            "UPDATE checkpoint SET proven=?2 WHERE workspace=?1",
            [MAIN, installation],
        )?;
        Ok(())
    }
    /// The server refused this installation. Its rows wait until it is confirmed again.
    pub fn disprove(&mut self, installation: &str) -> Result<()> {
        self.db.execute(
            "UPDATE checkpoint SET proven=NULL WHERE workspace=?1 AND proven=?2",
            [MAIN, installation],
        )?;
        Ok(())
    }
    /// Whether the server did, and has not refused it since. Only then may the rows be shown without
    /// asking it again.
    pub fn is_proven(&self, installation: &str) -> Result<bool> {
        self.db
            .prepare_cached("SELECT 1 FROM checkpoint WHERE workspace=?1 AND proven=?2")?
            .exists([MAIN, installation])
    }

    pub fn has_collections(&self) -> Result<bool> {
        self.db
            .prepare_cached("SELECT 1 FROM replica WHERE kind='key_collection'")?
            .exists([])
    }

    /// Read one consistent frame even if another window is syncing to this file.
    pub(crate) fn view(&self) -> Result<View> {
        let tx = self.db.unchecked_transaction()?;
        let view = View {
            rows: self.rows()?,
            pending: self.pending()?,
            restores: restores(&tx)?,
        };
        tx.commit()?;
        Ok(view)
    }

    pub fn rows(&self) -> Result<Vec<Row>> {
        let mut q = self
            .db
            .prepare_cached("SELECT kind,id,rev,json FROM replica ORDER BY kind,id")?;
        let rows = q.query_map([], |r| {
            Ok(Row {
                kind: r.get(0)?,
                id: r.get(1)?,
                rev: r.get(2)?,
                data: json(r.get(3)?),
            })
        })?;
        rows.collect()
    }

    /// Replace the whole replica and move the checkpoint, all or nothing.
    pub fn replace(&mut self, ws: &str, rows: &[Row], seq: &str, epoch: &str) -> Result<()> {
        self.replace_from(ws, rows, seq, epoch, None)
    }
    pub(crate) fn replace_from(
        &mut self,
        ws: &str,
        rows: &[Row],
        seq: &str,
        epoch: &str,
        restores: Option<&str>,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM replica", [])?;
        for r in rows {
            put(&tx, r)?;
        }
        checkpoint(&tx, ws, seq, epoch, restores)?;
        tx.commit()
    }

    /// Apply ordered deltas and move the checkpoint in one transaction.
    pub fn apply(&mut self, ws: &str, deltas: &[Delta], seq: &str, epoch: &str) -> Result<()> {
        self.apply_from(ws, deltas, seq, epoch, None)
    }
    pub(crate) fn apply_from(
        &mut self,
        ws: &str,
        deltas: &[Delta],
        seq: &str,
        epoch: &str,
        restores: Option<&str>,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        for d in deltas {
            match d {
                Delta::Upsert(r) => put(&tx, r)?,
                Delta::Remove { kind, id } => {
                    tx.execute(
                        "DELETE FROM replica WHERE kind=?1 AND id=?2",
                        params![kind, id],
                    )?;
                }
            }
        }
        checkpoint(&tx, ws, seq, epoch, restores)?;
        tx.commit()
    }

    pub(crate) fn restore_counter(&self) -> Result<Option<String>> {
        restores(&self.db)
    }

    /// Saved cursor and epoch.
    pub fn checkpoint(&self, ws: &str) -> Result<Option<(String, String)>> {
        self.db
            .query_row(
                "SELECT seq,epoch FROM checkpoint WHERE workspace=?1 AND kinds=?2",
                [ws, REPLICA_KINDS],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    /// A replayed receipt or restored server can reuse a sequence we
    /// already passed. Keep the last replica until its replacement arrives.
    pub(crate) fn refresh_snapshot(&self) -> Result<()> {
        self.db
            .execute("UPDATE checkpoint SET seq='0' WHERE workspace=?1", [MAIN])?;
        Ok(())
    }

    /// Forget the rows and the cursor, not whose replica this is.
    pub fn reset(&mut self) -> Result<()> {
        self.db
            .execute_batch("DELETE FROM replica; UPDATE checkpoint SET seq='0',epoch='';")
    }

    pub fn push(&mut self, p: &Pending) -> Result<()> {
        self.push_replacing(p, None, restores(&self.db)?.as_deref())
    }
    /// Only retire a refused draft once its replacement is on disk.
    pub(crate) fn push_replacing(
        &mut self,
        p: &Pending,
        replaces: Option<&str>,
        restores: Option<&str>,
    ) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::insert(&tx, p, restores)?;
        if let Some(key) = replaces {
            tx.execute("DELETE FROM conflicts WHERE key=?1", [key])?;
        }
        tx.commit()
    }
    fn insert(db: &Connection, p: &Pending, restores: Option<&str>) -> Result<()> {
        // Each edit needs its own base. A pull can replace the replica before
        // this write gets its turn, including between two delivery attempts.
        let mut input = p.input.clone();
        let mut base = p.base_rev.clone();
        let before = if matches!(p.op.as_str(), "issue.update" | "issue.transition") {
            db.query_row(
                "SELECT json FROM replica WHERE kind='issue' AND id=?1 AND rev=?2",
                params![p.input["id"].as_str(), p.base_rev],
                |r| {
                    let row = json(r.get(0)?);
                    let mut fields = serde_json::Map::new();
                    if p.op == "issue.transition" {
                        fields.insert("status".into(), row["status"].clone());
                    } else if let Some(patch) = p.input["patch"].as_object() {
                        for k in patch.keys() {
                            fields.insert(k.clone(), row[k].clone());
                        }
                    }
                    // A second offline edit to the same field starts from the
                    // first local value, even if neither has been sent yet.
                    let mut earlier = db.prepare_cached(
                        "SELECT input,base_rev FROM pending WHERE op IN ('issue.update','issue.transition')
                         AND json_extract(input,'$.id')=?1 AND json_type(input,'$.evidence') IS NULL
                         ORDER BY order_no",
                    )?;
                    let edits =
                        earlier.query_map([p.input["id"].as_str()], |r| Ok((json(r.get(0)?),r.get::<_, String>(1)?)))?;
                    for edit in edits {
                        let (edit,rev) = edit?;
                        let patch = edit.get("patch").unwrap_or(&edit);
                        for (k, value) in &mut fields {
                            if let Some(previous) = patch.get(k) {
                                *value = previous.clone();
                                // The overlay hid this field. The user has never seen
                                // the newer revision underneath it.
                                if rev.parse::<u64>().ok() < base.parse::<u64>().ok() {
                                    base.clone_from(&rev);
                                    input["expected"] = Value::String(rev.clone());
                                }
                            }
                        }
                    }
                    Ok(Value::Object(fields).to_string())
                },
            )
            .optional()?
        } else {
            None
        };
        db.execute(
            "INSERT INTO pending(key,op,input,base_rev,before_json,order_no,restores)
             VALUES(?1,?2,?3,?4,?5,(SELECT coalesce(max(order_no),0)+1 FROM pending),?6)",
            params![p.key, p.op, input.to_string(), base, before, restores],
        )?;
        Ok(())
    }

    pub(crate) fn next_write(
        &self,
        blocked: &std::collections::HashSet<String>,
    ) -> Result<Option<Delivery>> {
        let mut q = self.db.prepare_cached(
            "SELECT key,op,input,base_rev,coalesce(attempt,key),restores FROM pending ORDER BY order_no",
        )?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let p = pending_row(row)?;
            if !blocked.contains(p.subject()) {
                return Ok(Some(Delivery {
                    write: p,
                    attempt: row.get(4)?,
                    restores: row.get(5)?,
                }));
            }
        }
        Ok(None)
    }
    /// Reconcile a definitive refusal with the intent still on disk.
    /// The object may already have the desired value from another client.
    pub(crate) fn resolve(&self, p: &Pending, rev: Option<&str>) -> Result<Resolution> {
        let undo = self
            .db
            .query_row(
                "SELECT undo_after FROM pending WHERE key=?1 AND base_rev=?2",
                params![p.key, p.base_rev],
                |r| r.get::<_, bool>(0),
            )
            .optional()?;
        if undo != Some(false) {
            return Ok(Resolution::Done);
        }
        let Some(patch) = p.issue_patch() else {
            return Ok(Resolution::Compare);
        };
        let Some(fields) = patch.as_object().filter(|m| !m.is_empty()) else {
            return Ok(Resolution::Compare);
        };
        if p.input.get("evidence").is_some() {
            return Ok(Resolution::Compare);
        }
        if let Some(rev) = rev {
            let values = self
                .db
                .query_row(
                    "SELECT before_json,json FROM pending JOIN replica
             ON kind='issue' AND id=?2 AND rev=?3 WHERE key=?1",
                    params![p.key, p.subject(), rev],
                    |r| Ok((r.get::<_, Option<String>>(0)?.map(json), json(r.get(1)?))),
                )
                .optional()?;
            let Some((before, current)) = values else {
                return Ok(Resolution::Compare);
            };
            if fields.iter().all(|(k, v)| current[k] == *v) {
                return Ok(Resolution::Done);
            }
            // Old queues have no saved base. Never guess what the user saw.
            if before.is_some_and(|old| {
                fields
                    .iter()
                    .all(|(k, v)| current[k] == *v || old.get(k) == Some(&current[k]))
            }) {
                return Ok(Resolution::Rebase);
            }
        }
        let mut later = self.db.prepare_cached(
            "SELECT key,op,input,base_rev FROM pending WHERE order_no >
             (SELECT order_no FROM pending WHERE key=?1) AND json_extract(input,'$.id')=?2
             AND json_type(input,'$.evidence') IS NULL AND undo_after=0",
        )?;
        for next in later.query_map(params![p.key, p.subject()], pending_row)? {
            if let Some(newer) = next?.issue_patch()
                && fields.keys().all(|k| newer.get(k).is_some())
            {
                return Ok(Resolution::Done);
            }
        }
        Ok(Resolution::Compare)
    }

    pub(crate) fn retire(&self, p: &Pending) -> Result<()> {
        self.db.execute(
            "DELETE FROM pending WHERE key=?1 AND base_rev=?2",
            params![p.key, p.base_rev],
        )?;
        Ok(())
    }

    /// The original attempt was definitively refused. Keep the local undo key
    /// and queue position, but commit a new idempotency key with the new bytes.
    pub fn rebase(&self, p: &Pending, rev: &str) -> Result<()> {
        self.db.execute(
            "UPDATE pending SET base_rev=?2,input=json_set(input,'$.expected',?2),attempt=?3
             WHERE key=?1 AND base_rev=?4 AND undo_after=0",
            params![p.key, rev, uuid::Uuid::new_v4().to_string(), p.base_rev],
        )?;
        Ok(())
    }

    pub fn pending(&self) -> Result<Vec<Pending>> {
        queue(&self.db)
    }

    fn inverse(tx: &Connection, event: &str) -> Result<()> {
        Self::insert(
            tx,
            &Pending {
                key: uuid::Uuid::new_v4().to_string(),
                op: "event.undo".into(),
                input: serde_json::json!({"event_id":event}),
                base_rev: "0".into(),
            },
            restores(tx)?.as_deref(),
        )
    }

    /// Cancel a whole local action. A missing reply is not proof of non-delivery:
    /// in that case keep the original key and invert its receipt when it arrives.
    pub fn undo(
        &mut self,
        keys: &[String],
        done: &std::collections::HashMap<String, String>,
        uncertain: &std::collections::HashSet<String>,
    ) -> Result<bool> {
        let tx = self.db.transaction()?;
        let mut queued = false;
        for key in keys.iter().rev() {
            if let Some(event) = done.get(key) {
                Self::inverse(&tx, event)?;
                queued = true;
            } else if uncertain.contains(key) {
                tx.execute("UPDATE pending SET undo_after=1 WHERE key=?1", [key])?;
                queued = true;
            } else if tx.execute("DELETE FROM pending WHERE key=?1", [key])? == 0 {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        tx.commit()?;
        Ok(queued)
    }

    pub fn settle(
        &mut self,
        key: &str,
        event: Option<&str>,
        advance: Option<(&str, &str, &str)>,
    ) -> Result<bool> {
        let tx = self.db.transaction()?;
        // Only later, unsent writes can follow this receipt. Persist their exact
        // new input before the first POST so replay cannot change the payload.
        if let Some((id, from, to)) = advance {
            tx.execute(
                "UPDATE pending SET base_rev=?3,input=json_set(input,'$.expected',?3)
                WHERE order_no > (SELECT order_no FROM pending WHERE key=?4)
                AND json_extract(input,'$.id')=?1 AND json_extract(input,'$.expected')=?2",
                params![id, from, to, key],
            )?;
        }
        // Another window may have settled this same idempotent receipt.
        let inverse: bool = tx
            .query_row(
                "DELETE FROM pending WHERE key=?1 RETURNING undo_after",
                [key],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false);
        if inverse && let Some(event) = event {
            Self::inverse(&tx, event)?;
        }
        tx.commit()?;
        Ok(inverse)
    }

    /// A rejected write leaves the queue and is kept for Retry.
    pub fn conflict(&mut self, p: &Pending, remote: &Value) -> Result<()> {
        let tx = self.db.transaction()?;
        if tx.execute(
            "DELETE FROM pending WHERE key=?1 AND base_rev=?2",
            params![p.key, p.base_rev],
        )? == 0
        {
            return Ok(());
        }
        let local = serde_json::json!({ "op": p.op, "input": p.input });
        tx.execute(
            "INSERT OR REPLACE INTO conflicts(key,local,remote) VALUES(?1,?2,?3)",
            params![p.key, local.to_string(), remote.to_string()],
        )?;
        tx.commit()
    }

    pub fn conflicts(&self) -> Result<Vec<(String, Value, Value)>> {
        let mut q = self.db.prepare_cached(
            "SELECT key,local,remote FROM conflicts
                WHERE coalesce(json_extract(local,'$.kept'),0)=0 ORDER BY rowid",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, json(r.get(1)?), json(r.get(2)?))))?;
        rows.collect()
    }

    pub fn keep(&self, key: &str, kept: bool) -> Result<bool> {
        self.db
            .execute(
                "UPDATE conflicts SET local=json_set(local,'$.kept',?2) WHERE key=?1",
                params![key, kept],
            )
            .map(|n| n != 0)
    }

    /// Requeue and remove the conflict in one transaction. If the disk fills up,
    /// the original edit is still available.
    pub fn retry(&mut self, key: &str, new_key: &str) -> Result<bool> {
        let tx = self.db.transaction()?;
        let found = tx
            .query_row(
                "DELETE FROM conflicts WHERE key=?1 RETURNING local,remote",
                [key],
                |r| Ok((json(r.get(0)?), json(r.get(1)?))),
            )
            .optional()?;
        let Some((local, remote)) = found else {
            return Ok(false);
        };
        let mut input = local["input"].clone();
        let rev = remote["current_rev"]
            .as_str()
            .or(input["expected"].as_str())
            .unwrap_or("0")
            .to_string();
        if input.get("expected").is_some() {
            input["expected"] = serde_json::json!(rev);
        }
        Self::insert(
            &tx,
            &Pending {
                key: new_key.into(),
                op: local["op"]
                    .as_str()
                    .ok_or(rusqlite::Error::InvalidQuery)?
                    .into(),
                input,
                base_rev: rev,
            },
            restores(&tx)?.as_deref(),
        )?;
        tx.commit()?;
        Ok(true)
    }
}

fn json(s: String) -> Value {
    serde_json::from_str(&s).unwrap_or(Value::Null)
}
pub(crate) fn known_kind(kind: &str) -> bool {
    REPLICA_KINDS.split_ascii_whitespace().any(|k| k == kind)
}
fn put(tx: &Connection, r: &Row) -> Result<()> {
    if !known_kind(&r.kind) {
        return Ok(());
    }
    tx.prepare_cached("INSERT OR REPLACE INTO replica(kind,id,rev,json) VALUES(?1,?2,?3,?4)")?
        .execute(params![r.kind, r.id, r.rev, r.data.to_string()])?;
    Ok(())
}
fn restores(db: &Connection) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT restores FROM checkpoint WHERE workspace=?1",
            [MAIN],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}
fn checkpoint(
    tx: &Connection,
    ws: &str,
    seq: &str,
    epoch: &str,
    restores: Option<&str>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO checkpoint(workspace,seq,epoch,kinds,restores) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(workspace) DO UPDATE SET seq=excluded.seq,epoch=excluded.epoch,kinds=excluded.kinds,restores=excluded.restores",
        params![ws, seq, epoch, REPLICA_KINDS,restores],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "00000000-0000-4000-8000-00000000000a";
    const B: &str = "00000000-0000-4000-8000-00000000000b";
    const C: &str = "00000000-0000-4000-8000-00000000000c";

    fn row(id: &str, rev: &str) -> Row {
        Row {
            kind: "issue".into(),
            id: id.into(),
            rev: rev.into(),
            data: json!({"title": id, "rev": rev}),
        }
    }

    #[test]
    fn synced_objects_and_removals_need_a_uuid() {
        let object = |id: Value| json!({"kind": "issue", "id": id, "rev": "2", "data": {}});
        let gone = |id: Value| json!({"type": "remove", "kind": "issue", "id": id, "rev": "2"});
        for id in [
            json!("i1"),
            json!(""),
            json!(7),
            json!(null),
            json!(&A[1..]),
            json!(format!("{A}0")),
            json!(format!(" {A}")),
            json!(A.replace('a', "g")),
        ] {
            assert_eq!(Row::parse(&object(id.clone())), None, "{id}");
            let upsert = json!({"type": "upsert", "row": object(id.clone())});
            assert_eq!(Delta::parse(&upsert), None, "{id}");
            assert_eq!(Delta::parse(&gone(id.clone())), None, "{id}");
        }
        // However it is spelled, a removal finds its row.
        let mut s = Store::open(None).unwrap();
        let kept = Row::parse(&object(json!(A))).unwrap();
        let other = Row::parse(&object(json!(B))).unwrap();
        s.replace("ws", &[kept, other.clone()], "7", "1").unwrap();
        let gone = Delta::parse(&gone(json!(A.to_uppercase()))).unwrap();
        s.apply("ws", &[gone], "8", "1").unwrap();
        assert_eq!(s.rows().unwrap(), vec![other]);
    }

    #[test]
    fn undo_is_atomic_and_waits_for_an_uncertain_receipt() {
        let mut s = Store::open(None).unwrap();
        let write = |key: &str| Pending {
            key: key.into(),
            op: "issue.comment".into(),
            input: json!({}),
            base_rev: "0".into(),
        };
        s.push(&write("first")).unwrap();
        s.push(&write("second")).unwrap();
        let keys = ["first".into(), "second".into()];
        let done = [("first".into(), "old".into())].into();
        let uncertain = ["second".into()].into();
        s.db.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON pending BEGIN SELECT RAISE(ABORT,'full'); END;",
        )
        .unwrap();
        assert!(s.undo(&keys, &done, &Default::default()).is_err());
        assert_eq!(s.pending().unwrap(), [write("first"), write("second")]);
        s.db.execute_batch("DROP TRIGGER full").unwrap();
        assert!(s.undo(&keys[1..], &done, &uncertain).unwrap());
        assert!(s.settle("second", Some("new"), None).unwrap());
        assert!(!s.settle("second", Some("new"), None).unwrap());
        let queue = s.pending().unwrap();
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[0], write("first"));
        assert_eq!(queue[1].op, "event.undo");
        assert_eq!(queue[1].input, json!({"event_id":"new"}));
    }

    #[test]
    fn retry_keeps_the_restore_counter_of_the_edit_until_the_user_resubmits() {
        let mut s = Store::open(None).unwrap();
        s.replace_from(MAIN, &[row(A, "1")], "5", "1", Some("8"))
            .unwrap();
        let p = Pending {
            key: "edit".into(),
            op: "issue.update".into(),
            input: json!({"id":A,"expected":"1","patch":{"title":"Mine"}}),
            base_rev: "1".into(),
        };
        let shown = s.view().unwrap();
        s.replace_from(MAIN, &[row(A, "2")], "6", "2", Some("9"))
            .unwrap();
        // Another window has already refreshed the file before this edit arrives.
        s.push_replacing(&p, None, shown.restores.as_deref())
            .unwrap();
        s.rebase(&p, "2").unwrap();
        let next = s.next_write(&Default::default()).unwrap().unwrap();
        assert_eq!(next.restores.as_deref(), Some("8"));
        s.conflict(&next.write, &json!({"code":"cursor_expired"}))
            .unwrap();
        assert!(s.retry("edit", "again").unwrap());
        assert_eq!(
            s.next_write(&Default::default())
                .unwrap()
                .unwrap()
                .restores
                .as_deref(),
            Some("9")
        );
    }

    #[test]
    fn stale_edits_are_compared_to_the_last_intent() {
        let mut s = Store::open(None).unwrap();
        let write = |key: &str, title: &str| Pending {
            key: key.into(),
            op: "issue.update".into(),
            base_rev: "1".into(),
            input: json!({"id":A,"expected":"1","patch":{"title":title}}),
        };
        s.replace(MAIN, &[row(A, "1")], "1", "1").unwrap();
        let first = write("first", "One");
        let last = write("last", "Two");
        s.push(&first).unwrap();
        s.push(&last).unwrap();
        let mut remote = row(A, "2");
        s.replace(MAIN, &[remote.clone()], "2", "1").unwrap();
        assert!(matches!(
            s.resolve(&first, Some("2")).unwrap(),
            Resolution::Rebase
        ));
        remote.data["title"] = json!("Two");
        s.replace(MAIN, &[remote], "2", "1").unwrap();
        for p in [&first, &last] {
            assert!(matches!(s.resolve(p, Some("2")).unwrap(), Resolution::Done));
        }
        let keys = [last.key.clone()];
        s.undo(&keys, &Default::default(), &keys.clone().into())
            .unwrap();
        assert!(matches!(s.resolve(&last, None).unwrap(), Resolution::Done));
    }

    #[test]
    fn unknown_rows_advance_the_cursor_until_the_app_knows_the_kind() {
        let mut s = Store::open(None).unwrap();
        let mut future = row(A, "1");
        future.kind = "future_object".into();
        s.replace(MAIN, &[future.clone(), row(B, "1")], "1", "1")
            .unwrap();
        s.apply(MAIN, &[Delta::Upsert(future)], "2", "1").unwrap();
        assert_eq!(s.rows().unwrap(), [row(B, "1")]);
        assert_eq!(s.checkpoint(MAIN).unwrap(), Some(("2".into(), "1".into())));
        s.db.execute("UPDATE checkpoint SET kinds='older app'", [])
            .unwrap();
        assert_eq!(s.checkpoint(MAIN).unwrap(), None);
    }

    #[test]
    fn local_inventory() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&mut db).unwrap();
        init(&mut db).unwrap();
        let tables: String = db
            .query_row(
                "SELECT group_concat(name, ',' ORDER BY name) FROM sqlite_schema WHERE type='table'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, "checkpoint,conflicts,pending,replica");
    }

    #[test]
    fn four_tables_round_trip_across_a_restart() {
        let dir = std::env::temp_dir().join(format!("zack-app-{}", uuid::Uuid::new_v4()));
        let path = dir.join("replica.db");
        let write = |n: &str| Pending {
            key: format!("k{n}"),
            op: "issue.update".into(),
            input: json!({"id": n}),
            base_rev: "1".into(),
        };
        {
            let mut s = Store::open(Some(&path)).unwrap();
            s.replace("ws", &[row(A, "1"), row(B, "1")], "7", "1")
                .unwrap();
            s.apply(
                "ws",
                &[
                    Delta::Upsert(row(A, "2")),
                    Delta::Remove {
                        kind: "issue".into(),
                        id: B.into(),
                    },
                ],
                "9",
                "1",
            )
            .unwrap();
            for n in ["2", "1", "3"] {
                s.push(&write(n)).unwrap();
            }
            s.settle("k1", None, None).unwrap();
            s.conflict(&write("2"), &json!({"current_rev": "5"}))
                .unwrap();
        }
        let mut s = Store::open(Some(&path)).unwrap();
        assert_eq!(s.rows().unwrap(), vec![row(A, "2")]);
        assert_eq!(s.checkpoint("ws").unwrap(), Some(("9".into(), "1".into())));
        assert_eq!(s.pending().unwrap(), vec![write("3")]);
        let c = s.conflicts().unwrap();
        assert_eq!(
            (c.len(), c[0].0.as_str(), &c[0].2["current_rev"]),
            (1, "k2", &json!("5"))
        );
        s.db.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON pending BEGIN SELECT RAISE(ABORT,'full'); END;",
        )
        .unwrap();
        assert!(s.retry("k2", "replacement").is_err());
        assert!(s.push_replacing(&write("4"), Some("k2"), None).is_err());
        assert_eq!(s.conflicts().unwrap(), c);
        s.db.execute_batch("DROP TRIGGER full").unwrap();
        assert!(s.retry("k2", "replacement").unwrap());
        assert_eq!(s.pending().unwrap()[1].op, "issue.update");
        assert!(s.conflicts().unwrap().is_empty());
        drop(s);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_store_belongs_to_one_identity_for_good() {
        let who = |origin: &str, workspace: &str, actor: &str, connection: &str| Identity {
            origin: origin.into(),
            workspace_id: workspace.into(),
            actor_id: actor.into(),
            connection_id: connection.into(),
        };
        let me = who("https://z.example", "w", "a", "c");
        let others = [
            who("https://y.example", "w", "a", "c"),
            who("https://z.example", "x", "a", "c"),
            who("https://z.example", "w", "x", "c"),
            who("https://z.example", "w", "a", "x"),
            // The same letters, split differently.
            who("https://z.example", "wa", "", "c"),
        ];
        let mut s = Store::open(None).unwrap();
        assert!(!s.belongs_to(&me).unwrap());
        assert!(s.bind(&me).unwrap() && s.bind(&me).unwrap());
        s.replace(MAIN, &[row(A, "1")], "7", "1").unwrap();
        s.reset().unwrap();
        assert_eq!(s.checkpoint(MAIN).unwrap(), Some(("0".into(), "".into())));
        assert!(s.belongs_to(&me).unwrap());
        for other in &others {
            assert_ne!(other.file_name(), me.file_name());
            assert!(!s.bind(other).unwrap() && !s.belongs_to(other).unwrap());
        }

        // Rows and writes nobody signed are never adopted.
        let mut s = Store::open(None).unwrap();
        s.replace(MAIN, &[row(A, "1")], "7", "1").unwrap();
        assert!(!s.bind(&me).unwrap());
        let mut s = Store::open(None).unwrap();
        let write = Pending {
            key: "k".into(),
            op: "issue.update".into(),
            input: json!({}),
            base_rev: "1".into(),
        };
        s.push(&write).unwrap();
        assert!(!s.bind(&me).unwrap());
    }

    #[test]
    fn a_proof_outlives_a_reset_and_older_replicas_have_none() {
        let me = Identity {
            origin: "https://z.example".into(),
            workspace_id: "w".into(),
            actor_id: "a".into(),
            connection_id: "c".into(),
        };
        let mut s = Store::open(None).unwrap();
        assert!(s.bind(&me).unwrap() && !s.is_proven("key").unwrap());
        s.prove("key").unwrap();
        s.replace(MAIN, &[row(A, "1")], "7", "1").unwrap();
        s.reset().unwrap();
        assert!(s.is_proven("key").unwrap() && !s.is_proven("other").unwrap());

        // The bound replicas of the last version had no such column.
        s.db.execute_batch("ALTER TABLE checkpoint DROP COLUMN proven")
            .unwrap();
        init(&mut s.db).unwrap();
        assert!(s.belongs_to(&me).unwrap() && !s.is_proven("key").unwrap());
    }

    #[test]
    fn a_failed_page_leaves_the_replica_alone() {
        let mut s = Store::open(None).unwrap();
        s.replace("ws", &[row(A, "1")], "7", "1").unwrap();
        s.db.execute_batch(
            "CREATE TRIGGER no BEFORE INSERT ON checkpoint BEGIN SELECT raise(ABORT,'x'); END;",
        )
        .unwrap();
        assert!(s.replace("ws", &[row(C, "1")], "8", "1").is_err());
        assert_eq!(s.rows().unwrap(), vec![row(A, "1")]);
    }
}
