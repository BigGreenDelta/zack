//! Tells whoever looks after this Zack server about a problem or an idea. The dialog shows everything
//! that goes along before it goes, and it goes nowhere else.
use super::{Act, Overlay, State, ToastAct, typed};
use rune::TextEdit;
use serde_json::{Value, json};
use zack_proto::{
    FeedbackAbout, FeedbackInfo, FeedbackKind, FeedbackServer, FeedbackStep, Id, Surface, feedback,
};

pub const KINDS: [FeedbackKind; 3] = [FeedbackKind::Bug, FeedbackKind::Idea, FeedbackKind::Other];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Open,
    Kind(FeedbackKind),
    /// Asks the server once more who gets it and what goes along.
    Look,
    Send,
}
impl From<Do> for Act {
    fn from(act: Do) -> Self {
        Act::Feedback(act)
    }
}

/// Why the server does not take one now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    /// It does not know feedback.
    Older,
    Said(String),
}
/// What the server said to [`crate::sync::Handle::feedback`].
#[derive(Clone, Debug)]
pub enum Told {
    Info(Result<Box<FeedbackInfo>, No>),
    Sent(Result<(), No>),
}

pub struct Sheet {
    pub kind: FeedbackKind,
    pub text: TextEdit,
    pub info: Option<FeedbackInfo>,
    pub failed: Option<No>,
    pub sending: bool,
    /// The last try with its key. The same report goes out with the same key, so it arrives once.
    tried: Option<(Value, String)>,
}
impl Default for Sheet {
    fn default() -> Self {
        Self {
            kind: FeedbackKind::Bug,
            text: TextEdit::default(),
            info: None,
            failed: None,
            sending: false,
            tried: None,
        }
    }
}
impl Sheet {
    /// What this app says about itself, with the last operations as the person sees them.
    fn about(info: &FeedbackInfo) -> FeedbackAbout {
        feedback::clean(FeedbackAbout {
            surface: Surface::App,
            version: Some(crate::platform::VERSION.into()),
            commit: option_env!("ZACK_COMMIT")
                .or(option_env!("GITHUB_SHA"))
                .map(Into::into),
            os: Some(std::env::consts::OS.into()),
            arch: Some(std::env::consts::ARCH.into()),
            client: None,
            recent: Some(info.recent.clone()),
        })
    }
    /// The lines that go along, exactly as they arrive.
    pub fn details(&self) -> Option<String> {
        let info = self.info.as_ref()?;
        let about = Self::about(info);
        Some(feedback::details(Some(&about), &info.server, vec![]))
    }
    /// The text as it goes out, if something is taken out of it.
    pub fn cleaned(&self) -> Option<String> {
        let text = self.text.text.trim();
        Some(feedback::scrub(text)).filter(|clean| clean != text)
    }
    /// The server cannot take it, so there is nothing to send.
    pub fn older(&self) -> bool {
        self.failed == Some(No::Older)
    }
    /// Whoever pressed Send is done writing. That it closes then takes nothing out of their hands, unless
    /// they went on.
    pub(super) fn on_its_way(&self) -> bool {
        let sent = self.tried.as_ref().filter(|_| self.sending);
        sent.is_some_and(|(b, _)| b["text"] == feedback::scrub(self.text.text.trim()))
    }
    fn forget_the_server(&mut self) {
        (self.info, self.failed, self.sending) = (None, None, false);
    }
}

impl State {
    pub(super) fn feedback_act(&mut self, act: Do) {
        match act {
            Do::Open => {
                if let Some(d) = self.take_laid(|v| v["kind"] == "feedback") {
                    return self.reopen(d);
                }
                self.brought = false;
                self.feedback = Sheet::default();
                self.ov = Some(Overlay::Feedback);
                self.feedback_look();
            }
            Do::Kind(kind) => self.feedback.kind = kind,
            Do::Look => self.feedback_look(),
            Do::Send => self.feedback_send(),
        }
    }
    pub(super) fn feedback_look(&mut self) {
        self.feedback.forget_the_server();
        match &mut self.live {
            Some(live) => live.feedback(None),
            None => self.feedback.info = Some(sample(self)),
        }
    }
    fn feedback_send(&mut self) {
        if self.feedback.sending || self.feedback.older() {
            return;
        }
        let text = feedback::scrub(self.feedback.text.text.trim());
        if !text.chars().any(char::is_alphanumeric) {
            return self.warn(t!("feedback.write_first"), ToastAct::None);
        }
        if text.chars().count() > feedback::LONGEST {
            return self.warn(t!("feedback.too_long"), ToastAct::None);
        }
        // Nothing goes along that was not on screen.
        let Some(info) = &self.feedback.info else {
            return self.warn(t!("feedback.wait"), ToastAct::None);
        };
        let about = Sheet::about(info);
        let Some(live) = &mut self.live else {
            self.feedback_done();
            return self.say(t!("asks.sample_told"), ToastAct::None);
        };
        let sheet = &mut self.feedback;
        let body = |id: &Value| json!({"id": id, "kind": sheet.kind, "text": text, "agreed": true, "about": about});
        let again = sheet.tried.take().filter(|(b, _)| *b == body(&b["id"]));
        let tried = again.unwrap_or_else(|| {
            let id = Id::now_v7();
            (body(&json!(id)), format!("feedback-{id}"))
        });
        live.feedback(Some(tried.clone()));
        (sheet.tried, sheet.sending, sheet.failed) = (Some(tried), true, None);
    }
    /// It is on its way for good, so nothing of it stays here.
    fn feedback_done(&mut self) {
        self.feedback = Sheet::default();
        self.brought = false;
        if matches!(self.ov, Some(Overlay::Feedback)) {
            self.ov = None;
        }
        self.laid.retain(|d| d["kind"] != "feedback");
    }
    pub(crate) fn feedback_told(&mut self, told: Told) {
        match told {
            Told::Info(Ok(info)) => {
                (self.feedback.info, self.feedback.failed) = (Some(*info), None);
            }
            Told::Info(Err(no)) => self.feedback.failed = Some(no),
            Told::Sent(Ok(())) => {
                let own = self.feedback.info.as_ref().is_some_and(|i| i.you);
                if self.on_feedback() && !self.feedback.on_its_way() {
                    // What was written since then is a report of its own.
                    (self.feedback.tried, self.feedback.sending) = (None, false);
                } else {
                    self.feedback_done();
                }
                let said = match own {
                    true => t!("feedback.sent_to_yourself"),
                    false => t!("feedback.sent"),
                };
                self.say(said, ToastAct::None);
            }
            Told::Sent(Err(no)) => {
                self.feedback.sending = false;
                // The dialog says it, if it is still there. The text waits in any case.
                if let (false, No::Said(why)) = (self.on_feedback(), &no) {
                    self.warn(why.clone(), ToastAct::None);
                }
                self.feedback.failed = Some(no);
            }
        }
    }
    fn on_feedback(&self) -> bool {
        matches!(self.ov, Some(Overlay::Feedback))
    }
    pub(super) fn feedback_written(&self) -> Option<Value> {
        let sheet = &self.feedback;
        typed(&sheet.text).then(
            || json!({"kind": "feedback", "what": sheet.kind, "text": sheet.text.text, "tried": sheet.tried}),
        )
    }
    /// A text that was closed, or left by the last window.
    pub(super) fn feedback_resumed(&mut self, d: &Value, text: TextEdit) {
        let read = |v: &Value| serde_json::from_value(v.clone()).ok();
        self.feedback = Sheet {
            kind: read(&d["what"]).unwrap_or(FeedbackKind::Bug),
            text,
            tried: serde_json::from_value(d["tried"].clone()).ok(),
            ..Sheet::default()
        };
        self.feedback_look();
    }
}
/// Without a server somebody can look at the dialog all the same.
fn sample(s: &State) -> FeedbackInfo {
    let other = s.db.who.iter().find(|w| w.human && w.id != s.db.me);
    let at = chrono::DateTime::from_timestamp(1_798_632_191, 0).unwrap_or_default();
    let step = |op: &str, outcome: &str, ago| FeedbackStep {
        op: op.into(),
        outcome: outcome.into(),
        at: at - chrono::TimeDelta::seconds(ago),
    };
    FeedbackInfo {
        to: other.map(|w| w.name.clone()).unwrap_or_default(),
        you: other.is_none(),
        server: FeedbackServer {
            version: crate::platform::VERSION.into(),
            commit: None,
        },
        recent: vec![
            step("issue.update", "stale_revision", 0),
            step("issue.comment", "ok", 48),
        ],
    }
}
