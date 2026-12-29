//! From one open question to the next: a sideways flick on the card, or the arrow keys. It only
//! turns the page. Nothing is answered, dismissed or put off by it.
use super::{Act, State};
use rune::{GesturePhase, Tx, WheelEvent};
use std::time::{Duration, Instant};

/// How far the fingers go before the page turns, in points.
const WAY: f32 = 70.0;
/// After this long without a word the next one is a new flick. Not every system says when fingers
/// lift.
const REST: Duration = Duration::from_millis(180);

/// One flick turns one page, however far it goes and however long it coasts.
#[derive(Default)]
pub struct Flick {
    way: f32,
    turned: bool,
    last: Option<Instant>,
}
impl Flick {
    /// 1 for the next question, -1 for the one before, 0 for neither.
    fn feed(&mut self, e: &WheelEvent, now: Instant) -> i32 {
        let rested = self.last.is_none_or(|l| now.duration_since(l) > REST);
        // Coasting begins with a word of its own and still belongs to the flick before it.
        if rested || (e.phase == GesturePhase::Began && !e.momentum) {
            *self = Self::default();
        }
        self.last = Some(now);
        self.way += e.dx;
        if self.turned || self.way.abs() < WAY {
            return 0;
        }
        self.turned = true;
        if self.way < 0.0 { 1 } else { -1 }
    }
}

impl State {
    /// The open question that lies `by` steps from this one. None at either end.
    pub fn leaf_to(&self, by: i32) -> Option<String> {
        let all = &self.db.inbox;
        let cur = self.item.as_deref();
        let to = match all.iter().position(|a| Some(a.id.as_str()) == cur) {
            Some(at) => at.checked_add_signed(by as isize)?,
            // Something already handled is open.
            None => 0,
        };
        all.get(to).map(|a| a.id.clone())
    }
    /// What the fingers did on the card. False leaves it to what scrolls.
    pub fn flick(&mut self, e: &WheelEvent, tx: &mut Tx) -> bool {
        if e.dx.abs() <= e.dy.abs() {
            return false;
        }
        let by = self.flick.feed(e, Instant::now());
        if let Some(id) = (by != 0).then(|| self.leaf_to(by)).flatten() {
            let row = format!("item-{id}");
            self.pointer = false;
            tx.instant();
            self.run(Act::Item(id), tx);
            tx.scroll_into_view(row);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(dx: f32) -> WheelEvent {
        let mut e = WheelEvent::default();
        e.dx = dx;
        e
    }
    fn began(dx: f32, momentum: bool) -> WheelEvent {
        let mut e = moved(dx);
        (e.phase, e.momentum) = (GesturePhase::Began, momentum);
        e
    }

    #[test]
    fn one_flick_turns_one_page() {
        let (mut f, t) = (Flick::default(), Instant::now());
        let ms = |n| t + Duration::from_millis(n);
        assert_eq!(f.feed(&moved(-40.0), ms(0)), 0);
        assert_eq!(f.feed(&moved(-40.0), ms(16)), 1);
        // It goes on, coasts, and turns nothing more.
        assert_eq!(f.feed(&moved(-400.0), ms(32)), 0);
        assert_eq!(f.feed(&began(-300.0, true), ms(48)), 0);
        // Fingers down again while it still coasts: a new one, and the other way.
        assert_eq!(f.feed(&began(80.0, false), ms(64)), -1);
        assert_eq!(f.feed(&moved(-90.0), ms(400)), 1);
    }

    #[test]
    fn the_first_and_the_last_question_are_the_ends() {
        let mut s = State::mock();
        let ids: Vec<_> = s.db.inbox.iter().map(|a| a.id.clone()).collect();
        s.item = Some(ids[0].clone());
        assert_eq!(s.leaf_to(-1), None);
        assert_eq!(s.leaf_to(1).as_ref(), ids.get(1));
        s.item = ids.last().cloned();
        assert_eq!(s.leaf_to(1), None);
        s.item = Some("handled long ago".into());
        assert_eq!(s.leaf_to(1).as_ref(), ids.first());
    }

    #[test]
    fn what_somebody_waits_for_stands_first_and_people_before_agents_if_wanted() {
        use crate::model::AskKind::{Backlog, Multi, Notice, Proposal, Single};
        let mut s = State::mock();
        let human = |s: &State, yes| {
            let mut all = s.db.who.iter();
            all.find(|w| w.human == yes).unwrap().id.clone()
        };
        let (person, agent) = (human(&s, true), human(&s, false));
        let mut db = s.db.clone();
        let one = db.inbox[0].clone();
        let asks = [
            ("a", Proposal, &person),
            ("b", Single, &agent),
            ("c", Notice, &agent),
            ("d", Multi, &person),
            ("e", Single, &agent),
            ("f", Backlog, &agent),
        ];
        db.inbox = asks
            .map(|(id, kind, from)| {
                let mut a = one.clone();
                (a.id, a.kind, a.from) = (id.into(), kind, from.clone());
                a
            })
            .to_vec()
            .into();
        let order = |s: &State| -> String { s.db.inbox.iter().map(|a| &*a.id).collect() };
        s.replace_db(db.clone());
        assert_eq!(order(&s), "bdeacf");
        s.apply(Act::PeopleFirst);
        assert_eq!(order(&s), "dbeacf");
        // News keep the order that was chosen.
        s.replace_db(db.clone());
        assert_eq!(order(&s), "dbeacf");
        s.apply(Act::PeopleFirst);
        s.replace_db(db);
        assert_eq!(order(&s), "bdeacf");
    }
}
