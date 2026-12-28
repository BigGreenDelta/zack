//! What the app says at the edge of the window. A message about something that worked goes by itself, and
//! the next one takes its place. A problem stays until it is settled, or until somebody closes it.
use super::ToastAct;
use rune_headless::toast::{ToastEffect, ToastEntry, ToastEvent, ToastStack, ToastTimer};

/// How long a message stays.
const SECS: f64 = 7.0;
/// All messages share this place.
const SAID: &str = "said";

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: String,
    pub act: ToastAct,
    pub problem: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Toasts(ToastStack<Toast>);
impl Toasts {
    fn show(&mut self, key: &str, options: Toast, secs: Option<f64>) {
        // Nobody asks for the time here. The clock starts with the next tick.
        self.0.step(ToastEvent::Shown {
            key: key.into(),
            options,
            secs,
            now: f64::NAN,
        });
    }
    pub(super) fn say(&mut self, text: String, act: ToastAct) {
        let problem = false;
        self.show(SAID, Toast { text, act, problem }, Some(SECS));
    }
    /// `key` is what the problem is about. The same one again replaces it.
    pub(super) fn fail(&mut self, key: &str, text: String, act: ToastAct) {
        let problem = true;
        self.show(key, Toast { text, act, problem }, None);
    }
    /// The problem is dealt with.
    pub(super) fn settle(&mut self, key: &str) {
        let id = self.0.entries().iter().find(|e| e.key == key).map(|e| e.id);
        if id.is_some() {
            self.close(id);
        }
    }
    /// Take back the message. Problems stay.
    pub(super) fn hush(&mut self) {
        self.settle(SAID);
    }
    /// Somebody closed it. Returns what it was about.
    pub(super) fn drop(&mut self, id: u64) -> Option<String> {
        let key = self.entries().iter().find(|e| e.id == id)?.key.clone();
        self.close(Some(id));
        Some(key)
    }
    fn close(&mut self, id: Option<u64>) {
        let now = f64::NAN;
        self.0.step(ToastEvent::Dismissed { id, now });
    }
    pub fn clear(&mut self) {
        self.close(None);
    }
    /// Whether the time of a message ran out.
    pub(super) fn tick(&mut self, now: f64) -> bool {
        let done = self.0.step(ToastEvent::Tick { now });
        done.into_iter()
            .any(|e| matches!(e, ToastEffect::Closed(_)))
    }
    pub(super) fn due(&self) -> Option<f64> {
        self.0.next_due()
    }
    /// The time stands still while the pointer is over the toasts.
    pub fn over(&mut self, over: bool, now: f64) {
        self.0.step(if over {
            ToastEvent::PointerOver { now }
        } else {
            ToastEvent::PointerLeft { now }
        });
    }
    pub(super) fn freeze(&mut self) {
        for e in self.0.entries_mut() {
            e.timer = ToastTimer::Forever;
        }
    }
    /// Oldest first.
    pub fn entries(&self) -> &[ToastEntry<Toast>] {
        self.0.entries()
    }
    /// The newest one.
    pub fn as_ref(&self) -> Option<&Toast> {
        self.0.front().map(|e| &e.options)
    }
    pub fn is_none(&self) -> bool {
        self.entries().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_goes_and_a_problem_stays() {
        let mut t = Toasts::default();
        t.fail("a", "Not saved".into(), ToastAct::None);
        t.say("Moved".into(), ToastAct::Undo);
        t.say("Moved again".into(), ToastAct::Undo);
        let texts = |t: &Toasts| -> Vec<String> {
            let all = t.entries().iter();
            all.map(|e| e.options.text.clone()).collect()
        };
        assert_eq!(texts(&t), ["Not saved", "Moved again"]);
        // Its time starts when it is first seen, and stands still under the pointer.
        assert!(!t.tick(100.0));
        assert_eq!(t.due(), Some(107.0));
        t.over(true, 102.0);
        assert!(!t.tick(200.0));
        t.over(false, 200.0);
        assert!(!t.tick(204.0));
        assert!(t.tick(205.0));
        assert_eq!(texts(&t), ["Not saved"]);
        assert!(!t.tick(1e6));
        // The same problem again is one problem.
        t.fail("a", "Still not saved".into(), ToastAct::None);
        t.fail("b", "No connection".into(), ToastAct::None);
        assert_eq!(texts(&t), ["Still not saved", "No connection"]);
        t.settle("a");
        assert_eq!(texts(&t), ["No connection"]);
        let id = t.entries()[0].id;
        assert_eq!(t.drop(id).as_deref(), Some("b"));
        assert!(t.is_none());
    }
}
