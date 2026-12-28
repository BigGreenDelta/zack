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
fn dialog(kind: &str, d: &Draft) -> Value {
    json!({"kind": kind, "title": d.title.text, "body": d.desc.text, "project": d.project,
        "prio": d.prio, "who": d.who, "lead": d.lead, "target": d.target})
}

impl State {
    /// All of it but the value of a key, which never reaches a disk.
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
        if self.holding() {
            match self.dialog() {
                Some(Overlay::NewIssue) => dialogs.push(dialog("issue", &self.draft)),
                Some(Overlay::NewProject) => dialogs.push(dialog("project", &self.draft)),
                Some(Overlay::Question { issue }) => dialogs
                    .push(json!({"kind": "question", "issue": issue, "text": self.question.text})),
                _ => {}
            }
        }
        dialogs.extend(self.returning.iter().cloned());
        dialogs.extend(self.refused_drafts.iter().map(|d| dialog("issue", d)));
        // The evidence somebody is writing belongs to every change it is for.
        let proof = json!({"note": self.evidence.text, "source_ref": self.source_ref.text});
        let mut proofs: Vec<_> = self
            .awaiting_proof
            .iter()
            .map(|(op, base, input)| {
                let mut input = input.clone();
                input["evidence"] = proof.clone();
                json!({"key": "", "op": op, "input": input, "base": base})
            })
            .collect();
        proofs.extend(self.refused_proofs.iter().map(waiting));
        let mut contacts = self.contacts.half.clone();
        contacts.extend(self.contacts.typed_half());
        let line = Some(&self.contacts.add).filter(|e| typed(e));
        let lines: Vec<_> = line.iter().map(|e| &e.text).collect();
        json!({"contacts": contacts, "contact_lines": lines, "comments": comments, "refused": refused, "answers": typed_in(&self.reply),
            "dialogs": dialogs, "proofs": proofs})
    }

    /// What of it a person would lose if the window went now. With a workspace that is only a key,
    /// everything else is on the disk after [`State::keep_text`]. The sample has no disk.
    pub(crate) fn unsent(&self) -> Option<Unsent> {
        let mut all = Unsent::default();
        if matches!(self.dialog(), Some(Overlay::AddKey { .. })) && self.holding() {
            // Which value, not the value: its revision changes with every edit.
            let value = format!("{} {}", self.key_value.revision(), self.key_value.len());
            all.add("key", &[&self.key_name.text, &value]);
        }
        if !self.stored() {
            let kept = self.drafts();
            let list = |k: &str| kept[k].as_array().cloned().unwrap_or_default();
            for d in list("dialogs") {
                let kind = match d["kind"].as_str() {
                    Some("project") => "new project",
                    Some("question") => "question",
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
        if !self.stored() {
            return;
        }
        let drafts = self.drafts();
        let empty = |v: &Value| match v {
            Value::Array(a) => a.is_empty(),
            Value::Object(o) => o.is_empty(),
            _ => true,
        };
        let none = drafts.as_object().is_some_and(|o| o.values().all(empty));
        self.drafts_kept = !none;
        if let Some(live) = &mut self.live {
            live.drafts((!none).then_some(drafts));
        }
    }
    /// After something was sent, the disk must not offer it again.
    pub(super) fn refresh_drafts(&mut self) {
        if self.drafts_kept {
            self.keep_drafts();
        }
    }
    /// Puts every typed word on this disk and waits until it is there. Never waits for the network.
    /// Whoever clears the screen asks this first, and clears nothing if it fails.
    pub(crate) fn keep_text(&mut self) -> Result<(), String> {
        for keep in KEEPERS {
            keep(self);
        }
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
        self.drafts_kept = true;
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
        self.refused_proofs
            .extend(list("proofs").iter().map(write_of));
        self.returning.extend(list("dialogs"));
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
        let s = |k: &str| d[k].as_str().unwrap_or_default().to_string();
        if d["kind"] == "question" {
            self.question = text(&d, "text");
            self.ov = Some(Overlay::Question { issue: s("issue") });
            return;
        }
        self.draft = Draft {
            title: text(&d, "title"),
            desc: text(&d, "body"),
            project: s("project"),
            prio: d["prio"].as_u64().unwrap_or(2) as u8,
            who: s("who"),
            lead: s("lead"),
            target: s("target"),
        };
        self.ov = Some(if d["kind"] == "project" {
            Overlay::NewProject
        } else {
            Overlay::NewIssue
        });
    }

    /// The login ended. The screen is cleared once every word on it is on the disk, and not before.
    pub(crate) fn close(&mut self, why: String) {
        // Nothing of the workspace is on screen, only what somebody typed over the empty window.
        if !self.drafts_known && self.db.who.is_empty() {
            self.locked = Some(why);
            return;
        }
        let news = self.closing.as_ref() != Some(&why) || self.toast.is_none();
        match self.keep_text() {
            Err(e) if !self.gone() || self.unsent().is_some() => {
                if news {
                    self.say(format!("{why} {e}"), ToastAct::None);
                }
                self.closing = Some(why);
                self.after(2.0, Timer::Close);
            }
            _ => {
                let last = self.drafts();
                self.lock(why);
                self.typed_last = Some(last);
            }
        }
    }
    fn gone(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.gone())
    }
}
