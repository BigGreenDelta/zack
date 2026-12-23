//! What the desks and the team room keep between frames: what stands beside the list (the pile,
//! a person, the prompt for a new agent), who is walking where, and the two beats of typing.
//! A resting window draws nothing: figures move only while somebody is at the window.

use crate::{
    Screen, State,
    api::{HistoryEvent, Page, history::{HistoryFilter, HistoryQuery}},
    desks::{Desk, DeskState},
};
use rune::{Tx, WakeKey};
use std::cell::Cell;
use std::collections::HashMap;

const BEAT_WAKE: WakeKey = WakeKey::new(41);
/// One frame of typing, and of a step.
const TYPING: f64 = 0.31;
const STEP: f64 = 0.15;
/// The figures come to rest this long after the last thing somebody did at the window.
const AWAKE: f64 = 45.0;
/// Points per second, and the longest a walk may take.
const PACE: f32 = 320.0;
const LONGEST: f32 = 2.6;
/// Everybody sits first; whoever waits for you gets up this long after the door opened.
const SETTLE: f64 = 0.55;
/// How long a released parcel is on its way.
pub const PARCEL: f64 = 1.5;

/// What stands beside the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Pile,
    /// A desk was opened: this person's or agent's tasks fill the list.
    Person(String),
    /// The free desk: connecting an agent.
    Connect,
}

/// What unfolds over the room's desks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Runs,
    People,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Seat,
    /// In front of my desk, the nth in line.
    Queue(usize),
}

/// Where somebody is in the room, or how they are getting there.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    pub spot: Spot,
    pub at: [f32; 2],
    pub until: f64,
    pub secs: f32,
    pub left: bool,
}

impl Walk {
    pub fn walking(&self, clock: f64) -> bool {
        clock < self.until
    }
}

#[derive(Default)]
pub struct Team {
    pub side: Side,
    pub extra: Option<Extra>,
    pub beat: u32,
    next_beat: f64,
    awake: f64,
    pub folk: HashMap<String, Walk>,
    opened: Option<f64>,
    /// Who sat where when the room opened (`State::keep_seats`).
    pub seats: Vec<String>,
    /// The screen the room was opened from, and its project.
    back: Option<(Screen, Option<String>)>,
    /// The hand-over just released: giver, receiver, and until when the parcel is on its way.
    pub released: Option<(String, String, f64)>,
    /// What an opened agent did lately.
    pub lately: Option<(HistoryQuery, Option<crate::api::Result<Vec<HistoryEvent>>>)>,
    /// The free desk was pressed before the prompt had loaded: it is copied when it has.
    pub copy_prompt: bool,
    /// Set by the view: the window's size and *Reduce motion*.
    pub window: Cell<(f32, f32)>,
    pub still: Cell<bool>,
}

impl State {
    /// Somebody is at the window: the figures go on typing for a while.
    pub fn stir(&mut self) {
        self.team.awake = self.shell.clock + AWAKE;
    }

    /// Whether the pile is on screen: beside the start screen's list, beside the projects where
    /// the window has the width, and in the team room.
    pub fn pile_open(&self) -> bool {
        let beside = self.view().frame.pile && self.team.side == Side::Pile;
        match self.model.screen {
            Screen::Inbox => true,
            Screen::Team => self.in_room(),
            Screen::Alle | Screen::Today => {
                beside && !self.model.full_width() && !self.heute_routines_shown()
            }
            Screen::Projects | Screen::Project => beside && self.beside_projects(),
            _ => false,
        }
    }

    /// The team room is on screen. Classic has a list of the team instead.
    pub fn in_room(&self) -> bool {
        self.model.screen == Screen::Team && !self.model.classic
    }

    /// Projects keep the pile beside them, as the start screen does, where both fit.
    pub fn beside_projects(&self) -> bool {
        self.team.window.get().0 - crate::views::rail_width(self) >= 1280.0
            && (self.model.screen == Screen::Projects || self.projects.tab == crate::views::projects::Tab::Tasks)
    }

    /// Whether the pile's keys are its own here: a project's page has its tabs on 1 to 3.
    pub fn pile_keys(&self) -> bool {
        self.pile_open() && self.model.screen != Screen::Project
    }

    /// The pile has the keyboard to itself: J, K and Enter go through its cards, not the list.
    pub fn pile_focused(&self) -> bool {
        self.model.screen == Screen::Inbox || self.in_room()
    }

    /// A press on somebody's desk: the list shows only what they have; a second press shows
    /// everybody's again.
    pub fn open_desk(&mut self, handle: &str, tx: &mut Tx) {
        if self.team.side == Side::Person(handle.into()) && self.model.screen == Screen::Alle {
            return self.close_side(tx);
        }
        self.model.filter = crate::state::Filter { person: Some(handle.into()), ..Default::default() };
        (self.model.board, self.model.table, self.model.graph) = (false, false, false);
        self.show(Screen::Alle, tx);
        self.model.selected = 0;
        self.team.side = Side::Person(handle.into());
        let agent = self.model.data.as_ref().and_then(|data| data.actor(None, Some(handle))).is_some_and(|actor| actor.agent());
        self.team.lately = None;
        if agent {
            let query = HistoryQuery {
                filter: HistoryFilter { actor: Some(handle.into()), ..Default::default() },
                before: None,
                through: None,
            };
            self.team.lately = Some((query.clone(), None));
            self.load(Page::History(query));
        }
    }

    /// My own desk: my pile, and everybody's tasks beside it.
    pub fn open_my_desk(&mut self, tx: &mut Tx) {
        self.model.filter = Default::default();
        self.show(Screen::Inbox, tx);
    }

    /// The free desk: copies the prompt that connects an agent and says what to do with it.
    pub fn open_free_desk(&mut self, tx: &mut Tx) {
        if !matches!(self.model.screen, Screen::Alle | Screen::Today) || self.model.full_width() {
            (self.model.board, self.model.table, self.model.graph) = (false, false, false);
            self.show(Screen::Alle, tx);
        }
        self.team.side = Side::Connect;
        self.team.copy_prompt = true;
        self.load(Page::Agents(crate::api::agents::AgentsPage::Prompt(crate::i18n::lang())));
        self.load_connections();
    }

    pub fn close_side(&mut self, tx: &mut Tx) {
        if let Side::Person(handle) = std::mem::take(&mut self.team.side)
            && self.model.filter.person.as_deref() == Some(handle.as_str())
        {
            self.model.filter.person = None;
            self.model.selected = 0;
        }
        self.agents.connect.consent = None;
        self.inbox_check();
        tx.blur();
    }

    /// Another screen shows its own list and pile again.
    pub fn leave_side(&mut self) {
        // A desk that was opened gives the list back to everybody.
        if let Side::Person(handle) = std::mem::take(&mut self.team.side)
            && self.model.filter.person.as_deref() == Some(handle.as_str())
        {
            self.model.filter.person = None;
            self.model.clamp_selection();
        }
        self.agents.connect.consent = None;
    }

    /// Whether the history just loaded is the opened agent's, and keeps it if so.
    pub fn lately_loaded(&mut self, query: &HistoryQuery, result: &crate::api::Result<Vec<HistoryEvent>>) -> bool {
        match &mut self.team.lately {
            Some((asked, slot)) if asked == query && slot.is_none() => {
                *slot = Some(result.clone());
                true
            }
            _ => false,
        }
    }

    pub fn open_room(&mut self, tx: &mut Tx) {
        let from = (self.model.screen, self.model.project.clone());
        if from.0 != Screen::Team {
            self.show(Screen::Team, tx);
            self.team.back = Some(from);
        }
    }

    /// Back to where the room was opened from.
    pub fn close_room(&mut self, tx: &mut Tx) {
        match self.team.back.take() {
            Some((Screen::Project, Some(slug))) => self.show_project(&slug, tx),
            Some((screen, _)) if screen != Screen::Team => self.show(screen, tx),
            _ => self.show(self.start_screen(), tx),
        }
    }

    /// Runs with every change of screen: the room starts with everybody at their desk.
    pub fn enter_room(&mut self) {
        self.team.folk.clear();
        self.team.seats.clear();
        self.team.extra = None;
        self.team.opened = self.in_room().then_some(self.shell.clock);
        if self.in_room() {
            self.inbox_ui.notiert = false;
            self.inbox_ui.close_link();
        }
    }

    /// Who stands in front of my desk, in the order of my cards: everybody I stop, except the two
    /// ends of a hand-over, who sit beside each other with the parcel between them.
    pub fn queue(&self, desks: &[Desk]) -> Vec<String> {
        let pile: Vec<_> = self.desk_cards();
        let handed: Vec<&str> = desks.iter().filter(|desk| desk.state == DeskState::Hands).filter_map(|desk| desk.to.as_deref()).collect();
        let mut line: Vec<&Desk> = desks
            .iter()
            .filter(|desk| desk.state == DeskState::Asks && !handed.contains(&desk.handle.as_str()))
            .collect();
        line.sort_by_key(|desk| desk.card.as_ref().and_then(|card| pile.iter().position(|c| c.key == *card)).unwrap_or(usize::MAX));
        line.into_iter().map(|desk| desk.handle.clone()).collect()
    }

    /// Moves everybody in the room to where they belong now. Whether anything changed.
    fn seat_everyone(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let window = self.team.window.get();
        if window.0 <= 0.0 {
            return false;
        }
        let desks = self.desks();
        self.team.seats = desks.iter().map(|desk| desk.handle.clone()).collect();
        let sitting = self.team.opened.is_none_or(|at| clock < at + SETTLE) && !self.team.still.get();
        let queue = if sitting { Vec::new() } else { self.queue(&desks) };
        let room = crate::views::room::Plan::of(window, &desks, self.model.data.as_ref());
        let mut changed = false;
        for desk in &desks {
            let spot = queue.iter().position(|handle| *handle == desk.handle).map_or(Spot::Seat, Spot::Queue);
            let at = room.place(&desk.handle, spot, queue.len());
            let before = self.team.folk.get(&desk.handle).copied();
            let walk = match before {
                Some(before) if before.at == at && before.spot == spot => continue,
                // Somebody gets up or goes back. A resized window only moves the furniture.
                Some(before) if before.spot != spot && !self.team.still.get() => {
                    let way = (at[0] - before.at[0]).hypot(at[1] - before.at[1]);
                    let secs = (way / PACE).clamp(0.2, LONGEST);
                    Walk { spot, at, until: clock + f64::from(secs), secs, left: at[0] < before.at[0] }
                }
                _ => Walk { spot, at, until: 0.0, secs: 0.0, left: false },
            };
            self.team.folk.insert(desk.handle.clone(), walk);
            changed = true;
        }
        self.team.folk.retain(|handle, _| desks.iter().any(|desk| desk.handle == *handle));
        if changed {
            tx.animated();
        }
        changed
    }

    /// The beats of the figures and everybody's walks. Whether the window has to draw.
    pub fn poll_team(&mut self, clock: f64, tx: &mut Tx) -> bool {
        if self.model.data.is_none() {
            return false;
        }
        let mut changed = false;
        if self.team.released.as_ref().is_some_and(|(_, _, until)| clock >= *until) {
            self.team.released = None;
            changed = true;
        }
        let mut walking = false;
        if self.in_room() {
            changed |= self.seat_everyone(clock, tx);
            if let Some(at) = self.team.opened.filter(|at| clock < at + SETTLE) {
                tx.wake_at_key(BEAT_WAKE, at + SETTLE);
                return changed;
            }
            walking = self.team.folk.values().any(|walk| walk.walking(clock));
        }
        if self.team.awake == 0.0 {
            self.team.awake = clock + AWAKE;
        }
        let awake = self.focused && tx.window_visible() && !self.team.still.get() && clock < self.team.awake;
        let typing = awake && (self.in_room() || self.view().frame.desks) && self.desks().iter().any(|desk| matches!(desk.state, DeskState::Works | DeskState::Hands));
        let last_step = self.team.folk.values().map(|walk| walk.until).fold(0.0, f64::max);
        if walking || typing {
            if clock >= self.team.next_beat {
                self.team.beat = self.team.beat.wrapping_add(1);
                self.team.next_beat = clock + if walking { STEP } else { TYPING };
                changed = true;
            }
            tx.wake_at_key(BEAT_WAKE, self.team.next_beat);
        } else if last_step > 0.0 && self.team.next_beat <= last_step {
            // The last step was taken: draw them standing.
            self.team.next_beat = last_step + 1.0;
            changed = true;
        }
        if let Some((_, _, until)) = &self.team.released {
            tx.wake_at(*until);
        }
        changed
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Key, KeyEvent, api::Api, mock::{Mock, desks}};
    use rune::{Env, Runtime};

    pub(crate) fn state() -> State {
        let mut state = State::new();
        state.preferences.view = Default::default();
        let mut mock = Mock::new();
        desks::seed(&mut mock);
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        state.assume_presented();
        state
    }

    pub(crate) fn window(state: State, size: (f32, f32), still: bool) -> Runtime<State> {
        let mut rt = Runtime::new(state, crate::views::root, size, Env::new(true, 1.0));
        rt.set_system_reduced_motion(still);
        rt.frame(0.0);
        rt
    }

    /// Runs the app's poll and frames up to `until`, as the window would.
    fn run(rt: &mut Runtime<State>, from: f64, until: f64) {
        let mut at = from;
        while at <= until {
            let mut tx = Tx::default();
            rt.state.shell.clock = at;
            rt.state.poll_team(at, &mut tx);
            rt.frame(at);
            at += 0.05;
        }
    }

    fn key(name: &str) -> KeyEvent {
        let key = match name {
            "right" => Key::Right,
            "down" => Key::Down,
            text => Key::Text(text.into()),
        };
        KeyEvent { key, mods: Default::default() }
    }

    fn desk<'a>(desks: &'a [Desk], handle: &str) -> &'a Desk {
        desks.iter().find(|desk| desk.handle == handle).unwrap()
    }

    #[test]
    fn the_demo_shows_a_hand_over_a_question_a_blocked_person_and_work() {
        let state = state();
        let desks = state.desks();
        assert_eq!(desk(&desks, "scout-toni").state, DeskState::Hands);
        assert_eq!(desk(&desks, "codex-toni").state, DeskState::Asks);
        assert_eq!(desk(&desks, "lektor-toni").state, DeskState::Asks);
        assert_eq!(desk(&desks, "jonas").state, DeskState::Asks);
        assert_eq!(desk(&desks, "codex-mara").state, DeskState::Works);
        // Giver and receiver side by side; both stay at their desks, the others stand in line.
        let at = desks.iter().position(|desk| desk.handle == "scout-toni").unwrap();
        assert_eq!(desks[at + 1].handle, "codex-toni");
        assert_eq!(state.queue(&desks), ["lektor-toni", "jonas"]);
    }

    #[test]
    fn beside_the_list_the_pile_has_the_numbers_and_the_list_its_letters() {
        let mut state = state();
        let mut tx = Tx::default();
        assert_eq!(state.model.screen, Screen::Alle);
        let card = state.card().unwrap().id.clone();
        assert_eq!(state.model.selected_task().unwrap().num, 31, "the top card's row is first");
        assert!(crate::capture(&mut state, &key("j"), &mut tx));
        assert_eq!(state.model.selected, 1, "J moves the list");
        assert_ne!(state.card().unwrap().id, card, "and its card comes to the top");
        assert!(!state.inbox_option(0, &mut tx), "which nothing answers before it was on screen");
        state.assume_presented();
        let count = state.model.waiting();
        assert!(crate::capture(&mut state, &key("1"), &mut tx), "1 answers the card");
        assert_eq!(state.model.waiting(), count - 1);
        state.assume_presented();
        assert!(crate::capture(&mut state, &key("d"), &mut tx), "D plans the selected task");
        assert!(state.picker.take().is_some());
        // In front, J and K are the pile's.
        state.show(Screen::Inbox, &mut tx);
        state.assume_presented();
        let (card, row) = (state.card().unwrap().id.clone(), state.model.selected);
        assert!(crate::capture(&mut state, &key("j"), &mut tx));
        assert_ne!(state.card().unwrap().id, card);
        assert_eq!(state.model.selected, row);
    }

    #[test]
    fn a_click_on_what_needs_me_brings_its_card_and_a_second_opens_the_task() {
        let mut state = state();
        let mut tx = Tx::default();
        let task = state.model.tasks()[1].clone();
        state.press_task(task.clone(), &mut tx);
        assert!(state.panel.is_none());
        assert_eq!(state.card().and_then(|card| card.request.as_ref()?.task), Some(task.num));
        state.press_task(task.clone(), &mut tx);
        assert_eq!(state.panel.as_ref().map(|panel| panel.task.num), Some(task.num));
    }

    #[test]
    fn a_desk_narrows_the_list_and_gives_it_back() {
        let mut state = state();
        let mut tx = Tx::default();
        state.open_desk("codex-mara", &mut tx);
        assert_eq!(state.model.tasks().iter().map(|t| t.num).collect::<Vec<_>>(), [34]);
        assert!(!state.pile_open(), "the desk stands where the pile was");
        assert!(state.answerable().is_none());
        assert!(state.team.lately.as_ref().is_some_and(|(_, slot)| slot.is_some()), "what the agent did lately");
        state.open_desk("codex-mara", &mut tx);
        assert!(state.model.filter.person.is_none() && state.pile_open());
        state.open_desk("jonas", &mut tx);
        state.show(Screen::Wiki, &mut tx);
        state.show(Screen::Alle, &mut tx);
        assert!(state.model.filter.person.is_none(), "another screen gives it back too");
    }

    #[test]
    fn in_the_room_they_come_to_my_desk_and_go_back_when_answered() {
        let mut state = state();
        let mut tx = Tx::default();
        state.show_project("glutbogen", &mut tx);
        state.open_room(&mut tx);
        let mut rt = window(state, (1440.0, 900.0), false);
        run(&mut rt, 0.0, 0.4);
        let spot = |rt: &Runtime<State>, who: &str| rt.state.team.folk[who].spot;
        assert_eq!(spot(&rt, "lektor-toni"), Spot::Seat, "everybody sits first");
        run(&mut rt, 0.45, 4.0);
        assert_eq!(spot(&rt, "lektor-toni"), Spot::Queue(0));
        assert_eq!(spot(&rt, "jonas"), Spot::Queue(1));
        assert_eq!(spot(&rt, "scout-toni"), Spot::Seat);
        assert!(!rt.state.team.folk["jonas"].walking(4.0));
        // The first card is the hand-over: released, the parcel sets off and the receiver works.
        rt.state.assume_presented();
        let mut tx = Tx::default();
        assert!(crate::capture(&mut rt.state, &key("1"), &mut tx));
        assert_eq!(rt.state.team.released.as_ref().map(|(from, to, _)| (from.as_str(), to.as_str())), Some(("scout-toni", "codex-toni")));
        assert_eq!(desk(&rt.state.desks(), "codex-toni").state, DeskState::Works);
        let seats = |rt: &Runtime<State>| rt.state.desks().into_iter().map(|desk| desk.handle).collect::<Vec<_>>();
        let before = seats(&rt);
        // Then the question: whoever asked walks back and starts typing.
        rt.state.assume_presented();
        assert!(crate::capture(&mut rt.state, &key("1"), &mut tx));
        run(&mut rt, 4.05, 4.2);
        assert!(rt.state.team.folk["lektor-toni"].walking(4.2) && spot(&rt, "lektor-toni") == Spot::Seat);
        assert!(rt.state.team.folk["lektor-toni"].secs <= LONGEST);
        assert_eq!(spot(&rt, "jonas"), Spot::Queue(0), "the line moves up");
        run(&mut rt, 4.25, 8.0);
        assert!(rt.state.team.released.is_none());
        assert_eq!(seats(&rt), before, "nobody changes desks while you watch");
        // Esc leads back to where the room was opened from.
        let mut tx = Tx::default();
        rt.state.page_escape(&mut tx);
        assert_eq!((rt.state.model.screen, rt.state.model.project.as_deref()), (Screen::Project, Some("glutbogen")));
    }

    #[test]
    fn without_motion_nobody_walks() {
        let mut state = state();
        state.open_room(&mut Tx::default());
        let mut rt = window(state, (1200.0, 800.0), true);
        run(&mut rt, 0.0, 0.2);
        assert!(rt.state.team.folk.values().all(|walk| !walk.walking(0.05)));
        assert_eq!(rt.state.team.folk["jonas"].spot, Spot::Queue(1), "the state is shown at once");
        let mut tx = Tx::default();
        assert!(!rt.state.poll_team(1.0, &mut tx), "no typing");
    }

    /// The figures type while somebody is there, and rest when nobody is.
    #[test]
    fn at_rest_nothing_is_drawn() {
        let mut rt = window(self::state(), (1200.0, 800.0), false);
        run(&mut rt, 0.0, 1.0);
        let changes = |rt: &mut Runtime<State>, from: f64| {
            (0..40).filter(|step| rt.state.poll_team(from + f64::from(*step) * 0.1, &mut Tx::default())).count()
        };
        assert!(changes(&mut rt, 1.0) > 5);
        rt.state.focused = false;
        assert_eq!(changes(&mut rt, 6.0), 0, "a window in the background draws nothing");
        rt.state.focused = true;
        assert_eq!(changes(&mut rt, AWAKE + 60.0), 0, "nor one nobody touched for a while");
    }

    /// What the card's gate takes for visible has to be visible: the text of a card gets at least
    /// the room `Room` promises, whatever the window.
    #[test]
    fn a_card_shows_at_least_what_its_estimate_says() {
        for size in [(1000.0, 700.0), (1180.0, 760.0), (1440.0, 900.0), (1800.0, 1200.0)] {
            let mut state = State::new();
            let mut mock = Mock::new();
            crate::mock::inbox::stapel(&mut mock);
            state.model.replace(mock.snapshot().unwrap());
            state.mock = Some(mock);
            state.model.show(Screen::Inbox);
            let digest = state.model.inbox().iter().find(|item| item.digest.is_some()).map(|item| item.id.clone()).unwrap();
            state.bring_card(&digest);
            let mut rt = window(state, size, true);
            for step in 1..6 { rt.frame(f64::from(step) * 0.2); }
            let rect = |find: &dyn Fn(&str) -> bool| rt.elements().iter().find(|e| e.key.as_deref().is_some_and(find)).map(|e| e.rect).unwrap();
            let content = rect(&|key| key.starts_with("card-content-"));
            let keys = rect(&|key| key.starts_with("inbox-options-"));
            let shown = keys[1] - content[1] - 40.0;
            let room = crate::views::card_room(size);
            assert!(shown >= room, "{size:?}: {shown} shown, {room} promised");
        }
    }
}
