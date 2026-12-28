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

/// What a save says about its page, and nothing about the way it took.
fn words(input: &Value) -> Value {
    let some = FIELDS
        .iter()
        .filter_map(|f| Some((f.to_string(), input.get(*f)?.clone())));
    Value::Object(some.collect())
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
        Some("cursor_expired") => Some("The workspace went back to an earlier state".to_string()),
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

/// The page out of a reply. `None` when it only became a proposal.
fn page_of(reply: &Value) -> Option<&Value> {
    let d = &reply["data"];
    (d["type"] == "page").then(|| &d["value"])
}

/// `p` with what somebody wrote into the same page after it. The window wrote on without what may
/// have been merged in here meanwhile.
fn grown(p: &Pending, more: &Value) -> Pending {
    let mut out = p.clone();
    out.input = original(&p.input);
    out.base_rev = out.input["expected"].as_str().unwrap_or("0").into();
    for f in FIELDS.iter().chain(&["archived"]) {
        if let Some(v) = more.get(*f) {
            out.input[*f] = v.clone();
        }
    }
    out
}

/// The request a save goes out with.
pub(super) struct Attempt {
    pub key: String,
    pub restores: Option<String>,
    /// No earlier request can have arrived.
    pub first: bool,
}

impl Worker {
    /// Whether two edits of a page may become one. Each piece of evidence is about the edit it came
    /// with, and what a request may have carried does not change any more.
    fn free(&self, p: &Pending) -> bool {
        is_save(p) && p.input.get("evidence").is_none() && self.unsent.contains(&p.key)
    }
    /// Join an edit with the last one of the same page, if that one has not left yet. A page typed
    /// into for an hour without a connection is one edit. `replaces` goes with it.
    pub(super) fn join(&mut self, p: &Pending, replaces: Option<&str>) -> bool {
        let last = self.store.pending().ok().and_then(|l| {
            l.into_iter()
                .rfind(|q| is_save(q) && q.input["id"] == p.input["id"])
        });
        let Some(q) = last.filter(|q| p.input.get("evidence").is_none() && self.free(q)) else {
            return false;
        };
        let new = grown(&q, &p.input);
        self.store
            .amend(&q, &new, replaces, None)
            .unwrap_or_default()
    }
    /// `p` did not leave after all. What was typed while it was tried is part of it again.
    pub(super) fn join_next(&mut self, p: &Pending) {
        let all = self.store.pending().unwrap_or_default();
        let mut same = all
            .into_iter()
            .filter(|q| is_save(q) && q.input["id"] == p.input["id"])
            .skip_while(|q| q.key != p.key);
        let (Some(first), Some(next)) = (same.next(), same.next()) else {
            return;
        };
        if self.free(&first) && self.free(&next) {
            let new = grown(&first, &next.input);
            if let Err(e) = self.store.amend(&first, &new, None, Some(&next)) {
                tracing::warn!("local queue: {e}");
            }
        }
    }

    /// Send a page. `known` has the pages as the server returned them during this round.
    pub(super) async fn save_page(
        &mut self,
        p: &mut Pending,
        mut attempt: Attempt,
        known: &mut HashMap<String, Value>,
    ) -> Res<Value> {
        let id = p.input["id"].as_str().unwrap_or_default().to_string();
        let stale = || Fail::No(json!({"code": "stale_revision"}));
        let mut now = known.get(&id).cloned();
        // The same words again when we do not know whether they arrived.
        if now.is_none() && attempt.first && p.input["base"].is_object() {
            now = match self.away.get(&id) {
                Some(page) if p.input["archived"] == false => Some(page.clone()),
                // The window wrote this before it heard of its own last save.
                _ => self.store.page(&id).map_err(sql)?.filter(|page| {
                    let rev = |v: &str| v.parse::<u64>().unwrap_or(0);
                    rev(page["rev"].as_str().unwrap_or("0")) > rev(&p.base_rev)
                }),
            };
        }
        let mut named = false;
        for _ in 0..5 {
            if let Some(now) = now.take() {
                let mut new = p.clone();
                if !rebase(&mut new, &now) {
                    return Err(stale());
                }
                self.changed(p, new, &mut attempt)?;
            }
            // A command taken during the last request can have locked the window.
            if !self.proven {
                return Err(Fail::Later("locked".into()));
            }
            let mut sent = p.clone();
            for k in ["base", "own"] {
                sent.input.as_object_mut().and_then(|o| o.remove(k));
            }
            match self
                .call(&sent, &attempt.key, attempt.restores.as_deref())
                .await
            {
                Err(Fail::No(e))
                    if e["code"] == "stale_revision" && p.input["base"].is_object() =>
                {
                    let body = json!({"ref": format!("page:{id}")}).to_string();
                    match self.read("page.get", body).await {
                        // It is in the archive, and we never heard of the save that put it there: its
                        // reply was lost, or came to a window that is gone. The server brings back
                        // what it has, so nothing can be written over.
                        Err(Fail::No(gone))
                            if gone["code"] == "not_found"
                                && p.input["archived"] == false
                                && e["current_rev"].is_string() =>
                        {
                            let mut new = p.clone();
                            new.base_rev = e["current_rev"].as_str().unwrap_or("0").into();
                            new.input["expected"] = json!(new.base_rev);
                            self.changed(p, new, &mut attempt)?;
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
                    let mut new = p.clone();
                    new.input["slug"] = json!(format!("{slug}-{tag}"));
                    self.changed(p, new, &mut attempt)?;
                }
                reply => {
                    let page = reply.as_ref().ok().and_then(page_of);
                    if let Some(page) = page {
                        if p.input["archived"] == true {
                            self.away.insert(id.clone(), page.clone());
                        }
                        known.insert(id.clone(), page.clone());
                        // It came back as it was put away. What was written since is another edit.
                        let own = Text::of(&p.input);
                        if p.input["archived"] == false
                            && own != Text::of(&p.input["base"])
                            && own != Text::of(page)
                        {
                            let mut new = p.clone();
                            new.input.as_object_mut().and_then(|o| o.remove("archived"));
                            self.changed(p, new, &mut attempt)?;
                            now = Some(page.clone());
                            continue;
                        }
                    }
                    return reply;
                }
            }
        }
        // Somebody saves faster than we can follow. Next round.
        Err(Fail::Later("the page keeps changing".into()))
    }
    /// What goes out next instead of `p` is on the disk first. When it was taken back or written on
    /// meanwhile, the queue decides what becomes of it.
    fn changed(&mut self, p: &mut Pending, new: Pending, attempt: &mut Attempt) -> Res<()> {
        let key = self.store.swap(p, &new, true).map_err(sql)?;
        attempt.key = key.ok_or_else(|| Fail::No(json!({"code": "stale_revision"})))?;
        *p = new;
        Ok(())
    }
    async fn read(&mut self, op: &str, body: String) -> Res<Value> {
        let (login, http) = (self.login.clone(), self.http.clone());
        self.receiving(login.post(&http, op, None, None, body.into()))
            .await
    }

    /// The server took this save. True when somebody took it back meanwhile.
    pub(super) fn settle_page(&mut self, p: &Pending, reply: &Value) -> Res<bool> {
        let page = page_of(reply);
        let text = |k: &str| page.map_or("", |p| p[k].as_str().unwrap_or_default());
        let row = page.map(|data| Row {
            kind: "page".into(),
            id: text("id").into(),
            rev: text("rev").into(),
            data: data.clone(),
        });
        let mut follow = vec![];
        if let Some(page) = page.filter(|_| p.input["archived"] == true) {
            // Only this window hears the revision of the archive. Who takes it back needs it, also
            // after a restart. Nothing behind this save has left yet.
            for q in self.store.pending().map_err(sql)? {
                let mut new = q.clone();
                if q.key != p.key
                    && q.input["id"] == p.input["id"]
                    && q.input["archived"] == false
                    && rebase(&mut new, page)
                {
                    follow.push((q, new));
                }
            }
        }
        let event = reply["event_id"].as_str();
        let was = words(&original(&p.input));
        self.store
            .settle_page(p, event, &was, row.as_ref(), &follow)
            .map_err(sql)
    }

    /// The server did not take this edit of a page. False when it is not one we could show again.
    pub(super) fn keep(&mut self, p: &Pending, e: &Value) -> Res<bool> {
        if kept(p, e).is_none() {
            return Ok(false);
        }
        let mut shown = None;
        let held = self.store.hold_back(&p.key, |input| {
            // Another window may have written on.
            let own = Pending {
                input: original(&input),
                ..p.clone()
            };
            shown = kept(&own, e);
            let local = json!({"op": p.op, "input": own.input});
            (p.key.clone(), shown.is_some().then(|| (local, e.clone())))
        });
        if held.map_err(sql)?
            && let Some(k) = shown
        {
            self.tell(News::Kept(k));
        }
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
        // Evidence is about the edit it came with, and only about that.
        let Some((key, local, remote)) = first.filter(|_| p.input.get("evidence").is_none()) else {
            return Ok(false);
        };
        let mut shown = None;
        let held = self.store.hold_back(&p.key, |more| {
            let mut input = local["input"].clone();
            for f in FIELDS {
                if let Some(v) = more.get(f) {
                    input[f] = v.clone();
                }
            }
            let q = Pending {
                key: key.clone(),
                input,
                ..p.clone()
            };
            shown = kept(&q, &remote);
            // Nothing is left to keep when it was typed back to what it was.
            let local = json!({"op": q.op, "input": q.input});
            (key, shown.is_some().then_some((local, remote)))
        });
        if held.map_err(sql)?
            && let Some(k) = shown
        {
            self.tell(News::Kept(k));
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
        let local = json!({"op": "page.save", "input": input});
        self.store.hold(&k.key, &local, &remote)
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
                self.read("page.history", body.to_string()).await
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
