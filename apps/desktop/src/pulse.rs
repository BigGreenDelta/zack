//! The 24-hour pulse on Heute, as the web's `tasks/PulseStrip.tsx`: one quiet line when agents
//! finished or unblocked work of the person's, nothing otherwise. Hidden with × until an agent
//! does something new, for as long as the app runs.
use crate::{State, api::{self, Loaded, Page, pulse::Pulse}, state::Screen};
use chrono::{DateTime, Utc};
use rune::{Tx, WakeKey};

const WAKE: WakeKey = WakeKey::new(81);
/// Read again this often while Heute is in front, so what is older than a day ages out.
const EVERY: f64 = 60.0;

#[derive(Default)]
pub struct Strip {
    data: Option<Pulse>,
    /// The line is unfolded to the tasks themselves.
    pub open: bool,
    hidden: Option<DateTime<Utc>>,
    due: f64,
}

impl Strip {
    /// What there is to show; none when nothing happened or it was hidden.
    pub fn shown(&self) -> Option<&Pulse> {
        self.data.as_ref().filter(|pulse| !pulse.is_empty() && (self.hidden.is_none() || self.hidden < pulse.newest()))
    }

    pub fn hide(&mut self) {
        self.hidden = self.data.as_ref().and_then(Pulse::newest);
        self.open = false;
    }

    /// Something changed on the server: read on the next poll.
    pub fn refresh(&mut self) {
        self.due = 0.0;
    }

    /// A failed read keeps the last one; an older server has none at all.
    pub fn loaded(&mut self, result: api::Result<Loaded>) {
        if let Ok(Loaded::Pulse(pulse)) = result {
            self.data = Some(pulse);
        }
    }
}

impl State {
    pub fn poll_pulse(&mut self, clock: f64, tx: &mut Tx) -> bool {
        if self.model.data.is_none() || self.model.screen != Screen::Today || !self.focused {
            return false;
        }
        let read = clock >= self.pulse.due;
        if read {
            self.pulse.due = clock + EVERY;
            self.load(Page::Pulse);
        }
        tx.wake_at_key(WAKE, self.pulse.due);
        read
    }
}

#[cfg(test)]
#[test]
fn the_line_shows_only_what_happened_and_stays_hidden_until_something_new() {
    use crate::api::pulse::PulseTask;
    let task = |num, at: &str| PulseTask { num, at: Some(at.into()), ..Default::default() };
    let mut strip = Strip::default();
    assert!(strip.shown().is_none());
    strip.loaded(Ok(Loaded::Pulse(Pulse::default())));
    assert!(strip.shown().is_none(), "no \"0 done\" line");
    let mut pulse = Pulse { completed_by_agents: vec![task(7, "2026-12-21T08:00:00Z")], ..Default::default() };
    strip.loaded(Ok(Loaded::Pulse(pulse.clone())));
    assert!(strip.shown().is_some());
    strip.hide();
    strip.loaded(Ok(Loaded::Pulse(pulse.clone())));
    assert!(strip.shown().is_none());
    pulse.unblocked.push(task(9, "2026-12-21T09:00:00Z"));
    strip.loaded(Ok(Loaded::Pulse(pulse)));
    assert!(strip.shown().is_some());
    strip.loaded(Err(api::ApiError::offline()));
    assert!(strip.shown().is_some(), "a failed read keeps the last one");
}
