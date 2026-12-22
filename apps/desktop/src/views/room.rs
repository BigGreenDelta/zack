//! The team room: everybody at their desk, and whoever waits for you in front of yours. The
//! first card of the pile lies beside them and is answered right there; then they walk back.
//! Nothing here is invented: a desk shows the task it is about and the state `desks.rs` works out.

use super::*;
use super::desks::{Part, Pose, figure, free_desk, my_figure, parcel};
use crate::api::Snapshot;
use crate::desks::{Desk, DeskState};
use crate::team::{Extra, Spot, Walk};
use rune::{Anim, Curve, ScrollSpec, TextStyle};
use std::collections::HashMap;

/// A figure in the room is a little larger than on the shelf.
const FIGURE: f32 = 1.2;
const FIGURE_H: f32 = 84.0;
/// How far apart people stand in line, and where the line begins right of my desk.
const STEP: f32 = 66.0;
const LINE: f32 = 116.0;
/// One seat: the figure, a name, two lines of task and two of state.
const ROW_MIN: f32 = 204.0;
const ROW_MAX: f32 = 340.0;

/// How wide the column with the card and my desk is.
pub fn left_width(window: f32) -> f32 {
    let inner = window.min(MOST);
    (window - inner) / 2.0 + frame::MARGIN + column(window)
}

const MOST: f32 = 1360.0;

fn column(window: f32) -> f32 {
    (window.min(MOST) * 0.291).clamp(330.0, 396.0)
}

/// Where everything stands, in points from the room's top left corner.
pub struct Plan {
    seats: HashMap<String, [f32; 2]>,
    pub me: [f32; 2],
    free: [f32; 2],
    /// The glass under the desks: x, width.
    floor: [f32; 2],
    column: [f32; 2],
    cell: f32,
    /// What the room holds may be taller than the window: then it scrolls.
    pub height: f32,
}

impl Plan {
    pub fn of(window: (f32, f32), desks: &[Desk], data: Option<&Snapshot>) -> Self {
        let view = (window.1 - frame::BAR).max(300.0);
        let agent = |desk: &Desk| data.and_then(|data| data.actor(None, Some(&desk.handle))).is_some_and(|actor| actor.agent());
        // Many desks take the width a wide window has.
        let inner = window.0.min(if desks.len() > 11 { 1840.0 } else { MOST });
        let off = (window.0 - inner) / 2.0;
        let left = [off + frame::MARGIN, column(window.0)];
        let floor = [left[0] + left[1] + 14.0, inner - 2.0 * frame::MARGIN - left[1] - 14.0];
        let columns = (((floor[1] - 20.0) / 204.0).floor() as usize).clamp(2, 7);
        let cell = (floor[1] - 24.0) / columns as f32;
        // People first; agents begin a row of their own, so a hand-over stays side by side.
        let people = desks.iter().take_while(|desk| !agent(desk)).count();
        let mut places = Vec::new();
        let (mut x, mut y) = (0, 0);
        for (index, desk) in desks.iter().enumerate() {
            let pair = desk.state == DeskState::Hands
                && desks.get(index + 1).is_some_and(|next| desk.to.as_deref() == Some(next.handle.as_str()));
            if x > 0 && (index == people || x >= columns || (pair && x + 1 >= columns)) {
                (x, y) = (0, y + 1);
            }
            places.push((desk.handle.clone(), x, y));
            x += 1;
        }
        // The free desk stands at the end of the people's row where there is room, as in the
        // drawing, or behind the last agent.
        let spare = (people % columns != 0).then(|| (people % columns, people / columns));
        let free = spare.unwrap_or(if x >= columns { (0, y + 1) } else { (x, y) });
        let rows = places.iter().map(|(_, _, y)| y + 1).max().unwrap_or(1).max(free.1 + 1);
        let row = ((view - 104.0) / rows as f32).clamp(ROW_MIN, ROW_MAX);
        let top = 84.0;
        let at = |x: usize, y: usize| [floor[0] + 14.0 + x as f32 * cell, top + y as f32 * row];
        let height = view.max(top + rows as f32 * row + 24.0);
        Self {
            seats: places.into_iter().map(|(handle, x, y)| (handle, at(x, y))).collect(),
            me: [left[0] + 20.0, view - 154.0],
            free: at(free.0, free.1),
            floor,
            column: left,
            cell,
            height,
        }
    }

    pub fn place(&self, handle: &str, spot: Spot, line: usize) -> [f32; 2] {
        match spot {
            Spot::Seat => self.seats.get(handle).copied().unwrap_or(self.free),
            Spot::Queue(nth) => {
                let room = self.column[1] - 20.0 - LINE - 66.0;
                let step = if line > 1 { STEP.min(room / (line - 1) as f32) } else { STEP };
                [self.me[0] + LINE + nth as f32 * step, self.me[1]]
            }
        }
    }
}

const NAME: TextStyle = TextStyle::new(15.0, 650.0).lh(20.0);

pub fn view(state: &State, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
    let desks = state.desks();
    let plan = Plan::of((look.window, look.height), &desks, Some(data));
    let view = look.height - frame::BAR;
    let mut room = el().key("room").role("region").label(messages::nav_team()).w_full().h(plan.height).min_h(plan.height);
    room = room
        .child(theme::pane(
            el().absolute(plan.floor[0], 14.0).size(plan.floor[1], plan.height - 30.0),
            Glass::Pane, 26.0, look.blur, None::<El>,
        ))
        .child(theme::pane(
            el().absolute(plan.column[0], plan.me[1] - 34.0).size(plan.column[1], view - plan.me[1] + 18.0),
            Glass::Pane, 26.0, look.blur, None::<El>,
        ))
        .child(tools(state, data, plan.floor[1] > 700.0).absolute(plan.floor[0] + 14.0, 26.0).w(plan.floor[1] - 28.0));
    for desk in &desks {
        room = room.children(seat(state, desk, &plan));
    }
    room = room.child(free(&plan)).children(handed(state, &desks, &plan, look));
    let waiting = state.model.waiting();
    room = room.child(
        col().key("room-me").absolute(plan.me[0], plan.me[1]).w(190.0)
            .child(my_figure(waiting, state.team.beat, false, FIGURE))
            .child(label(messages::desks_you(), NAME, text_1()).mt(5.0))
            .child(label(messages::desks_yours(waiting as i64), META, text_2())),
    );
    let line = state.team.folk.values().filter(|walk| matches!(walk.spot, Spot::Queue(_))).count();
    for (index, desk) in desks.iter().enumerate() {
        if let Some(walk) = state.team.folk.get(&desk.handle) {
            room = room.children(somebody(state, desk, walk, index, line));
        }
    }
    let card = el().absolute(plan.column[0], 18.0).w(plan.column[1])
        .child(super::inbox::room_card(state, look, plan.column[1], (plan.me[1] - 34.0 - 18.0 - 14.0).max(160.0)));
    room = room.child(card);
    let content = col().key("room-scroll").w_full().h(view).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(room);
    el().w_full().h_full().child(content).children(extra(state, look))
}

/// The room's own controls: what the desks cannot show, and the way out.
fn tools(state: &State, data: &Snapshot, wide: bool) -> El {
    let nobody = data.tasks.iter().filter(|task| {
        task.assignee.is_none() && task.assignee_id.is_none()
            && matches!(task.status, crate::api::Status::Todo | crate::api::Status::Backlog | crate::api::Status::Doing)
    }).count();
    let mut row_ = row().key("room-tools").gap(8.0).center_y();
    if nobody > 0 {
        let caption = messages::desktop_shell_unassigned(nobody as i64);
        row_ = row_.child(tool("room-unassigned", &caption, wide, Some(nobody), &icons::PIN, |state, tx| state.show(Screen::Pinnwand, tx)));
    }
    if state.area_on("runner") {
        let runs = state.active_runs.as_ref().and_then(|runs| runs.as_ref().ok()).map_or(0, |runs| runs.iter().filter(|run| run.active).count());
        row_ = row_.child(toggle("room-runs", &messages::desktop_shell_runs(runs as i64), wide, Some(runs), &icons::PLAY, state, Extra::Runs));
    }
    if data.me.role == "owner" {
        row_ = row_.child(toggle("room-people", messages::desktop_invites_invites(), wide, None, &icons::USER, state, Extra::People));
    }
    row_.child(el().grow(1.0)).child(
        ghost("close-team", messages::desks_close_team(), Some(&icons::CLOSE), State::close_room).h(40.0).px(16.0),
    )
}

/// A control over the desks; where the room is narrow, its picture and its number say enough.
fn tool(key: &str, caption: &str, wide: bool, count: Option<usize>, glyph: &'static Icon, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    if wide {
        return ghost(key, caption, Some(glyph), press);
    }
    ghost(key, &count.map_or_else(String::new, |count| count.to_string()), Some(glyph), press).label(caption).help(caption).px(10.0)
}

fn toggle(key: &str, caption: &str, wide: bool, count: Option<usize>, glyph: &'static Icon, state: &State, which: Extra) -> El {
    let open = state.team.extra == Some(which);
    let button = tool(key, caption, wide, count, glyph, move |state, _| {
        state.team.extra = (state.team.extra != Some(which)).then_some(which);
    })
    .expanded(open);
    if open { lit(button) } else { button }
}

/// Runs with their stop button, or the invitations, over the desks until they are closed.
fn extra(state: &State, look: Look) -> Option<El> {
    let content = match state.team.extra? {
        Extra::Runs => super::task_detail::run_section(state, state.active_runs.as_ref(), true)
            .unwrap_or_else(|| label("…", META, text_3())),
        Extra::People => col().w_full().gap(12.0)
            .children(super::invites::button(state).map(|button| row().child(button)))
            .children(super::invites::section(state)),
    };
    let sheet = theme::overlay_sheet(col().key("room-extra").w(420.0).radius(22.0))
        .max_h((look.height - frame::BAR - 100.0).max(200.0))
        .child(col().w_full().padding(18.0).gap(10.0).scroll(ScrollSpec { stick_bottom: false })
            .child(row().w_full().justify_end().child(round("room-extra-close", messages::common_close(), &icons::CLOSE, |state, _| state.team.extra = None)))
            .child(content));
    Some(sheet.pin(Some(plan_left(look) + 28.0), Some(74.0), None, None))
}

fn plan_left(look: Look) -> f32 {
    left_width(look.window)
}

fn seat(state: &State, desk: &Desk, plan: &Plan) -> Option<El> {
    let data = state.model.data.as_ref()?;
    let actor = data.actor(None, Some(&desk.handle))?;
    let [x, y] = plan.place(&desk.handle, Spot::Seat, 0);
    let away = state.team.folk.get(&desk.handle).is_some_and(|walk| walk.spot != Spot::Seat || walk.walking(state.shell.clock));
    let returning = state.team.folk.get(&desk.handle).is_some_and(|walk| walk.spot == Spot::Seat && walk.walking(state.shell.clock));
    let works = matches!(desk.state, DeskState::Works | DeskState::Hands) && !away;
    let title = super::desks::own_task(state, desk).map(|task| task.title.clone());
    let status = if returning { messages::desks_walks_back().into() } else { super::desks::status(state, desk) };
    let width = plan.cell - 16.0;
    let handle = desk.handle.clone();
    // The furniture stays when its owner gets up; the owner is drawn over it (`somebody`).
    let mut place = col()
        .key(format!("seat-{}", desk.handle))
        .role("button")
        .label(format!("{}, {}", actor.display(), super::desks::caption(desk.state)))
        .focusable(true)
        .press_on_return()
        .w(width)
        .pb(6.0)
        .radius(16.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 3.0, strom().alpha(0.7))
        .on_press_tx(move |state: &mut State, tx| state.open_desk(&handle, tx))
        .child(figure(actor.agent(), Pose::Sit, Part::Furniture, works, false, FIGURE))
        .child(label(actor.display(), NAME, text_1()).truncate().w_full().mt(5.0));
    if let Some(title) = title {
        place = place.child(label(title, STRONG.lh(19.5), text_1()).wrap().max_lines(2).w_full().mt(1.0));
    }
    place = place.child(label(status, META, if desk.needs_you() && !returning && desk.state != DeskState::Hands { glut_ink() } else { text_2() }).wrap().max_lines(2).w_full().mt(2.0));
    let place = task_drag::target(place, state, task_drag::Target::person(actor));
    let place = if actor.agent() { super::agents::context_menu(place, actor) } else { place };
    Some(el().absolute(x, y).child(place))
}

fn free(plan: &Plan) -> El {
    el().absolute(plan.free[0], plan.free[1]).child(
        col().key("seat-free").role("button").label(messages::desks_connect()).focusable(true).press_on_return()
            .w(plan.cell - 16.0).pb(6.0).radius(16.0).hover_fill(fill_1()).focus_ring(2.0, 3.0, strom().alpha(0.7))
            .on_press_tx(State::open_free_desk)
            .child(free_desk(FIGURE))
            .child(label(messages::desks_free(), NAME, text_1()).mt(5.0))
            .child(label(messages::desks_connect_hint(), META, text_2()).wrap().max_lines(2).w_full().mt(1.0))
            .child(row().gap(6.0).center_y().mt(5.0)
                .child(icon(&icons::PLUS, 13.0, text_1()))
                .child(label(messages::desks_connect(), META_STRONG, text_1()))),
    )
}

/// Somebody at their desk, on their way, or in line in front of mine.
fn somebody(state: &State, desk: &Desk, walk: &Walk, index: usize, line: usize) -> Option<El> {
    let data = state.model.data.as_ref()?;
    let actor = data.actor(None, Some(&desk.handle))?;
    let walking = walk.walking(state.shell.clock);
    let queued = matches!(walk.spot, Spot::Queue(_));
    let beat = (state.team.beat as usize + index) % 2 == 1;
    let works = matches!(desk.state, DeskState::Works | DeskState::Hands);
    let pose = match () {
        () if walking => Pose::Walk(beat),
        () if queued => Pose::Stand,
        () if works => Pose::Type(beat),
        () => Pose::Sit,
    };
    let left = if walking { walk.left } else { queued };
    let motion: Anim = if walking { Curve::linear(walk.secs).into() } else { Anim::INSTANT };
    let mut body = el().key(format!("folk-{}", desk.handle)).absolute(0.0, 0.0).offset(walk.at[0], walk.at[1]).offset_motion(motion)
        .child(figure(actor.agent(), pose, Part::Body, false, left, FIGURE));
    if !queued || walking {
        return Some(body.inert());
    }
    // In line they carry their question, and a press brings their card.
    let shown = desk.card.is_some() && state.card().map(|card| card.id.as_str()) == desk.card.as_deref();
    let name = actor.display().split_whitespace().next().unwrap_or_default().to_string();
    let card = desk.card.clone();
    let handle = desk.handle.clone();
    let task = desk.task;
    // How far apart they stand; a name never runs into the next one.
    let apart = if line < 2 || state.team.window.get().0 <= 0.0 { 68.0 } else {
        let desks = state.desks();
        let plan = Plan::of(state.team.window.get(), &desks, Some(data));
        plan.place("", Spot::Queue(1), line)[0] - plan.place("", Spot::Queue(0), line)[0]
    };
    let crowded = apart < 46.0;
    body = body.child(
        col().key(format!("line-{handle}")).role("button").label(format!("{}, {}", actor.display(), messages::desks_asks()))
            .focusable(true).press_on_return()
            .pin(Some(-6.0), Some(-28.0), None, None).w(64.0).h(FIGURE_H + 50.0).items_center().radius(12.0)
            .hover_fill(fill_1()).focus_ring(2.0, 0.0, strom().alpha(0.7))
            .on_press_tx(move |state: &mut State, tx| match &card {
                Some(card) => { state.bring_card(card); }
                // Blocked by a task of mine: there is no card, so the task itself opens.
                None => if let Some(num) = task { state.open_task(num, tx) },
            })
            .child(label("?", TextStyle::new(20.0, 700.0).lh(26.0), glut()))
            .child(el().h(FIGURE_H + 1.0))
            .children((!crowded || shown).then(|| {
                let name = label(name, TextStyle::new(13.0, 650.0).lh(17.0), text_1()).truncate().max_w(if crowded { 64.0 } else { (apart - 4.0).min(64.0) });
                if shown { col().items_center().child(name).child(el().h(2.0).w(24.0).radius(1.0).fill(text_1())) } else { name }
            })),
    );
    Some(body)
}

/// A hand-over between two desks: the way, dotted, and the parcel on it, which is released with
/// one press. Once released it travels to the one who gets it.
fn handed(state: &State, desks: &[Desk], plan: &Plan, look: Look) -> Vec<El> {
    let mut out = Vec::new();
    let mut ways: Vec<(String, String, bool, Option<String>)> = desks
        .iter()
        .filter(|desk| desk.state == DeskState::Hands)
        .filter_map(|desk| Some((desk.handle.clone(), desk.to.clone()?, false, desk.card.clone())))
        .collect();
    if let Some((from, to, _)) = &state.team.released
        && !ways.iter().any(|(giver, ..)| giver == from)
    {
        ways.push((from.clone(), to.clone(), true, None));
    }
    for (from, to, sent, card) in ways {
        let (Some(a), Some(b)) = (plan.seats.get(&from), plan.seats.get(&to)) else { continue };
        if (a[1] - b[1]).abs() > 1.0 {
            continue;
        }
        let (start, end) = (a[0].min(b[0]) + 114.0, a[0].max(b[0]) - 6.0);
        let y = a[1] + 57.0;
        if end > start {
            let dots = ((end - start) / 11.0).floor() as usize;
            out.push(row().key(format!("way-{from}")).inert().absolute(start, y).gap(8.0)
                .children((0..dots).map(|_| el().size(3.0, 3.0).fill(if sent { theme::lamp() } else { glut() }))));
        }
        let middle = [(start + end) / 2.0 - 48.0, a[1] - 50.0];
        let travelled = [b[0] + 60.0, b[1] + 20.0];
        let at = if sent { travelled } else { middle };
        let motion: Anim = if look.reduced { Anim::INSTANT } else { Curve::ease_in_out(1.1).into() };
        let holder = el().key(format!("parcel-{from}")).absolute(0.0, 0.0).offset(at[0], at[1]).offset_motion(motion);
        out.push(if sent {
            holder.inert().child(col().w(96.0).items_center().pt(9.0).child(parcel(36.0)))
        } else {
            let release = theme::float(
                col().key(format!("release-{from}")).role("button").label(messages::desktop_requests_approve()).focusable(true).press_on_return()
                    .w(96.0).pt(9.0).pb(8.0).gap(4.0).items_center().radius(15.0),
                look.blur,
            )
            .press_scale(0.96)
            .motion(rune::tok::motion::SNAPPY)
            .focus_ring(2.0, 2.0, strom().alpha(0.7))
            .on_press_tx(move |state: &mut State, tx| state.release(card.as_deref(), tx))
            .child(parcel(36.0))
            .child(label(messages::desktop_requests_approve(), TextStyle::new(13.5, 600.0).lh(17.0), text_1()).truncate().max_w(90.0));
            holder.child(release)
        });
    }
    out
}

impl State {
    /// The parcel on its way was pressed: its card comes to the top; when it already is on top
    /// and was on screen, that is the release itself.
    pub fn release(&mut self, card: Option<&str>, tx: &mut Tx) {
        let Some(card) = card else { return };
        if !self.on_card(card) {
            self.bring_card(card);
            return;
        }
        let Some(item) = self.answerable().filter(|item| item.id == card).cloned() else { return };
        let step = self.inbox_ui.step(&item);
        if let Some((index, option)) = self.card_options(&item).into_iter().enumerate().find(|(_, option)| option.swipe == Some(crate::card::Dir::Right)) {
            self.option_press(card, step, index, &option.label, tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(handle: &str, state: DeskState, to: Option<&str>) -> Desk {
        Desk { handle: handle.into(), state, task: None, card: None, to: to.map(str::to_string) }
    }

    fn data(people: usize, agents: usize) -> Snapshot {
        let actor = |index: usize, kind: &str| crate::api::Actor {
            id: format!("{kind}{index}"), handle: format!("{kind}{index}"), kind: kind.into(), ..Default::default()
        };
        Snapshot {
            actors: (0..people).map(|i| actor(i, "human")).chain((0..agents).map(|i| actor(i, "agent"))).collect(),
            ..Snapshot::default()
        }
    }

    #[test]
    fn no_two_seats_overlap_and_a_hand_over_sits_side_by_side() {
        for (people, agents) in [(0, 0), (1, 1), (3, 4), (3, 16), (7, 9), (12, 30)] {
            for window in [(820.0, 560.0), (1000.0, 700.0), (1440.0, 900.0), (2560.0, 1440.0)] {
                let data = data(people, agents);
                let desks: Vec<Desk> = data.actors.iter().enumerate().map(|(index, actor)| {
                    let hands = actor.handle.starts_with("agent") && index + 1 < data.actors.len() && (index - people) % 3 == 0;
                    desk(&actor.handle, if hands { DeskState::Hands } else { DeskState::Idle }, hands.then(|| data.actors[index + 1].handle.as_str()))
                }).collect();
                let plan = Plan::of(window, &desks, Some(&data));
                let mut taken: Vec<[f32; 2]> = plan.seats.values().copied().collect();
                taken.push(plan.free);
                for (index, a) in taken.iter().enumerate() {
                    assert!(a[0] >= plan.floor[0] && a[0] + plan.cell <= plan.floor[0] + plan.floor[1], "{window:?}: {a:?}");
                    assert!(a[1] + ROW_MIN <= plan.height, "{window:?}: {a:?} under {}", plan.height);
                    for b in &taken[index + 1..] {
                        assert!((a[0] - b[0]).abs() >= plan.cell - 0.1 || (a[1] - b[1]).abs() >= ROW_MIN - 0.1, "{people}+{agents} at {window:?}: {a:?} {b:?}");
                    }
                }
                for desk in desks.iter().filter(|desk| desk.state == DeskState::Hands) {
                    let (a, b) = (plan.seats[&desk.handle], plan.seats[desk.to.as_ref().unwrap()]);
                    assert_eq!(a[1], b[1], "{people}+{agents} at {window:?}");
                }
                // The line in front of my desk stays on its glass, however long it is.
                for line in [1, 4, 9, 16] {
                    let last = plan.place("", Spot::Queue(line - 1), line);
                    assert!(last[0] + 54.0 <= plan.column[0] + plan.column[1], "{line} in line at {window:?}");
                }
            }
        }
    }
}
