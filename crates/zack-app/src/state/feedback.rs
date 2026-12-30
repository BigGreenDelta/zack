//! Tells whoever looks after this Zack server about a problem or an idea. The dialog shows everything
//! that goes along before it goes, and it goes nowhere else.
use super::{Act, Overlay, State, ToastAct, typed};
use rune::TextEdit;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zack_i18n::worded;
use zack_proto::{
    FeedbackAbout, FeedbackInfo, FeedbackKind, FeedbackSendInput, FeedbackServer, FeedbackStep, Id,
    Surface, feedback,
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
    /// Somebody else gets reports now, in the words of the server as they came.
    Moved(String),
    Said(String),
}
/// What the server said to [`crate::sync::Handle::feedback`].
#[derive(Clone, Debug)]
pub enum Told {
    Info(Result<Box<FeedbackInfo>, No>),
    /// What became of the report with this ID.
    Sent(Id, Result<(), No>),
}

/// A report that was sent, and maybe arrived. As long as nobody changes it, it is shown, kept and sent
/// again exactly like this, so it arrives once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tried {
    pub input: FeedbackSendInput,
    pub key: String,
    /// The words as they stood in the dialog, with what was taken out of them.
    typed: String,
    /// What the person saw next to it.
    info: FeedbackInfo,
}
impl Tried {
    /// Whether somebody who wrote this means the same report.
    fn is(&self, kind: FeedbackKind, text: &str) -> bool {
        self.input.kind == kind && feedback::outgoing(text).is_ok_and(|t| t == self.input.text)
    }
    /// Whether nobody wrote on since it went. Another address is another text, although both go out as
    /// the same one.
    fn untouched(&self, kind: FeedbackKind, text: &str) -> bool {
        self.input.kind == kind && self.typed.trim() == text.trim()
    }
    fn of_draft(d: &Value) -> Option<Self> {
        let tried = (d["kind"] == "feedback").then(|| d["tried"].clone())?;
        serde_json::from_value(tried).ok()
    }
}

pub struct Sheet {
    pub kind: FeedbackKind,
    pub text: TextEdit,
    pub info: Option<FeedbackInfo>,
    pub failed: Option<No>,
    pub sending: bool,
    tried: Option<Tried>,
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
    /// The last try, while the dialog still has the same report.
    fn again(&self) -> Option<&Tried> {
        let tried = self.tried.as_ref();
        tried.filter(|t| t.is(self.kind, &self.text.text))
    }
    /// Who gets it. A report that may have arrived already stays with the person it went to.
    pub fn goes_to(&self) -> Option<&FeedbackInfo> {
        self.again().map(|t| &t.info).or(self.info.as_ref())
    }
    /// The lines that go along, exactly as they arrive.
    pub fn details(&self) -> Option<String> {
        let info = self.goes_to()?;
        let tried = self.again().and_then(|t| t.input.about.clone());
        let about = tried.unwrap_or_else(|| Self::about(info));
        Some(feedback::details(Some(&about), &info.server, vec![]))
    }
    /// The text as it goes out, if something is taken out of it.
    pub fn cleaned(&self) -> Option<String> {
        let text = self.text.text.trim();
        feedback::outgoing(text).ok().filter(|clean| clean != text)
    }
    /// The server cannot take it, so there is nothing to send.
    pub fn older(&self) -> bool {
        self.failed == Some(No::Older)
    }
    /// Whoever pressed Send is done writing. That it closes then takes nothing out of their hands, unless
    /// they went on.
    pub(super) fn on_its_way(&self) -> bool {
        let tried = self.tried.as_ref().filter(|_| self.sending);
        tried.is_some_and(|t| t.untouched(self.kind, &self.text.text))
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
        let Ok(text) = feedback::outgoing(&self.feedback.text.text) else {
            return self.warn(t!("feedback.too_long"), ToastAct::None);
        };
        if !text.chars().any(char::is_alphanumeric) {
            return self.warn(t!("feedback.write_first"), ToastAct::None);
        }
        // Nothing goes along that was not on screen, and nobody gets it who was not.
        let Some(info) = self.feedback.goes_to().cloned() else {
            return self.warn(t!("feedback.wait"), ToastAct::None);
        };
        let Some(live) = &mut self.live else {
            self.feedback_done();
            return self.say(t!("asks.sample_told"), ToastAct::None);
        };
        let sheet = &mut self.feedback;
        let typed = sheet.text.text.clone();
        let mut tried = sheet.again().cloned().unwrap_or_else(|| {
            let id = Id::now_v7();
            let input = FeedbackSendInput {
                id,
                kind: sheet.kind,
                text,
                agreed: true,
                to: Some(info.to),
                about: Some(Sheet::about(&info)),
            };
            Tried {
                input,
                key: format!("feedback-{id}"),
                typed: String::new(),
                info,
            }
        });
        tried.typed = typed;
        live.feedback(Some(tried.clone()));
        (sheet.tried, sheet.sending, sheet.failed) = (Some(tried), true, None);
    }
    /// It is on its way for good, so nothing of it stays in the dialog.
    fn feedback_done(&mut self) {
        self.feedback = Sheet::default();
        self.brought = false;
        self.ov = None;
    }
    /// This report arrived. Only what still stands exactly as it was sent goes from here. What was
    /// written since then stays, in the dialog or in a draft. Returns whether it went to the person who
    /// wrote it.
    fn feedback_arrived(&mut self, id: Id) -> bool {
        let mut own = false;
        self.laid.retain(|d| {
            let Some(tried) = Tried::of_draft(d).filter(|t| t.input.id == id) else {
                return true;
            };
            own |= tried.info.you;
            let kind = serde_json::from_value(d["what"].clone());
            let same = |kind| tried.untouched(kind, d["text"].as_str().unwrap_or_default());
            !kind.is_ok_and(same)
        });
        let sheet = &mut self.feedback;
        if let Some(tried) = sheet.tried.as_ref().filter(|t| t.input.id == id) {
            own |= tried.info.you;
            sheet.sending = false;
            if tried.untouched(sheet.kind, &sheet.text.text) && self.on_feedback() {
                self.feedback_done();
            }
        }
        own
    }
    pub(crate) fn feedback_told(&mut self, told: Told) {
        match told {
            Told::Info(Ok(info)) => {
                (self.feedback.info, self.feedback.failed) = (Some(*info), None);
            }
            Told::Info(Err(no)) => self.feedback.failed = Some(no),
            Told::Sent(id, Ok(())) => {
                let said = match self.feedback_arrived(id) {
                    true => t!("feedback.sent_to_yourself"),
                    false => t!("feedback.sent"),
                };
                self.say(said, ToastAct::None);
            }
            Told::Sent(id, Err(no)) => {
                let tried = self.feedback.tried.as_ref();
                let here = self.on_feedback() && tried.is_some_and(|t| t.input.id == id);
                if here {
                    self.feedback.sending = false;
                }
                match no {
                    // It was refused, so it is nowhere yet. The dialog asks who gets it now.
                    No::Moved(why) => {
                        for d in &mut self.laid {
                            if Tried::of_draft(d).is_some_and(|t| t.input.id == id) {
                                d["tried"] = Value::Null;
                            }
                        }
                        if here {
                            self.feedback.tried = None;
                            self.feedback_look();
                        }
                        self.warn(worded(&why), ToastAct::None);
                    }
                    no if here => self.feedback.failed = Some(no),
                    // The text waits in any case.
                    No::Said(why) => self.warn(worded(&why), ToastAct::None),
                    No::Older => self.warn(t!("feedback.older"), ToastAct::None),
                }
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
            tried: Tried::of_draft(d),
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
        to: Id::nil(),
        name: other.map(|w| w.name.clone()).unwrap_or_default(),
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
