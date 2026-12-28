//! A person's work survives a new approval. Receipts, unlike work, belong to one connection.
use super::*;
use serde_json::json;

impl Identity {
    pub(crate) fn work_file(&self) -> String {
        if self.actor_id.is_empty() {
            return self.file_name();
        }
        let parts = [&self.origin, &self.workspace_id, &self.actor_id];
        format!("work-{}.sqlite3", hex(json!(parts).to_string()))
    }
}

pub(super) fn bound(path: &Path) -> bool {
    path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
        let hash = s.strip_prefix("work-").unwrap_or(s);
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

pub(super) fn migrate(db: &Connection) -> Result<()> {
    if !db
        .prepare("SELECT 1 FROM pragma_table_info('checkpoint') WHERE name='imports'")?
        .exists([])?
    {
        db.execute_batch("ALTER TABLE checkpoint ADD COLUMN imports TEXT NOT NULL DEFAULT '[]'")?;
    }
    if !db
        .prepare("SELECT 1 FROM pragma_table_info('pending') WHERE name='sent_on'")?
        .exists([])?
    {
        // Old queues carry no evidence of *non*-delivery.
        db.execute_batch("ALTER TABLE pending ADD COLUMN sent_on TEXT NOT NULL DEFAULT '';
            UPDATE pending SET sent_on=coalesce((SELECT connection_id FROM checkpoint WHERE workspace='main'),'?')")?;
    }
    Ok(())
}

pub(crate) fn export(path: &Path) -> Result<Vec<Value>> {
    let mut source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let db = source.transaction()?;
    let mut edits: Vec<_> = read_queue(&db)?
        .into_iter()
        .map(|p| json!({"key":p.key,"op":p.op,"input":p.input,"base_rev":p.base_rev}))
        .collect();
    if db
        .prepare("SELECT 1 FROM sqlite_schema WHERE name='conflicts'")?
        .exists([])?
    {
        let mut q = db.prepare(
            "SELECT json_set(json_remove(local,'$.before'),'$.key',key) FROM conflicts
             WHERE coalesce(json_extract(local,'$.kept'),0)=0 ORDER BY rowid",
        )?;
        for entry in q.query_map([], |r| r.get(0).map(super::json))? {
            edits.push(entry?);
        }
    }
    Ok(edits)
}

fn owner(db: &Connection, who: &Identity) -> Result<Option<String>> {
    db.query_row(
        "SELECT connection_id FROM checkpoint WHERE workspace=?1
         AND origin=?2 AND workspace_id=?3 AND actor_id=?4",
        params![MAIN, who.origin, who.workspace_id, who.actor_id],
        |r| r.get(0),
    )
    .optional()
}

impl Store {
    fn directory(&self, who: &Identity) -> Option<PathBuf> {
        let file = Path::new(self.db.path()?);
        (!who.actor_id.is_empty() && file.file_name()?.to_str()? == who.work_file())
            .then(|| file.parent().unwrap().to_owned())
    }
    /// Only the canonical person file can change connections, never an arbitrary path.
    pub(crate) fn same_person(&self, who: &Identity) -> Result<bool> {
        Ok(self.directory(who).is_some() && owner(&self.db, who)?.is_some())
    }

    /// Called only after whoami. Keep the sources read-only. Work and the record of which
    /// sources have already been taken over commit together, even across competing starts.
    pub(crate) fn resume(&mut self, who: &Identity) -> Result<bool> {
        let Some(dir) = self.directory(who) else {
            return self.belongs_to(who);
        };
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(previous) = owner(&tx, who)? else {
            return Ok(false);
        };
        let mut sources: Vec<String> = tx
            .query_row(
                "SELECT imports FROM checkpoint WHERE workspace=?1",
                [MAIN],
                |r| r.get::<_, String>(0),
            )
            .and_then(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))?;
        let initial = sources.len();
        let unreadable = |_| rusqlite::Error::InvalidPath(dir.clone());
        let mut files = std::fs::read_dir(&dir)
            .map_err(unreadable)?
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(unreadable)?;
        files.sort_by_key(std::fs::DirEntry::file_name);
        for entry in files {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
                continue;
            };
            if !bound(&path)
                || !name.ends_with(".sqlite3")
                || name.starts_with("work-")
                || sources.iter().any(|s| s == name)
                || !entry.file_type().map_err(unreadable)?.is_file()
            {
                continue;
            }
            let mut source = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let read = source.transaction()?;
            if !read
                .prepare(
                    "SELECT 1 FROM pragma_table_info('checkpoint') WHERE name='connection_id'",
                )?
                .exists([])?
            {
                continue;
            }
            let Some(connection_id) = owner(&read, who)? else {
                continue;
            };
            let old = Identity {
                connection_id,
                ..who.clone()
            };
            if old.file_name() != name {
                continue;
            }
            import(&tx, &read, &old.connection_id)?;
            sources.push(name.into());
        }
        if previous != who.connection_id || sources.len() != initial {
            fix_old_queue(&tx)?;
            tx.execute(
                "UPDATE checkpoint SET connection_id=?1,imports=?2,proven=NULL WHERE workspace=?3",
                params![who.connection_id, json!(sources).to_string(), MAIN],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// A crash before this commit means nothing was sent. After it, only the indicated
    /// connection can safely retry the same bytes with the same receipt key.
    pub(crate) fn sending(&self, p: &Pending, attempt: &str, connection: &str) -> Result<bool> {
        self.db.execute("UPDATE pending SET sent_on=?1 WHERE key=?2 AND base_rev=?3 AND coalesce(attempt,key)=?4
                AND sent_on IN ('',?1) AND EXISTS(SELECT 1 FROM checkpoint WHERE workspace=?5 AND connection_id=?1)",
            params![connection,p.key,p.base_rev,attempt,MAIN]).map(|n|n==1)
    }

    pub(crate) fn needs_recovery(&self, connection: &str) -> Result<bool> {
        self.db
            .prepare_cached("SELECT 1 FROM pending WHERE sent_on NOT IN ('',?1)")?
            .exists([connection])
    }
}

fn import(db: &Connection, source: &Connection, connection: &str) -> Result<()> {
    let mut pending = source.prepare("SELECT * FROM pending ORDER BY order_no")?;
    let mut rows = pending.query([])?;
    while let Some(row) = rows.next()? {
        let optional = |field: &str| -> Result<Option<String>> {
            match row.as_ref().column_index(field) {
                Ok(i) => row.get(i),
                Err(_) => Ok(None),
            }
        };
        let undo = row
            .as_ref()
            .column_index("undo_after")
            .ok()
            .map(|i| row.get::<_, bool>(i))
            .transpose()?
            .unwrap_or(false);
        db.execute("INSERT INTO pending(key,op,input,base_rev,order_no,attempt,before_json,restores,undo_after,sent_on)
            VALUES(?1,?2,?3,?4,(SELECT coalesce(max(order_no),0)+1 FROM pending),?5,?6,?7,?8,?9)
            ON CONFLICT(key) DO NOTHING",
            params![row.get::<_,String>("key")?,row.get::<_,String>("op")?,row.get::<_,String>("input")?,
                row.get::<_,String>("base_rev")?,optional("attempt")?,optional("before_json")?,optional("restores")?,
                undo,optional("sent_on")?.as_deref().unwrap_or(connection)])?;
    }
    let mut questions = source.prepare("SELECT key,local,remote FROM conflicts ORDER BY rowid")?;
    let mut rows = questions.query([])?;
    while let Some(row) = rows.next()? {
        let (key, mut local, remote) = (
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        );
        if key == DRAFTS
            && let Some(mut old) = db
                .query_row("SELECT local FROM conflicts WHERE key=?1", [DRAFTS], |r| {
                    r.get(0).map(super::json)
                })
                .optional()?
        {
            combine(
                &mut old["input"],
                &super::json(local)["input"],
                &Value::Null,
            );
            local = old.to_string();
        }
        db.execute(
            "INSERT INTO conflicts(key,local,remote) VALUES(?1,?2,?3)
            ON CONFLICT(key) DO UPDATE SET local=excluded.local WHERE key='drafts'",
            params![key, local, remote],
        )?;
    }
    Ok(())
}

// A second window may have saved text after this one opened. Only replace what
// this window actually saw. Keep both versions of a colliding field for editing.
fn combine(into: &mut Value, other: &Value, seen: &Value) {
    if other == seen || other == into {
        return;
    }
    if into == seen {
        *into = other.clone();
        return;
    }
    match (into, other) {
        (a @ Value::Null, Value::Object(_)) => {
            *a = json!({});
            combine(a, other, seen);
        }
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                if seen[k] != *v {
                    combine(a.entry(k.clone()).or_insert(Value::Null), v, &seen[k]);
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for v in b {
                if !a.contains(v) && !seen.as_array().is_some_and(|s| s.contains(v)) {
                    a.push(v.clone());
                }
            }
        }
        (Value::String(a), Value::String(b)) => {
            a.push_str("\n\n");
            a.push_str(b);
        }
        (a @ Value::Null, b) => *a = b.clone(),
        _ => {}
    }
}

impl Store {
    pub(crate) fn save_drafts(
        &mut self,
        drafts: Option<&Value>,
        seen: Option<&Value>,
    ) -> Result<()> {
        if drafts == seen {
            return Ok(());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let other = tx
            .query_row(
                "SELECT json_extract(local,'$.input') FROM conflicts WHERE key=?1",
                [DRAFTS],
                |r| r.get(0).map(super::json),
            )
            .optional()?;
        let mut next = drafts.cloned().unwrap_or_default();
        if let Some(other) = other {
            combine(&mut next, &other, seen.unwrap_or(&Value::Null));
        }
        Self::write_drafts(&tx, (!next.is_null()).then_some(&next))?;
        tx.commit()
    }

    /// Compare only with the server snapshot, never the optimistic overlay. Never infer
    /// delivery from an object with the same id in another restore generation.
    pub(crate) fn reconcile(&mut self, who: &Identity) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if owner(&tx, who)?.as_ref() != Some(&who.connection_id) {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        let generation = restores(&tx)?;
        let waiting = tx
            .prepare(
                "SELECT key,op,input,base_rev,undo_after,restores,before_json FROM pending
             WHERE sent_on NOT IN ('',?1) ORDER BY order_no",
            )?
            .query_map([&who.connection_id], |r| {
                let p = pending_row(r)?;
                let text = if p.op == "event.undo" {
                    r.get::<_, Option<String>>(6)?.map(super::json)
                } else {
                    None
                };
                Ok((
                    p,
                    r.get::<_, bool>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    text,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        for (p, undo, epoch, undo_text) in waiting {
            let kind = match p.op.as_str() {
                "issue.create" => Some("issue"),
                "issue.comment" => Some("comment"),
                "request.ask" => Some("request"),
                "view.save" if p.input["expected"] == "0" => Some("saved_view"),
                // An edit queued behind a new contact or note can also have revision zero.
                "contact.save" if !p.input["project"].is_string() => None,
                "note.save" if !p.input["contact"].is_string() => None,
                op if p.is_save() && p.input["expected"] == "0" => replacement(op),
                _ => None,
            };
            let id = p.input["id"].as_str();
            let same = epoch.as_deref().unwrap_or("0") == generation.as_deref().unwrap_or("0");
            let exists = kind.is_some()
                && tx
                    .prepare_cached("SELECT 1 FROM replica WHERE kind=?1 AND id=?2")?
                    .exists(params![kind, id])?;
            // A proposed edit need not have changed the target row yet.
            let proposed = matches!(p.op.as_str(), "issue.create" | "issue.update" | "page.save")
                && tx.prepare_cached(
                    "SELECT 1 FROM replica WHERE kind='proposal' AND json_extract(json,'$.author')=?1
                     AND json_extract(json,'$.op')=?2 AND json_extract(json,'$.input')=?3"
                )?.exists(params![who.actor_id, p.op, p.input.to_string()])?;
            let delivered = exists || proposed;
            if same && ((!undo && delivered) || (undo && kind.is_some() && !delivered)) {
                tx.execute("DELETE FROM pending WHERE key=?1", [&p.key])?;
                continue;
            }
            if !undo && (p.input.get("expected").is_some() || kind.is_some() && id.is_some()) {
                // The original restore counter and revision still guard the operation.
                // Matching fields cannot establish whether a deadline was renewed.
                // Keep the revision guard, but do not automatically rebase that command.
                tx.execute(
                    "UPDATE pending SET sent_on='',before_json=CASE WHEN ?2 THEN NULL ELSE before_json END
                     WHERE key=?1",
                    params![p.key,p.has_command()]
                )?;
                continue;
            }
            // Never resend an original after Undo. Its inverse would require the missing
            // event id. Keep the text for review without inventing a receipt.
            let local = json!({"op":p.op,"input":p.input,"restores":epoch,"undo":undo,"undo_text":undo_text});
            tx.execute(
                "INSERT INTO conflicts(key,local,remote) VALUES(?1,?2,?3)",
                params![
                    p.key,
                    local.to_string(),
                    json!({"code":"delivery_unknown"}).to_string()
                ],
            )?;
            tx.execute("DELETE FROM pending WHERE key=?1", [&p.key])?;
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn person(connection: &str) -> Identity {
        Identity {
            origin: "https://z.example".into(),
            workspace_id: "one".into(),
            actor_id: "me".into(),
            connection_id: connection.into(),
        }
    }
    fn pending(key: &str, op: &str, input: Value) -> Pending {
        Pending {
            key: key.into(),
            op: op.into(),
            base_rev: input["expected"].as_str().unwrap_or("0").into(),
            input,
        }
    }
    #[test]
    fn takeover_is_atomic_for_two_windows_and_multiple_old_files() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("zack-app-{}", uuid::Uuid::new_v4()));
        let who = person("new");
        let file = dir.join(who.work_file());
        for login in ["one", "two"] {
            let old = person(login);
            let mut s = Store::open(Some(&dir.join(old.file_name())))?;
            assert!(s.bind(&old)?);
            let question = pending(
                &format!("q-{login}"),
                "issue.comment",
                json!({"body":login}),
            );
            s.push(&question)?;
            s.conflict(&question, &json!({"code":"invalid_input"}))?;
            s.set_drafts(Some(
                &json!({"comments":{"i":login},"dialogs":[{"title":login}]}),
            ))?;
            s.push_replacing(
                &pending(login, "event.undo", json!({"event_id":login})),
                None,
                Some("4"),
            )?;
            s.db.execute_batch("ALTER TABLE pending DROP COLUMN sent_on")?;
        }
        let other = Identity {
            actor_id: "you".into(),
            ..who.clone()
        };
        let mut theirs = Store::open(Some(&dir.join(other.file_name())))?;
        assert!(theirs.bind(&other)?);
        // Reading anything beyond this person's checkpoint would fail.
        theirs
            .db
            .execute_batch("DROP TABLE pending; DROP TABLE conflicts")?;
        drop(theirs);
        let mut first = Store::open(Some(&file))?;
        let initial = person("first");
        assert!(first.bind(&initial)?);
        first.prove("old")?;
        let existing = pending("already here", "issue.comment", json!({"body":"waiting"}));
        first.push(&existing)?;
        let typed = json!({"comments":{"here":"in this file"}});
        first.set_drafts(Some(&typed))?;
        assert!(!first.same_person(&other)?);
        first.db.execute_batch("CREATE TRIGGER stop BEFORE UPDATE OF imports ON checkpoint BEGIN SELECT RAISE(ABORT,'crash'); END;")?;
        assert!(first.resume(&who).is_err());
        assert_eq!(first.pending()?.as_slice(), std::slice::from_ref(&existing));
        assert!(first.conflicts()?.is_empty());
        assert_eq!(first.drafts()?, Some(typed));
        assert!(first.belongs_to(&initial)? && first.is_proven("old")?);
        first.db.execute_batch("DROP TRIGGER stop")?;
        drop(first);
        let mut first = Store::open(Some(&file))?;
        let mut second = Store::open(Some(&file))?;
        std::thread::scope(|scope| {
            let one = scope.spawn(|| first.resume(&who));
            let two = scope.spawn(|| second.resume(&who));
            assert!(one.join().unwrap().unwrap() && two.join().unwrap().unwrap());
        });
        assert!(!first.is_proven("old")?);
        assert!(first.belongs_to(&who)?);
        let queue = first.pending()?;
        assert_eq!(queue.len(), 3);
        assert_eq!(queue[0], existing);
        assert_eq!(first.conflicts()?.len(), 2);
        let text = first.drafts()?.unwrap();
        assert_eq!(text["dialogs"].as_array().unwrap().len(), 2);
        let words = text["comments"]["i"].as_str().unwrap();
        assert!(words.contains("one") && words.contains("two"));
        assert_eq!(text["comments"]["here"], "in this file");
        assert_eq!(export(&file)?.len(), 6);
        first.settle(&existing.key, None, None)?;
        assert!(first.needs_recovery("new")?);
        first.replace_from(MAIN, &[], "10", "3", Some("5"))?;
        first.reconcile(&who)?;
        assert!(second.pending()?.is_empty());
        assert_eq!(second.conflicts()?.len(), 4);
        assert!(second.keep("one", true)?);
        assert!(second.retry("two", "again")?);
        assert!(!first.retry("two", "duplicate")?);
        let retry = first.next_write(&Default::default())?.unwrap();
        assert_eq!(retry.restores.as_deref(), Some("4"));
        assert_eq!(retry.write.input["event_id"], "two");
        assert!(!first.sending(&retry.write, "again", "first")?);
        assert!(second.sending(&retry.write, "again", "new")?);
        second.settle("again", None, None)?;
        second.set_drafts(None)?;
        assert!(first.resume(&who)?);
        assert!(first.pending()?.is_empty() && first.drafts()?.is_none());
        assert_eq!(first.conflicts()?.len(), 2);
        assert_eq!(export(&dir.join(person("two").file_name()))?.len(), 3);
        drop((first, second));
        std::fs::remove_dir_all(dir).unwrap();
        Ok(())
    }

    #[test]
    fn only_a_matching_server_object_confirms_a_lost_delivery() -> Result<()> {
        let mut s = Store::open(None)?;
        let who = person("old");
        assert!(s.bind(&who)?);
        let proposal = json!({"id":"page","expected":"1","title":"Mine"});
        let operations = [
            ("present", "issue.comment", json!({"id":"known"})),
            ("absent", "issue.comment", json!({"id":"missing"})),
            ("other_restore", "issue.comment", json!({"id":"known"})),
            ("proposed", "page.save", proposal.clone()),
            (
                "changed",
                "issue.update",
                json!({"id":"i","expected":"1","patch":{"title":"Hi"}}),
            ),
            (
                "cancelled",
                "issue.comment",
                json!({"id":"known","body":"Undo this"}),
            ),
            ("never_sent", "event.undo", json!({"event_id":"e"})),
        ];
        for (key, op, input) in operations {
            let p = pending(key, op, input);
            s.push_replacing(
                &p,
                None,
                Some(if key == "other_restore" { "1" } else { "2" }),
            )?;
            if key != "never_sent" {
                assert!(s.sending(&p, key, "old")?);
            }
        }
        assert!(s.undo(
            &["cancelled".into()],
            &Default::default(),
            &Default::default()
        )?);
        assert!(!s.needs_recovery("old")?);
        s.db.execute("UPDATE checkpoint SET connection_id='new',proven=NULL", [])?;
        let row = |kind: &str, id: &str, data: Value| Row {
            kind: kind.into(),
            id: id.into(),
            rev: "1".into(),
            data,
        };
        s.replace_from(
            MAIN,
            &[
                row("comment", "known", json!({})),
                row("issue", "missing", json!({})),
                row(
                    "proposal",
                    "proposed",
                    json!({"author":"me","op":"page.save","input":proposal}),
                ),
            ],
            "10",
            "1",
            Some("2"),
        )?;
        s.reconcile(&person("new"))?;
        assert_eq!(
            s.pending()?
                .iter()
                .map(|p| p.key.clone())
                .collect::<Vec<_>>(),
            ["absent", "other_restore", "changed", "never_sent"]
        );
        assert_eq!(s.conflicts()?[0].1["input"]["body"], "Undo this");
        assert!(!s.retry("cancelled", "unwanted")?);
        assert_eq!(s.conflicts()?.len(), 1);
        assert!(!s.needs_recovery("new")?);
        Ok(())
    }

    #[test]
    fn closing_a_second_window_cannot_erase_the_first_windows_draft() -> Result<()> {
        let mut s = Store::open(None)?;
        let a = json!({"comments":{"one":"text A"}});
        let b = json!({"comments":{"two":"text B"}});
        s.save_drafts(Some(&a), None)?;
        s.save_drafts(Some(&b), None)?;
        assert_eq!(
            s.drafts()?,
            Some(json!({"comments":{"one":"text A","two":"text B"}}))
        );
        s.save_drafts(None, Some(&b))?;
        assert_eq!(s.drafts()?, Some(a));
        Ok(())
    }
}
