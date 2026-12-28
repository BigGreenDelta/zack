//! Typed text that no queue has yet: in a dialog, a comment, an answer, or handed back because the
//! disk or the server refused it. Before the screen is cleared, by a quit, a lock or a sign-out, all
//! of it is on this disk, in the replica of the person who wrote it, and it comes back from there.
use super::*;

/// Everybody who holds typed text hands it to the local store here. [`State::keep_text`] asks all of
/// them and waits for the store, so another place to type in is one more line.
const KEEPERS: [fn(&mut State); 3] = [
    State::commit_inspector,
    State::commit_block,
    State::keep_drafts,
];

/// Text only this window has. See [`State::unsent`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Unsent {
    kinds: Vec<&'static str>,
    /// Every word and where it belongs, so a warning about one text never covers another.
    sum: [u8; 32],
}
impl Unsent {
    fn add(&mut self, kind: &'static str, words: &[&str]) {
        use sha2::{Digest, Sha256};
        let mut sum = Sha256::new_with_prefix(self.sum);
        for part in std::iter::once(&kind).chain(words) {
            sum.update((part.len() as u64).to_le_bytes());
            sum.update(part);
        }
        self.sum = sum.finalize().into();
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
    }
    /// "new issue is", "new issue and comment are".
    pub fn words(&self) -> String {
        match self.kinds.split_last() {
            Some((one, [])) => format!("{one} is"),
            Some((last, rest)) => format!("{} and {last} are", rest.join(", ")),
            None => String::new(),
        }
    }
}

fn text(v: &Value, k: &str) -> TextEdit {
    TextEdit::new(v[k].as_str().unwrap_or_default())
}
fn waiting(p: &Pending) -> Value {
    json!({"key": p.key, "op": p.op, "input": p.input, "base": p.base_rev})
}
fn write_of(v: &Value) -> Pending {
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    Pending {
        key: s("key"),
        op: s("op"),
        input: v["input"].clone(),
        base_rev: s("base"),
    }
}
fn typed_in(of: &HashMap<String, TextEdit>) -> Value {
    let open = of.iter().filter(|(_, e)| typed(e));
    open.map(|(id, e)| (id.clone(), json!(e.text))).collect()
}
/// It waits until somebody opens it, also after a restart. One that was open comes back by itself.
pub(super) fn laid(mut d: Value) -> Value {
    d["shut"] = json!(true);
    d
}
/// What the search calls it.
pub(super) fn name(d: &Value) -> String {
    let of = |k: &str| {
        let words = d[k].as_str().unwrap_or_default();
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let (kind, words) = match d["kind"].as_str() {
        Some("project") => ("new project", [of("title"), of("body")]),
        Some("question") => ("question", [of("text"), String::new()]),
        // Two of them can wait for one issue, so it says what is new.
        Some("evidence") => {
            let input = &d["changes"][0]["input"];
            let new = [
                &input["patch"]["title"],
                &input["patch"]["body"],
                &input["title"],
            ];
            let new = new.into_iter().find_map(Value::as_str);
            let words: Vec<_> = new.into_iter().flat_map(str::split_whitespace).collect();
            let words = [words.join(" "), of("note")];
            let words: Vec<_> = words.into_iter().filter(|w| !w.is_empty()).collect();
            ("evidence", [words.join(", "), String::new()])
        }
        _ => ("new issue", [of("title"), of("body")]),
    };
    let [first, second] = words;
    let words = if first.is_empty() { second } else { first };
    match words.is_empty() {
        true => format!("Continue {kind}"),
        false => format!("Continue {kind}: {words}"),
    }
}

/// One more edit of a page on top of `first`, which waits. Both began with the same page, its title
/// and text. `None` if both changed one place.
fn on_top(page: &(String, String), first: &Value, next: &Value) -> Option<Value> {
    let mut both = next.clone();
    if next["title"] == page.0 {
        both["title"] = first["title"].clone();
    } else if first["title"] != page.0 && first["title"] != next["title"] {
        return None;
    }
    let blocks = |v: &Value| sync::blocks(v.as_str().unwrap_or_default());
    let (old, new) = (sync::blocks(&page.1), blocks(&next["markdown"]));
    let mut body = blocks(&first["markdown"]);
    if old != new {
        let same = |(a, b): &(&Block, &Block)| a == b;
        let head = old.iter().zip(&new).take_while(same).count();
        let most = old.len().min(new.len()) - head;
        let ends = old.iter().rev().zip(new.iter().rev());
        let tail = ends.take(most).take_while(same).count();
        // What it takes the place of stands in both pages, and once.
        let gone = &old[head..old.len() - tail];
        let place = |all: &[Block]| {
            let mut at = (0..all.len()).filter(|n| all[*n..].starts_with(gone));
            at.next()
                .filter(|_| !gone.is_empty() && at.next().is_none())
        };
        place(&old)?;
        let at = place(&body)?;
        body.splice(at..at + gone.len(), new[head..new.len() - tail].to_vec());
    }
    both["markdown"] = json!(source(&body));
    Some(both)
}

impl State {
    /// Whom and what it names by their lasting IDs, so it finds them again whatever they are called by
    /// then.
    pub(super) fn dialog_of(&self, kind: &str, d: &Draft) -> Value {
        json!({"key": d.replaces, "kind": kind, "title": d.title.text, "body": d.desc.text,
            "project": self.db.lasting_project(&d.project), "prio": d.prio,
            "who": self.db.lasting_person(&d.who), "lead": self.db.lasting_person(&d.lead),
            "target": d.target, "proof": d.proof})
    }
    fn draft_of(&self, d: &Value) -> Draft {
        let s = |k: &str| d[k].as_str().unwrap_or_default();
        let person = |k: &str| self.db.person(s(k)).map_or(s(k), |w| &w.id).to_string();
        let project = self.db.project(s("project"));
        Draft {
            title: text(d, "title"),
            desc: text(d, "body"),
            project: project.map_or(s("project"), |p| &p.id).into(),
            prio: d["prio"].as_u64().unwrap_or(2) as u8,
            who: person("who"),
            lead: person("lead"),
            target: s("target").into(),
            replaces: d["key"].as_str().map(String::from),
            proof: [0, 1].map(|n| d["proof"][n].as_str().unwrap_or_default().to_string()),
        }
    }
    /// The number and the title of what a closed dialog is about.
    pub(super) fn about(&self, d: &Value) -> (String, String) {
        let id = match d["kind"].as_str() {
            Some("question") => &d["issue"],
            Some("evidence") => &d["changes"][0]["input"]["id"],
            _ => &Value::Null,
        };
        let id = id.as_str().unwrap_or_default();
        if let Some(i) = self.db.issue(id) {
            return (i.number().into(), i.title.clone());
        }
        let here = |p: &&Page| p.remote.as_ref().is_some_and(|r| r.id == id);
        let page = self.db.pages.iter().find(here);
        (
            String::new(),
            page.map(|p| p.name.clone()).unwrap_or_default(),
        )
    }

    /// All of it.
    fn drafts(&self) -> Value {
        let mut comments = typed_in(&self.comments);
        let mut refused: Vec<_> = self.refused_comments.iter().map(waiting).collect();
        if typed(&self.comment) {
            let of = self.editing_comment.as_ref();
            match refused
                .iter_mut()
                .find(|p| Some(&p["key"]) == of.map(|k| json!(k)).as_ref())
            {
                Some(p) => p["input"]["body"] = json!(self.comment.text),
                None => comments[&self.comment_on] = json!(self.comment.text),
            }
        } else if let Some(key) = &self.editing_comment {
            refused.retain(|p| p["key"] != json!(key));
        }
        let mut dialogs = vec![];
        if self.holding()
            && let Some(open) = self.dialog()
            && !matches!(open, Overlay::Evidence)
        {
            dialogs.extend(self.written(open));
        }
        dialogs.extend(self.returning.iter().cloned());
        dialogs.extend(self.laid.iter().cloned());
        // The evidence somebody is writing belongs to every change it is for.
        let mut proofs = self.changes();
        // The store offers a refused change again whenever it opens, so its words go with it.
        dialogs.retain(|d| match d["changes"].as_array() {
            Some(changes) if d["changes"][0]["key"] != "" => {
                proofs.extend(changes.iter().cloned());
                false
            }
            _ => true,
        });
        proofs.extend(self.refused_proofs.iter().map(waiting));
        let mut contacts = self.contacts.half.clone();
        contacts.extend(self.contacts.typed_half());
        let line = Some(&self.contacts.add).filter(|e| typed(e));
        let lines: Vec<_> = line.iter().map(|e| &e.text).collect();
        json!({"contacts": contacts, "contact_lines": lines, "comments": comments, "refused": refused, "answers": typed_in(&self.reply),
            "dialogs": dialogs, "proofs": proofs})
    }

    /// What of it a person would lose if the window went now. With a workspace that is nothing: all of
    /// it is on the disk after [`State::keep_text`]. The sample has no disk.
    pub(crate) fn unsent(&self) -> Option<Unsent> {
        let mut all = Unsent::default();
        if !self.stored() {
            let kept = self.drafts();
            let list = |k: &str| kept[k].as_array().cloned().unwrap_or_default();
            for d in list("dialogs") {
                let kind = match d["kind"].as_str() {
                    Some("project") => "new project",
                    Some("question") => "question",
                    Some("evidence") => "change",
                    _ => "new issue",
                };
                all.add(kind, &[&d.to_string()]);
            }
            for p in list("proofs") {
                all.add("change", &[&p.to_string()]);
            }
            for p in list("refused") {
                all.add("comment", &[&p.to_string()]);
            }
            for (kind, of) in [("note", "contacts"), ("new contact", "contact_lines")] {
                for v in list(of) {
                    all.add(kind, &[&v.to_string()]);
                }
            }
            for (kind, of) in [("comment", "comments"), ("answer", "answers")] {
                for (id, words) in kept[of].as_object().into_iter().flatten() {
                    all.add(kind, &[id, &words.to_string()]);
                }
            }
        }
        (!all.kinds.is_empty()).then_some(all)
    }
    /// Whether the store takes drafts. Before the first list nobody knows what it already holds.
    fn stored(&self) -> bool {
        self.drafts_known && self.live.as_ref().is_some_and(|l| !l.gone())
    }
    fn keep_drafts(&mut self) {
        if self.stored() {
            let now = self.drafts_now();
            self.hand_over(now);
        }
    }
    /// After every action: what was typed until then is on the disk, and what was sent or thrown away
    /// is not offered again.
    pub(crate) fn refresh_drafts(&mut self) {
        if self.stored() {
            let now = self.drafts_now();
            if now != self.drafts_last {
                self.hand_over(now);
            }
        }
    }
    fn hand_over(&mut self, drafts: Option<Value>) {
        self.drafts_last.clone_from(&drafts);
        if let Some(live) = &mut self.live {
            live.drafts(drafts);
        }
    }
    /// `None` if nobody typed anything.
    fn drafts_now(&self) -> Option<Value> {
        let drafts = self.drafts();
        let empty = |v: &Value| match v {
            Value::Array(a) => a.is_empty(),
            Value::Object(o) => o.is_empty(),
            _ => true,
        };
        let none = drafts.as_object().is_some_and(|o| o.values().all(empty));
        (!none).then_some(drafts)
    }
    /// Puts every typed word on this disk and waits until it is there. Never waits for the network.
    /// Whoever clears the screen asks this first, and clears nothing if it fails.
    pub(crate) fn keep_text(&mut self) -> Result<(), String> {
        for keep in KEEPERS {
            keep(self);
        }
        self.on_disk()
    }
    /// Until what the store has been given is on the disk.
    fn on_disk(&mut self) -> Result<(), String> {
        self.live.as_mut().map_or(Ok(()), |l| l.settle())
    }

    /// What the last window left behind.
    pub(super) fn bring_back(&mut self, drafts: Option<Value>) {
        // A window that kept its text knows better than the disk.
        if std::mem::replace(&mut self.drafts_known, true) {
            return;
        }
        let Some(d) = self.typed_last.take().or(drafts) else {
            return;
        };
        self.drafts_last = Some(d.clone());
        let list = |k: &str| d[k].as_array().cloned().unwrap_or_default();
        for (of, to) in [
            ("comments", &mut self.comments),
            ("answers", &mut self.reply),
        ] {
            for (id, words) in d[of].as_object().into_iter().flatten() {
                let words = words.as_str().unwrap_or_default();
                to.entry(id.clone()).or_insert_with(|| TextEdit::new(words));
            }
        }
        if !typed(&self.comment)
            && let Some(words) = self.comments.remove(&self.comment_on)
        {
            self.comment = words;
        }
        for p in list("refused").iter().map(write_of) {
            // The store may have brought it already, without what was typed since.
            match self.refused_comments.iter_mut().find(|x| x.key == p.key) {
                Some(x) => x.input = p.input,
                None => self.refused_comments.push_back(p),
            }
        }
        // The same for the other two: under its key each comes back once, with the newest words.
        for p in list("proofs").iter().map(write_of) {
            let same = |key: &str| !key.is_empty() && key == p.key;
            if self.refused_proof.as_deref().is_some_and(same) {
                self.evidence = text(&p.input["evidence"], "note");
                self.source_ref = text(&p.input["evidence"], "source_ref");
            } else if let Some(x) = self.refused_proofs.iter_mut().find(|x| same(&x.key)) {
                x.input = p.input;
            } else {
                self.refused_proofs.push_back(p);
            }
        }
        for d in list("dialogs") {
            // The store may have brought a refused one already, without what was typed since.
            let key = d["key"].as_str();
            if key.is_some() && key == self.draft.replaces.as_deref() {
                self.draft = self.draft_of(&d);
            } else if let Some(x) = self
                .laid
                .iter_mut()
                .find(|x| key.is_some() && x["key"].as_str() == key)
            {
                *x = laid(d);
            } else if d["shut"] == true {
                self.laid.push(d);
            } else {
                self.returning.push_back(d);
            }
        }
        self.contacts.half.extend(list("contacts"));
        self.contacts.take_half();
        if let Some(line) = d["contact_lines"][0].as_str()
            && !typed(&self.contacts.add)
        {
            self.contacts.add = TextEdit::new(line);
        }
        self.offer_comment();
    }
    /// One dialog at a time comes back, once nothing else is open.
    pub(super) fn offer_dialog(&mut self) {
        if self.ov.is_some() {
            return;
        }
        let Some(d) = self.returning.pop_front() else {
            return;
        };
        self.resume(d);
    }

    // ── Dialogs ────────────────────────────────────────────────────────────

    /// The changes that wait for evidence, with what is typed of it.
    fn changes(&self) -> Vec<Value> {
        let proof = json!({"note": self.evidence.text, "source_ref": self.source_ref.text});
        let each = self.awaiting_proof.iter().enumerate();
        each.map(|(n, (op, base, input, seen))| {
            let mut input = input.clone();
            input["evidence"] = proof.clone();
            // What it takes the place of, as in `Act::SubmitEvidence`.
            let key = self.refused_proof.as_deref().filter(|_| n == 0);
            json!({"key": key.unwrap_or_default(), "op": op, "input": input, "base": base,
                "seen": seen.as_ref().map(sync::Seen::written)})
        })
        .collect()
    }
    /// A dialog the way the disk has it. `None` if nobody typed in it.
    fn written(&self, open: &Overlay) -> Option<Value> {
        let issue = |kind, d: &Draft| {
            (typed(&d.title) || typed(&d.desc) || d.replaces.is_some())
                .then(|| self.dialog_of(kind, d))
        };
        match open {
            Overlay::NewIssue => issue("issue", &self.draft),
            Overlay::NewProject => issue("project", &self.draft),
            Overlay::Question { issue } => typed(&self.question)
                .then(|| json!({"kind": "question", "issue": issue, "text": self.question.text})),
            Overlay::Evidence => {
                // A new title or text was typed as well.
                let text = |(_, _, i, _): &(String, String, Value, Option<sync::Seen>)| {
                    let words = [&i["patch"]["title"], &i["patch"]["body"], &i["markdown"]];
                    words.iter().any(|v| v.is_string())
                };
                (typed(&self.evidence)
                    || typed(&self.source_ref)
                    || self.awaiting_proof.iter().any(text))
                .then(|| {
                    json!({"kind": "evidence", "note": self.evidence.text,
                        "source_ref": self.source_ref.text, "changes": self.changes()})
                })
            }
            _ => None,
        }
    }
    /// Closes a dialog. That is not discarding: what was typed waits, here and on the disk, until the
    /// same dialog opens again. Returns the dialog behind it. `Err` if the disk does not take the text:
    /// then the dialog has to stay, and that is said.
    pub(super) fn lay_by(&mut self, open: Overlay) -> Result<Option<Overlay>, Overlay> {
        if matches!(open, Overlay::Evidence)
            && self.awaiting_proof.iter().any(|c| c.0 == "issue.create")
        {
            self.awaiting_proof.clear();
            self.draft.proof = [&self.evidence, &self.source_ref].map(|e| e.text.clone());
            self.draft.replaces = self.refused_proof.take();
            self.brought = true;
            return Ok(Some(Overlay::NewIssue));
        }
        if let Some(d) = self.written(&open) {
            self.laid.push(laid(d));
            if self.stored() {
                self.keep_drafts();
                if let Err(why) = self.on_disk() {
                    self.laid.pop();
                    self.say(format!("{why} The dialog stays open."), ToastAct::None);
                    return Err(open);
                }
            }
            let said = match &open {
                Overlay::NewIssue => "Draft kept. Open New issue to continue.",
                Overlay::NewProject => "Draft kept. Open New project to continue.",
                Overlay::Evidence => "Not sent. Search for the change to continue.",
                _ => "Draft kept",
            };
            self.say(said, ToastAct::Continue);
        }
        self.wipe(&open);
        Ok(None)
    }
    fn wipe(&mut self, open: &Overlay) {
        self.brought = false;
        match open {
            Overlay::NewIssue | Overlay::NewProject => self.draft = draft(),
            Overlay::Question { .. } => self.question.clear(),
            Overlay::Evidence => {
                self.awaiting_proof.clear();
                self.refused_proof = None;
                self.evidence.clear();
                self.source_ref.clear();
            }
            _ => {}
        }
    }
    /// Something else opens, so every dialog with text in it closes. A choice between two versions
    /// stays. False if the disk does not take the text, so nothing else opens.
    pub(crate) fn lay_all(&mut self) -> bool {
        while self.holding() && !self.deciding() {
            let behind = match self.ov.take() {
                Some(Overlay::Menu(m)) => Ok(m.back.map(|b| *b)),
                Some(o) => self.lay_by(o),
                None => Ok(None),
            };
            let kept = behind.is_ok();
            self.ov = behind.unwrap_or_else(Some);
            if !kept {
                return false;
            }
        }
        true
    }
    /// The latest one that fits.
    pub(super) fn take_laid(&mut self, fits: impl Fn(&Value) -> bool) -> Option<Value> {
        let at = self.laid.iter().rposition(fits)?;
        Some(self.laid.remove(at))
    }
    /// Evidence typed before for the same object. The change it is for comes along with this one. If
    /// they cannot be one, both wait, each with its own evidence.
    pub(super) fn take_proof(&mut self, op: &str, base: &str, input: &mut Value) -> [String; 2] {
        let page = self.db.pages.iter().find(|p| {
            let here = p.remote.as_ref();
            here.is_some_and(|r| op == "page.save" && input["id"] == *r.id && r.rev == base)
        });
        let page = page.map(|p| (p.name.clone(), markdown(p)));
        let carried = self.laid.iter().enumerate().rev().find_map(|(n, d)| {
            let old = &d["changes"][0];
            let one = d["changes"].as_array().is_some_and(|c| c.len() == 1);
            if !one || old["op"] != op || old["input"]["id"] != input["id"] {
                return None;
            }
            if op == "page.save" {
                let page = page.as_ref().filter(|_| old["base"] == base)?;
                return Some((n, on_top(page, &old["input"], input)?));
            }
            // Fields are sent one by one, so another field is a change of its own.
            let mut fields = old["input"]["patch"].as_object().into_iter().flatten();
            fields
                .all(|(k, v)| input["patch"].get(k) == Some(v))
                .then(|| (n, input.clone()))
        });
        let Some((n, both)) = carried else {
            return Default::default();
        };
        *input = both;
        let d = self.laid.remove(n);
        let key = d["changes"][0]["key"].as_str().unwrap_or_default();
        self.refused_proof = (!key.is_empty()).then(|| key.into());
        ["note", "source_ref"].map(|k| d[k].as_str().unwrap_or_default().into())
    }
    /// Somebody opens it. A notice that said how is answered.
    pub(super) fn reopen(&mut self, d: Value) {
        let answered = [ToastAct::None, ToastAct::Continue];
        if (self.toast.as_ref()).is_some_and(|t| answered.contains(&t.act)) {
            self.toast = None;
        }
        self.resume(d);
    }
    /// Opens it again with every word, the caret behind the last one.
    pub(super) fn resume(&mut self, d: Value) {
        self.brought = true;
        self.ov = Some(match d["kind"].as_str() {
            Some("question") => {
                self.question = text(&d, "text");
                let issue = d["issue"].as_str().unwrap_or_default().into();
                Overlay::Question { issue }
            }
            Some("evidence") => {
                (self.evidence, self.source_ref) = (text(&d, "note"), text(&d, "source_ref"));
                let changes = d["changes"].as_array().into_iter().flatten();
                let changes = changes.map(|c| (write_of(c), sync::Seen::waited(&c["seen"])));
                let changes: Vec<_> = changes.collect();
                let key = changes.first().map(|(p, _)| p.key.clone());
                self.refused_proof = key.filter(|k| !k.is_empty());
                let changes = changes.into_iter();
                self.awaiting_proof = changes
                    .map(|(p, seen)| (p.op, p.base_rev, p.input, Some(seen)))
                    .collect();
                Overlay::Evidence
            }
            Some("project") => {
                self.draft = self.draft_of(&d);
                Overlay::NewProject
            }
            _ => {
                self.draft = self.draft_of(&d);
                Overlay::NewIssue
            }
        });
    }
    /// The one way to throw typed text away. Undo brings it back.
    pub(super) fn discard(&mut self) {
        self.ov = match self.ov.take() {
            // Evidence for a new issue goes with the issue.
            Some(Overlay::Evidence)
                if self.awaiting_proof.iter().any(|c| c.0 == "issue.create") =>
            {
                self.lay_by(Overlay::Evidence).unwrap_or_else(Some)
            }
            o => o,
        };
        let Some(open) = self.ov.take() else { return };
        let Some(d) = self.written(&open) else {
            return self.wipe(&open);
        };
        self.wipe(&open);
        self.keep_refused(&d, true);
        self.say("Draft discarded", ToastAct::Undo);
        self.kept = Some(Kept::Draft(d));
    }
    /// The store offers what was refused until somebody decided about it.
    pub(super) fn keep_refused(&mut self, d: &Value, kept: bool) {
        let changes = d["changes"].as_array().into_iter().flatten();
        for one in std::iter::once(d).chain(changes) {
            if let Some(key) = one["key"].as_str().filter(|k| !k.is_empty())
                && let Some(live) = &mut self.live
            {
                live.keep(key.into(), kept);
            }
        }
    }

    /// The login ended. The screen is cleared once every word on it is on the disk, and not before.
    /// True if it is cleared.
    pub(crate) fn close(&mut self, why: String) -> bool {
        // Nothing of the workspace is on screen, only what somebody typed over the empty window.
        if !self.drafts_known && self.db.who.is_empty() {
            self.locked = Some(why);
            return true;
        }
        let news = self.closing.as_ref() != Some(&why) || self.toast.is_none();
        match self.keep_text() {
            Err(e) if !self.gone() || self.unsent().is_some() => {
                if news {
                    self.say(format!("{why} {e}"), ToastAct::None);
                }
                self.closing = Some(why);
                self.after(2.0, Timer::Close);
                false
            }
            _ => {
                let last = self.drafts();
                self.lock(why);
                self.typed_last = Some(last);
                true
            }
        }
    }
    pub(super) fn gone(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.gone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::contacts::ContactAct;

    /// Every place to type in that is about the workspace: its name, how to get there, the word, and
    /// typing it. Left out: the search and the address of a server, which are nobody's work.
    type Field = (
        &'static str,
        Vec<Act>,
        &'static str,
        fn(&mut State, TextEdit),
    );
    fn fields() -> Vec<Field> {
        let contact = |more: Option<ContactAct>| {
            let open = Act::Contact(ContactAct::Open("lena".into()));
            [open].into_iter().chain(more.map(Act::Contact)).collect()
        };
        let issue = || vec![Act::Open("Z-58".into())];
        let page = |n| vec![Act::OpenPage("payments".into()), Act::Edit(n)];
        let new = || vec![Act::New(String::new())];
        const W: &str = "TypedWord";
        vec![
            ("comment", issue(), W, |s, e| s.comment = e),
            ("title of an issue", issue(), W, |s, e| s.title_edit = e),
            ("text of an issue", issue(), W, |s, e| s.desc_edit = e),
            ("answer", vec![Act::Go(Screen::Inbox)], W, |s, e| {
                let ask = s.db.inbox[0].id.clone();
                s.reply.insert(ask, e);
            }),
            ("name of a contact", contact(None), W, |s, e| {
                s.contacts.name = e
            }),
            ("company", contact(None), W, |s, e| s.contacts.company = e),
            ("email", contact(None), "typed@example.com", |s, e| {
                s.contacts.email = e;
            }),
            ("phone", contact(None), "+49 30 5550 199", |s, e| {
                s.contacts.phone = e;
            }),
            ("step", contact(None), W, |s, e| s.contacts.step = e),
            ("note", contact(None), W, |s, e| s.contacts.note = e),
            (
                "who was there",
                contact(Some(ContactAct::Meeting(true))),
                W,
                |s, e| {
                    s.contacts.with = e;
                },
            ),
            (
                "correction of a note",
                contact(Some(ContactAct::FixNote("mara Dec 9".into()))),
                W,
                |s, e| {
                    s.contacts.fix = Some("mara Dec 9".into());
                    s.contacts.words = e;
                },
            ),
            (
                "line of a new contact",
                vec![
                    Act::OpenProject("checkout".into()),
                    Act::Contact(ContactAct::Start),
                ],
                W,
                |s, e| s.contacts.add = e,
            ),
            ("title of a page", page(usize::MAX), W, |s, e| {
                s.block_edit = e
            }),
            ("part of a page", page(0), W, |s, e| s.block_edit = e),
            ("title of a new issue", new(), W, |s, e| s.draft.title = e),
            ("text of a new issue", new(), W, |s, e| s.draft.desc = e),
            ("name of a new project", vec![Act::NewProject], W, |s, e| {
                s.draft.title = e;
            }),
            (
                "question",
                vec![Act::Status(vec!["Z-58".into()], St::Needs)],
                W,
                |s, e| {
                    s.question = e;
                },
            ),
        ]
    }
    /// Everything a click, a key or a link can do to a place somebody types in.
    fn ways() -> Vec<Act> {
        use ContactAct as C;
        vec![
            Act::Go(Screen::Inbox),
            Act::Go(Screen::Issues),
            Act::Go(Screen::Projects),
            Act::OpenVault,
            Act::OpenProject("checkout".into()),
            Act::OpenProject("import".into()),
            Act::OpenPage("payments".into()),
            Act::OpenPage("import".into()),
            Act::Edit(1),
            Act::EndEdit,
            Act::Item("a2".into()),
            Act::Open("Z-58".into()),
            Act::Open("Z-59".into()),
            Act::Close,
            Act::View("All".into()),
            Act::Answer("Z-58".into()),
            Act::ProjectTab(PTab::Roadmap),
            Act::Board(true),
            Act::Team,
            Act::Palette,
            Act::Shortcuts,
            Act::Connect,
            Act::New(String::new()),
            Act::NewProject,
            Act::Status(vec!["Z-59".into()], St::Needs),
            Act::Contact(C::Open("tom".into())),
            Act::Contact(C::Open("lena".into())),
            Act::Contact(C::Tab(false)),
            Act::Contact(C::Tab(true)),
            Act::Contact(C::Board(true)),
            Act::Contact(C::Start),
            Act::Contact(C::Close),
            Act::Contact(C::Meeting(false)),
            Act::Contact(C::FixNote("claude-mara Dec 22".into())),
            Act::Contact(C::RemoveNote("claude-mara Dec 22".into())),
            Act::Contact(C::Archive("tom".into())),
        ]
    }
    /// The word is in what goes to the disk, or it was saved.
    fn has(s: &State, word: &str) -> bool {
        s.drafts().to_string().contains(word) || format!("{:?}", s.db).contains(word)
    }

    /// Nothing a person typed is gone, wherever they go next: the window may close right after, and
    /// the next one has it.
    #[test]
    fn no_way_out_of_a_field_loses_what_is_in_it() {
        let mut lost = vec![];
        for (name, there, word, write) in fields() {
            for way in ways() {
                let mut s = State::mock();
                let mut tx = Tx::default();
                for act in there.clone() {
                    s.run(act, &mut tx);
                }
                write(&mut s, TextEdit::new(word));
                assert!(
                    s.unsent().is_some()
                        || s.open.is_some()
                        || s.contacts.open.is_some()
                        || s.editing.is_some(),
                    "{name}: nothing is open"
                );
                s.run(way.clone(), &mut tx);
                for keep in KEEPERS {
                    keep(&mut s);
                }
                let kept = has(&s, word);
                // The next start knows what was saved and what was on the disk.
                let mut next = State::mock();
                next.db = s.db.clone();
                next.bring_back(Some(s.drafts()));
                if !kept || !has(&next, word) {
                    lost.push(format!("{name}, {way:?}, before the quit: {kept}"));
                }
            }
        }
        assert!(lost.is_empty(), "{}:\n{}", lost.len(), lost.join("\n"));
    }
    /// And it is where it was typed, once.
    #[test]
    fn a_contact_gives_back_what_was_typed_about_it() {
        let mut tx = Tx::default();
        let open = |id: &str| Act::Contact(ContactAct::Open(id.into()));
        let mut s = State::mock();
        s.run(open("lena"), &mut tx);
        s.run(Act::Contact(ContactAct::Meeting(true)), &mut tx);
        s.contacts.day = 2;
        s.contacts.with = TextEdit::new("Lena, Leo");
        s.contacts.note = TextEdit::new("About Lena");
        s.contacts.step = TextEdit::new("Call Lena");
        s.run(open("tom"), &mut tx);
        assert!(!typed(&s.contacts.note) && !s.contacts.meeting);
        s.contacts.note = TextEdit::new("About Tom");
        // Quit and start again.
        let mut next = State::mock();
        next.bring_back(Some(s.drafts()));
        for _ in 0..2 {
            next.run(open("lena"), &mut tx);
            let c = &next.contacts;
            let got = [&c.note, &c.step, &c.with].map(|e| e.text.as_str());
            assert_eq!(got, ["About Lena", "Call Lena", "Lena, Leo"]);
            assert_eq!((c.meeting, c.day), (true, 2));
            next.run(open("tom"), &mut tx);
            assert_eq!(next.contacts.note.text, "About Tom");
            assert!(!next.contacts.meeting);
        }
        next.run(Act::Contact(ContactAct::SaveNote), &mut tx);
        next.run(Act::Contact(ContactAct::Close), &mut tx);
        next.run(open("tom"), &mut tx);
        assert_eq!(next.contacts.note.text, "", "saved, and still offered");
        assert_eq!(next.drafts()["contacts"].as_array().unwrap().len(), 1);
    }
    /// Somebody else removes what a person types about.
    #[test]
    fn what_goes_away_under_a_text_does_not_take_it_along() {
        let mut tx = Tx::default();
        let mut s = State::mock();
        s.run(Act::Contact(ContactAct::Open("lena".into())), &mut tx);
        s.contacts.fix = Some("mara Dec 9".into());
        s.contacts.words = TextEdit::new("Corrected");
        let mut db = s.db.clone();
        let notes = &mut db.contact_mut("lena").unwrap().notes;
        notes.retain(|n| n.id != "mara Dec 9");
        s.replace_db(db.clone());
        assert_eq!(s.contacts.note.text, "Corrected");
        db.contacts.clear();
        s.replace_db(db);
        assert!(has(&s, "Corrected"));
    }
}
