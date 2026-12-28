//! Wiki pages on their way to the server. An edit against a page that changed meanwhile is merged by
//! block. Where that is not possible it is kept, with both versions, until a person decides.
use super::{Fail, News, Pending, Res, Row, Worker, sql};
use crate::document;
use serde_json::{Value, json};
use std::collections::HashMap;

/// What a save says about a page. Everything a save leaves alone comes from the replica.
const FIELDS: [&str; 6] = ["slug", "title", "markdown", "project", "purpose", "scope"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub title: String,
    pub md: String,
}
impl Text {
    fn of(v: &Value) -> Self {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        Self {
            title: s("title"),
            md: s("markdown"),
        }
    }
}

/// An edit the server did not take. It stays on this machine, across restarts, until it is settled.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub key: String,
    pub page: String,
    /// The page the edit started from.
    pub base: Text,
    pub mine: Text,
    /// Why the server said no. `None` when somebody else changed the same place.
    pub why: Option<String>,
}

/// Commands about pages that are not writes.
pub enum PageCmd {
    /// The person decided. The kept edit is no longer needed.
    Settle(String),
    /// The kept edit went on being edited.
    Keep(Kept),
    History {
        page: String,
        cursor: Option<String>,
    },
    /// Answers once everything before it is in the store, or with the reason it is not.
    Stored(std::sync::mpsc::Sender<Result<(), String>>),
}

pub(super) fn is_save(p: &Pending) -> bool {
    p.op == "page.save"
}

/// Give the base of an edit every field the edit has, so an untouched one never looks changed.
pub(super) fn complete_base(p: &mut Pending, before: &Value, rows: &[Row]) {
    if !p.input["base"].is_object() {
        return;
    }
    let old = rows.iter().find(|r| p.input["id"] == r.id.as_str());
    for f in FIELDS {
        if p.input["base"].get(f).is_none() {
            let v = match (before.get(f), old) {
                (Some(_), Some(r)) => r.data.get(f).cloned(),
                _ => p.input.get(f).cloned(),
            };
            if let Some(v) = v {
                p.input["base"][f] = v;
            }
        }
    }
}

/// The edit as the person made it, before it was merged with what others wrote. A choice is about
/// that, never about words somebody else put into it on the way.
fn original(input: &Value) -> Value {
    let mut out = input.clone();
    let Some(Value::Object(own)) = out.as_object_mut().and_then(|o| o.remove("own")) else {
        return out;
    };
    for f in FIELDS.iter().chain(&["base", "expected"]) {
        match own.get(*f) {
            Some(v) => out[*f] = v.clone(),
            None => _ = out.as_object_mut().and_then(|o| o.remove(*f)),
        }
    }
    out
}

/// Put an edit on top of what the server has now. False when both changed the same place, and then
/// nothing about the edit changes.
fn rebase(p: &mut Pending, now: &Value) -> bool {
    let base = p.input["base"].clone();
    if !base.is_object() || !now["markdown"].is_string() {
        return false;
    }
    let mut input = p.input.clone();
    if input.get("own").is_none() {
        let own = FIELDS.iter().chain(&["base", "expected"]);
        let own = own.filter_map(|f| Some((f.to_string(), p.input.get(*f)?.clone())));
        input["own"] = Value::Object(own.collect());
    }
    for f in FIELDS {
        let [b, m, t] = [&base, &p.input, now].map(|v| v.get(f).unwrap_or(&Value::Null));
        let merged = match (f, document::field(b, m, t)) {
            (_, Some(v)) => v,
            ("title", None) => return false,
            ("markdown", None) => {
                let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
                let (md, clashes) = document::merge(&s(b), &s(m), &s(t));
                if !clashes.is_empty() {
                    return false;
                }
                json!(md)
            }
            // Where a page stands is no text that could get lost.
            (_, None) => m.clone(),
        };
        match merged {
            Value::Null => input.as_object_mut().and_then(|o| o.remove(f)),
            v => input.as_object_mut().and_then(|o| o.insert(f.into(), v)),
        };
        input["base"][f] = t.clone();
    }
    let rev = now["rev"].as_str().unwrap_or("0");
    input["expected"] = json!(rev);
    p.base_rev = rev.into();
    p.input = input;
    true
}

pub(super) fn kept(p: &Pending, remote: &Value) -> Option<Kept> {
    let input = &original(&p.input);
    let base = input.get("base").filter(|b| is_save(p) && b.is_object())?;
    let why = match remote["code"].as_str() {
        Some("stale_revision") => None,
        Some("not_found") => Some("This page is no longer there".to_string()),
        _ => Some(
            remote["message"]
                .as_str()
                .unwrap_or("The server refused it")
                .into(),
        ),
    };
    let (base, mine) = (Text::of(base), Text::of(input));
    // A page that only moved or went away has no words to keep. It must not hide an edit that has.
    (base != mine).then_some(Kept {
        key: p.key.clone(),
        page: input["id"].as_str()?.into(),
        base,
        mine,
        why,
    })
}

/// A save that asks for an address the page did not have.
fn renames(input: &Value) -> bool {
    input["slug"].is_string()
        && (input["expected"] == "0" || input["slug"] != input["base"]["slug"])
}

/// The revision a save makes out of `rev`.
fn next(rev: &str) -> String {
    (rev.parse::<u64>().unwrap_or(0) + 1).to_string()
}
fn follows(rev: &str, now: &Value) -> bool {
    now.as_str() == Some(&next(rev))
}

/// The page out of a reply. `None` when it only became a proposal.
fn page_of(reply: &Value) -> Option<&Value> {
    let d = &reply["data"];
    (d["type"] == "page").then(|| &d["value"])
}

impl Worker {
    /// Join an edit with the last one of the same page, if that one has not left yet. A page typed
    /// into for an hour without a connection is one edit.
    pub(super) fn join(&mut self, p: &Pending) -> bool {
        let last = self.store.pending().ok().and_then(|l| {
            l.into_iter()
                .rfind(|q| is_save(q) && q.input["id"] == p.input["id"])
        });
        // Each piece of evidence is about the edit it came with.
        let proven = |p: &Pending| p.input.get("evidence").is_some();
        let free = |q: &Pending| self.unsent.contains(&q.key) && !proven(q) && !proven(p);
        let Some(mut q) = last.filter(|q| is_save(p) && free(q)) else {
            return false;
        };
        // The window wrote on without what may have been merged in here meanwhile.
        q.input = original(&q.input);
        q.base_rev = q.input["expected"].as_str().unwrap_or("0").into();
        for f in FIELDS.iter().chain(&["archived"]) {
            if let Some(v) = p.input.get(*f) {
                q.input[*f] = v.clone();
            }
        }
        self.store.swap(&q, false).is_ok()
    }

    /// Send a page. `known` has the pages as the server returned them during this round.
    pub(super) async fn save_page(
        &mut self,
        p: &mut Pending,
        mut attempt: String,
        known: &mut HashMap<String, Value>,
    ) -> Res<Value> {
        let id = p.input["id"].as_str().unwrap_or_default().to_string();
        let stale = || Fail::No(json!({"code": "stale_revision"}));
        let mut now = known.get(&id).cloned();
        // The same words again when we do not know whether they arrived.
        let sure = !self.uncertain.contains(&p.key);
        if now.is_none() && sure && p.input["archived"] == false {
            now = self.away.get(&id).cloned();
        }
        let mut named = false;
        for _ in 0..5 {
            if let Some(now) = now.take() {
                if !rebase(p, &now) {
                    return Err(stale());
                }
                let new = self.store.swap(p, true).map_err(sql)?;
                attempt = new.unwrap_or(attempt);
            }
            let mut sent = p.clone();
            for k in ["base", "own"] {
                sent.input.as_object_mut().and_then(|o| o.remove(k));
            }
            match self.call(&sent, &attempt).await {
                Err(Fail::No(e))
                    if e["code"] == "stale_revision" && p.input["base"].is_object() =>
                {
                    let body = json!({"ref": format!("page:{id}")}).to_string();
                    let found = self.login.post(&self.http, "page.get", None, body.into());
                    match found.await {
                        // It is in the archive, and only one save ahead of what we know: the one that
                        // put it there. Its reply was lost, or came to a window that is gone.
                        Err(Fail::No(gone))
                            if gone["code"] == "not_found"
                                && p.input["archived"] == false
                                && follows(&p.base_rev, &e["current_rev"]) =>
                        {
                            p.base_rev = e["current_rev"].as_str().unwrap_or("0").into();
                            p.input["expected"] = json!(p.base_rev);
                            let new = self.store.swap(p, true).map_err(sql)?;
                            attempt = new.unwrap_or(attempt);
                        }
                        found => now = Some(found?["data"].take()),
                    }
                }
                // Put away already, by us when the reply was lost, or by somebody else. That is what
                // was wanted. Whoever brings it back starts from there, and the server checks that.
                Err(Fail::No(e))
                    if e["code"] == "not_found"
                        && p.input["archived"] == true
                        && kept(p, &e).is_none() =>
                {
                    let mut page = p.input.clone();
                    page["rev"] = json!(next(&p.base_rev));
                    self.away.insert(id, page.clone());
                    return Ok(json!({"data": {"type": "page", "value": page}}));
                }
                // Some page nobody shows any more can still hold the address we made up.
                Err(Fail::No(e)) if e["code"] == "invalid_input" && !named && renames(&p.input) => {
                    named = true;
                    let tag = &uuid::Uuid::new_v4().simple().to_string()[..4];
                    let slug = p.input["slug"].as_str().unwrap_or_default();
                    p.input["slug"] = json!(format!("{slug}-{tag}"));
                    let new = self.store.swap(p, true).map_err(sql)?;
                    attempt = new.unwrap_or(attempt);
                }
                reply => {
                    if let Some(page) = reply.as_ref().ok().and_then(page_of) {
                        if p.input["archived"] == true {
                            self.away.insert(id.clone(), page.clone());
                        }
                        known.insert(id, page.clone());
                    }
                    return reply;
                }
            }
        }
        // Somebody saves faster than we can follow. Next round.
        Err(Fail::Later("the page keeps changing".into()))
    }

    /// The next pull may take a while. Until then the page stays as the reply has it.
    pub(super) fn remember(&mut self, p: &Pending, reply: &Value) {
        let Some(page) = page_of(reply) else { return };
        let text = |k: &str| page[k].as_str().unwrap_or_default().to_string();
        let row = (p.input["archived"] != true).then(|| Row {
            kind: "page".into(),
            id: text("id"),
            rev: text("rev"),
            data: page.clone(),
        });
        self.fresh.insert(text("id"), row);
        if p.input["archived"] != true {
            return;
        }
        // Only this window hears the revision of the archive. Who takes it back needs it, also after
        // a restart, so it goes to the disk before the queue lets go of this save. Nothing behind
        // this save has left yet.
        for mut q in self.store.pending().unwrap_or_default() {
            if q.key != p.key
                && q.input["id"] == p.input["id"]
                && q.input["archived"] == false
                && rebase(&mut q, page)
                && let Err(e) = self.store.swap(&q, false)
            {
                tracing::warn!("restore: {e}");
            }
        }
    }
    /// The replica with our own latest saves.
    pub(super) fn rows(&self) -> rusqlite::Result<Vec<Row>> {
        let mut rows = self.store.rows()?;
        let number = |r: &Row| r.rev.parse::<u64>().unwrap_or(0);
        for (id, new) in &self.fresh {
            let at = rows.iter().position(|r| r.kind == "page" && r.id == *id);
            match (at, new) {
                // A repeated request answers with what it did the first time.
                (Some(n), Some(new)) if number(&rows[n]) >= number(new) => {}
                (Some(n), Some(new)) => rows[n] = new.clone(),
                (Some(n), None) => {
                    rows.remove(n);
                }
                (None, Some(new)) => rows.push(new.clone()),
                (None, None) => {}
            }
        }
        Ok(rows)
    }

    /// The server did not take this edit of a page. False when it is not one we could show again.
    pub(super) fn keep(&mut self, p: &Pending, e: &Value) -> Res<bool> {
        let Some(k) = kept(p, e) else {
            return Ok(false);
        };
        let own = Pending {
            input: original(&p.input),
            ..p.clone()
        };
        self.store.conflict(&own, e).map_err(sql)?;
        self.tell(News::Kept(k));
        Ok(true)
    }
    /// A later edit of a page that already has a kept one belongs to it.
    pub(super) fn keep_more(&mut self, p: &Pending) -> Res<bool> {
        let all = self.store.conflicts().map_err(sql)?;
        let first = all.into_iter().find(|(_, local, _)| {
            local["op"] == "page.save"
                && local["input"]["id"] == p.input["id"]
                && local["input"]["base"].is_object()
        });
        let Some((key, local, remote)) = first else {
            return Ok(false);
        };
        let mut input = local["input"].clone();
        for f in FIELDS {
            if let Some(v) = p.input.get(f) {
                input[f] = v.clone();
            }
        }
        let q = Pending {
            key,
            input,
            ..p.clone()
        };
        self.store.settle(&p.key, None, None).map_err(sql)?;
        if !self.keep(&q, &remote)? {
            // Typed back to what it was.
            self.store.forget(&q.key).map_err(sql)?;
        }
        Ok(true)
    }
    /// Tell the window about edits that are still waiting for a decision.
    pub(super) fn tell_kept(&self) {
        for (key, local, remote) in self.store.conflicts().unwrap_or_default() {
            let p = Pending {
                key,
                op: local["op"].as_str().unwrap_or_default().into(),
                input: local["input"].clone(),
                base_rev: String::new(),
            };
            if let Some(k) = kept(&p, &remote) {
                self.tell(News::Kept(k));
            }
        }
    }

    /// Put an edit that waits for a person on this disk, as it is by now.
    pub(super) fn store_kept(&mut self, k: &Kept) -> rusqlite::Result<()> {
        let old = self.store.conflicts()?.into_iter().find(|c| c.0 == k.key);
        let (mut input, remote) = match old {
            Some((_, mut local, remote)) => (local["input"].take(), remote),
            // The window noticed before the server did.
            None => {
                let why = match &k.why {
                    None => json!({"code": "stale_revision"}),
                    Some(why) => json!({ "message": why }),
                };
                (json!({"id": k.page, "base": {}}), why)
            }
        };
        for (at, text) in [(None, &k.mine), (Some("base"), &k.base)] {
            let to = match at {
                Some(at) => &mut input[at],
                None => &mut input,
            };
            to["title"] = json!(text.title);
            to["markdown"] = json!(text.md);
        }
        let p = Pending {
            key: k.key.clone(),
            op: "page.save".into(),
            input,
            base_rev: String::new(),
        };
        self.store.conflict(&p, &remote)
    }

    pub(super) fn asked(&mut self, ask: PageCmd) {
        match ask {
            PageCmd::Stored(done) => {
                let stored = self.store_rest();
                let _ = done.send(stored.then_some(()).ok_or_else(|| super::UNSAVED.into()));
            }
            PageCmd::Settle(key) => {
                self.unkept.retain(|k| k.key != key);
                if let Err(e) = self.store.forget(&key) {
                    tracing::warn!("kept edit: {e}");
                }
            }
            PageCmd::Keep(k) => {
                self.unkept.retain(|old| old.key != k.key);
                self.unkept.push(k);
                if !self.store_rest() {
                    self.tell(News::Say(super::UNSAVED.into()));
                }
            }
            PageCmd::History { page, cursor } => self.asks.push((page, cursor)),
        }
    }

    /// Fetch the versions somebody asked for. `reached` is false when there is no connection.
    pub(super) async fn answer(&mut self, reached: bool) {
        while let Some((page, cursor)) = self.asks.first().cloned() {
            let mut body = json!({"page": page, "limit": 30});
            if let Some(c) = &cursor {
                body["cursor"] = json!(c);
            }
            let sent = if reached {
                let body = body.to_string().into();
                self.login
                    .post(&self.http, "page.history", None, body)
                    .await
            } else {
                Err(Fail::Later(String::new()))
            };
            let found = match sent {
                Ok(mut v) => Ok(v["data"].take()),
                Err(Fail::No(e)) => Err(e["message"].as_str().unwrap_or("No answer").to_string()),
                Err(_) => Err("History needs a connection".to_string()),
            };
            self.asks.remove(0);
            self.tell(News::History { page, found });
        }
    }
}

/// A page nobody but this machine knows yet, as a row of the replica.
pub(super) fn row(p: &Pending, id: &str) -> Row {
    let mut data = p.input.clone();
    if let Some(o) = data.as_object_mut() {
        for k in ["base", "own", "expected", "archived"] {
            o.remove(k);
        }
    }
    data["updated_at"] = json!(chrono::Utc::now().to_rfc3339());
    Row {
        kind: "page".into(),
        id: id.into(),
        rev: "0".into(),
        data,
    }
}
