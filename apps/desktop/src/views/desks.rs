//! The desks under the page: you, then people, then agents, then a free desk. The figures are
//! `packages/core/src/desk-figures.json`, one block per character, as the wordmark is built. And
//! what stands beside the list: the pile, an opened desk, or the prompt for a new agent.

use super::*;
use crate::desks::{Desk, DeskState};
use crate::team::Side;
use rune::{ScrollSpec, Shape, canvas};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
struct Heads {
    human: Vec<String>,
    agent: Vec<String>,
}

#[derive(serde::Deserialize)]
struct Figures {
    head: Heads,
    back: Vec<String>,
    rest: Vec<String>,
    r#type: [Vec<String>; 2],
    legs: Vec<String>,
    trunk: Vec<String>,
    stand: Vec<String>,
    step: [Vec<String>; 2],
    free: Vec<String>,
    question: Vec<String>,
    parcel: Vec<String>,
}

static FIGURES: LazyLock<Figures> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../packages/core/src/desk-figures.json")).expect("the figures are part of the build")
});

/// The grid of a figure: 20 by 14 blocks, a block 5 units wide with its gap.
const PITCH: f32 = 5.0;
const BLOCK: f32 = 4.2;
const WIDE: f32 = 100.0;
const TALL: f32 = 70.0;

/// What a figure's hands and legs do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    Sit,
    Type(bool),
    Stand,
    Walk(bool),
}

/// What of a figure to draw: in the room somebody leaves the desk behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    All,
    Body,
    Furniture,
}

struct Ink {
    agent: bool,
    /// The screen shines: somebody works at this desk.
    lit: bool,
    part: Part,
    mirrored: bool,
}

impl Ink {
    fn color(&self, block: char) -> Option<Color> {
        let body = matches!(block, 'h' | 'f' | 'b');
        if (self.part == Part::Body && !body) || (self.part == Part::Furniture && body) {
            return None;
        }
        Some(hex(match block {
            'h' => theme::pick("#f1f2f4", "#17181b"),
            'f' => theme::pick("#989fa9", "#ffffff"),
            'b' if self.agent => theme::pick("#868e98", "#838b95"),
            'b' => theme::pick("#c0c6cd", "#43474e"),
            'd' => theme::pick("#686f79", "#7a828c"),
            'c' => theme::pick("#50565e", "#949ba5"),
            's' if self.lit => return Some(theme::lamp()),
            's' => theme::pick("#5a616a", "#9aa1ab"),
            'r' => return Some(theme::glut()),
            _ => return None,
        }))
    }
}

fn blocks(mut shape: Shape, rows: &[String], top: usize, ink: &Ink) -> Shape {
    for (y, row) in rows.iter().enumerate() {
        for (x, block) in row.chars().enumerate() {
            if let Some(color) = ink.color(block) {
                let left = x as f32 * PITCH;
                // Mirrored about the middle of somebody standing (their 5.4 blocks), not the grid's.
                let left = if ink.mirrored { 45.0 - left - BLOCK } else { left };
                shape = shape.rounded_rect([left, (y + top) as f32 * PITCH, BLOCK, BLOCK], 0.8, color);
            }
        }
    }
    shape
}

fn drawn(shape: Shape, scale: f32) -> El {
    canvas(shape.view_box(WIDE, TALL)).size(WIDE * scale, TALL * scale).min_w(WIDE * scale).inert()
}

/// Somebody, sitting or on their feet. `left` turns them round.
pub fn figure(agent: bool, pose: Pose, part: Part, lit: bool, left: bool, scale: f32) -> El {
    let art = &*FIGURES;
    let ink = Ink { agent, lit, part, mirrored: left };
    let mut shape = Shape::new();
    if part != Part::Furniture {
        shape = blocks(shape, if agent { &art.head.agent } else { &art.head.human }, 0, &ink);
    }
    shape = match pose {
        Pose::Sit | Pose::Type(_) => {
            let hands = match pose {
                Pose::Type(second) => &art.r#type[usize::from(second)],
                _ => &art.rest,
            };
            shape = blocks(shape, &art.back, 5, &ink);
            shape = blocks(shape, hands, 7, &ink);
            blocks(shape, &art.legs, 9, &ink)
        }
        Pose::Stand => blocks(blocks(shape, &art.trunk, 5, &ink), &art.stand, 10, &ink),
        Pose::Walk(second) => blocks(blocks(shape, &art.trunk, 5, &ink), &art.step[usize::from(second)], 10, &ink),
    };
    drawn(shape, scale)
}

pub fn free_desk(scale: f32) -> El {
    let ink = Ink { agent: false, lit: false, part: Part::All, mirrored: false };
    drawn(blocks(Shape::new(), &FIGURES.free, 0, &ink), scale)
}

/// The red question mark over a desk.
fn question(scale: f32) -> El {
    let ink = Ink { agent: false, lit: false, part: Part::All, mirrored: false };
    drawn(blocks(Shape::new(), &FIGURES.question, 0, &ink), scale)
}

/// The parcel of a hand-over, `width` points wide.
pub fn parcel(width: f32) -> El {
    let ink = Ink { agent: false, lit: false, part: Part::All, mirrored: false };
    let art = &FIGURES.parcel;
    let (across, down) = (art[0].len() as f32 * PITCH, art.len() as f32 * PITCH);
    canvas(blocks(Shape::new(), art, 0, &ink).view_box(across, down)).size(width, width * down / across).inert()
}

/// The sheets of paper on my desk, one per card, the next one on top in the signal's colour.
pub fn papers(count: usize, scale: f32) -> El {
    let shown = count.min(7);
    let mut shape = Shape::new();
    for sheet in 0..shown {
        let y = 40.0 - sheet as f32 * 4.6;
        shape = shape.rounded_rect([72.0, y, 19.0, 3.8], 0.8, hex(theme::pick("#f1f2f4", "#17181b")));
        let paper = if sheet + 1 == shown { theme::glut() } else { hex(theme::pick("#989fa9", "#ffffff")) };
        shape = shape.rounded_rect([72.6, y + 0.6, 17.8, 2.6], 0.5, paper);
    }
    drawn(shape, scale)
}

/// Me at my desk: my papers lie there while something waits, and the screen shines when nothing does.
pub fn my_figure(waiting: usize, beat: u32, awake: bool, scale: f32) -> El {
    let pose = if waiting == 0 && awake { Pose::Type(beat % 2 == 1) } else { Pose::Sit };
    el().size(WIDE * scale, TALL * scale).min_w(WIDE * scale)
        .child(figure(false, pose, Part::All, waiting == 0, false, scale))
        .children((waiting > 0).then(|| papers(waiting, scale).pin(Some(0.0), Some(0.0), None, None)))
}

/// The state of a desk in two words.
pub fn caption(state: DeskState) -> &'static str {
    match state {
        DeskState::Hands => messages::desks_hands(),
        DeskState::Asks => messages::desks_asks(),
        DeskState::Works => messages::desks_works(),
        DeskState::Waits => messages::desks_waits(),
        DeskState::Idle => messages::desks_idle(),
    }
}

/// How high the shelf stands, its margins included. A short window gets smaller desks.
/// None in the team room, which has the desks itself, nor where the shelf is switched off.
pub fn shelf_height(state: &State, window: f32) -> f32 {
    if !state.view().frame.desks || state.in_room() || state.model.data.is_none() {
        0.0
    } else if window < 760.0 {
        112.0
    } else {
        152.0
    }
}

const DESK: f32 = 122.0;

fn desk_frame(key: String, caption: &str, on: bool, scale: f32) -> El {
    let frame = col()
        .key(key)
        .role("button")
        .label(caption)
        .a11y_selected(on)
        .focusable(true)
        .press_on_return()
        .w(DESK * scale.max(0.8))
        .min_w(DESK * scale.max(0.8))
        .px(6.0)
        .pt(5.0)
        .pb(4.0)
        .radius(14.0)
        .hover_fill(fill_1())
        .press_scale(0.98)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 0.0, strom().alpha(0.7));
    if on { lit(frame) } else { frame }
}

fn name_line(name: &str) -> El {
    label(name, rune::TextStyle::new(14.0, 600.0).lh(17.5), text_1()).truncate().mt(3.0).w_full()
}

fn state_line(text: &str, signal: bool) -> El {
    label(text, rune::TextStyle::new(13.0, 450.0).lh(16.5), if signal { glut_ink() } else { text_2() }).truncate().w_full()
}

fn desk(state: &State, desk: &Desk, index: usize, scale: f32) -> Option<El> {
    let data = state.model.data.as_ref()?;
    let actor = data.actor(None, Some(&desk.handle))?;
    let name = actor.display();
    let on = state.model.screen == Screen::Alle && state.team.side == Side::Person(desk.handle.clone());
    let works = matches!(desk.state, DeskState::Works | DeskState::Hands);
    // Neighbours do not type in step.
    let pose = if works { Pose::Type((state.team.beat as usize + index) % 2 == 1) } else { Pose::Sit };
    let asks = desk.state == DeskState::Asks;
    let picture = el().size(WIDE * scale, TALL * scale)
        .child(figure(actor.agent(), pose, Part::All, works, false, scale))
        .children(asks.then(|| question(scale).pin(Some(0.0), Some(0.0), None, None)));
    let handle = desk.handle.clone();
    let spoken = format!("{name}, {}", caption(desk.state));
    let mut item = desk_frame(format!("desk-{}", desk.handle), &spoken, on, scale)
        .on_press_tx(move |state: &mut State, tx| state.open_desk(&handle, tx))
        .child(picture)
        .child(name_line(name))
        .child(state_line(caption(desk.state), asks));
    if desk.state == DeskState::Hands {
        // It lies between the two, who sit side by side.
        item = item.child(parcel(33.0 * scale).key("parcel").pin(Some(99.0 * scale), Some(30.0 * scale), None, None));
    } else if state.team.released.as_ref().is_some_and(|(_, to, _)| *to == desk.handle) {
        item = item.child(parcel(33.0 * scale).key("parcel-in").pin(Some(58.0 * scale), Some(31.0 * scale), None, None)
            .transition(Transition::offset(-92.0 * scale, 0.0)));
    }
    let item = task_drag::target(item, state, task_drag::Target::person(actor));
    let id = actor.id.clone();
    let agent = actor.agent();
    let owner = actor.clone();
    Some(if agent {
        super::agents::context_menu(item, &owner)
    } else {
        let live = id.clone();
        super::context::with_checked_menu(
            item,
            move |s| s.model.data.as_ref().is_some_and(|data| data.actors.iter().any(|actor| actor.id == live)),
            move |_| super::context::references(id.clone(), "/team".into()).into(),
        )
    })
}

fn divider() -> El {
    el().w(1.0).min_w(1.0).h(78.0).fill(line_strong()).self_center()
}

pub fn shelf(state: &State, look: Look) -> El {
    let height = look.shelf;
    let scale = if height < 152.0 { 0.62 } else { 1.0 };
    let waiting = state.model.waiting();
    let desks = state.desks();
    let agent = |desk: &Desk| state.agent(&desk.handle);
    let mine = desk_frame("desk-me".into(), &format!("{}, {}", messages::desks_you(), messages::desks_yours(waiting as i64)), false, scale)
        .on_press_tx(State::open_my_desk)
        .child(my_figure(waiting, state.team.beat, false, scale))
        .child(name_line(messages::desks_you()))
        .child(state_line(&messages::desks_yours(waiting as i64), false));
    let me = state.model.data.as_ref().map(|data| task_drag::target(mine, state, task_drag::Target::person(&data.me)));
    let mut row_ = row().h_full().min_w((look.work - 2.0 * frame::MARGIN - 80.0).max(0.0)).gap(6.0).items_end().justify_between().px(12.0).pb(6.0).children(me).child(divider());
    let people = desks.iter().take_while(|desk| !agent(desk)).count();
    for (index, one) in desks.iter().enumerate() {
        if index == people && index > 0 {
            row_ = row_.child(divider());
        }
        row_ = row_.children(desk(state, one, index, scale));
    }
    let free = desk_frame("desk-free".into(), messages::desks_connect(), state.team.side == Side::Connect, scale)
        .on_press_tx(State::open_free_desk)
        .child(free_desk(scale))
        .child(name_line(messages::desks_free()))
        .child(state_line(messages::desks_connect(), false));
    row_ = row_.child(free);
    let team = col()
        .key("open-team")
        .role("button")
        .label(messages::desks_open_team())
        .help(format!("{} · {}", messages::desks_open_team(), crate::keys::hint("nav.team")))
        .focusable(true)
        .press_on_return()
        .w(62.0)
        .min_w(62.0)
        .h_full()
        .gap(5.0)
        .center()
        .radius(16.0)
        .fill(fill_1())
        .hover_fill(fill_2())
        .press_scale(0.97)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 0.0, strom().alpha(0.7))
        .on_press_tx(State::open_room)
        .child(icon(&icons::ARROW_UP, 15.0, text_1()))
        .child(label(messages::desks_team(), rune::TextStyle::new(14.0, 600.0).lh(18.0), text_1()));
    let scroller = row().key("desks").role("group").label(messages::desks_label()).grow(1.0).w(0.0).min_w(0.0).h_full()
        .scroll_x().scroll_edge_fade(18.0).child(row_);
    let glass = theme::pane(
        row().w_full().h_full(),
        Glass::Pane,
        26.0,
        look.blur,
        [row().w_full().h_full().clip_rounded(26.0).child(scroller).child(el().h_full().padding(9.0).child(team))],
    );
    col().key("shelf").w_full().h(height).min_h(height).px(frame::MARGIN).pt(4.0).pb(12.0).child(glass)
}

/// What stands beside the list.
pub fn beside(state: &State, look: Look) -> El {
    let content = match &state.team.side {
        Side::Person(handle) if state.model.screen == Screen::Alle && state.model.filter.person.as_ref() == Some(handle) => person(state, handle),
        Side::Connect if state.model.screen.start() => connect(state),
        _ => return super::inbox::pile(state, look),
    };
    card_pane(look, col().key("side").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).padding(20.0).gap(14.0)
        .child(back(state))
        .child(content))
}

/// The one card-thick pane beside the list, as high as the pile's top card.
pub fn card_pane(look: Look, content: El) -> El {
    col().w_full().h_full().pb(8.0).child(theme::pane(
        col().w_full().grow(1.0).min_h(0.0),
        Glass::Card,
        26.0,
        look.blur,
        [col().w_full().h_full().clip_rounded(26.0).child(content)],
    ))
}

/// Back to the pile, which says how much waits there.
fn back(state: &State) -> El {
    let caption = messages::desks_yours(state.model.waiting() as i64);
    row().w_full().child(
        bar::link_frame("side-close", messages::common_close(), State::close_side)
            .h(32.0)
            .child(icon(&icons::CHEVRON, 12.0, text_2()).rotate(std::f32::consts::PI))
            .child(label(caption, STRONG, text_2())),
    )
}

fn person(state: &State, handle: &str) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
    let Some(actor) = data.actor(None, Some(handle)) else { return el() };
    let desk = state.desks().into_iter().find(|desk| desk.handle == handle);
    let owner = data.actor(actor.owner_id.as_deref(), None).filter(|_| actor.agent());
    let mut head = col().w_full().gap(3.0)
        .child(row().w_full().gap(12.0).center_y()
            .child(avatar(Some(actor), 36.0))
            .child(label(actor.display(), PANEL, text_1()).truncate().min_w(0.0)));
    let about: Vec<String> = owner
        .map(|owner| messages::desktop_shell_agent_of(owner.display()))
        .into_iter()
        .chain(desk.as_ref().map(|desk| status(state, desk)))
        .collect();
    head = head.child(label(about.join(" · "), BODY, text_2()).wrap().w_full().pt(6.0));
    let mut content = col().w_full().gap(14.0).child(head);
    content = content.children(super::time::person_timer(state, &actor.handle));
    // What it stands still on, one click away.
    if let Some(card) = desk.as_ref().and_then(|desk| desk.card.clone()) {
        content = content.child(row().child(ghost("side-card", messages::desktop_shell_show_card(), None, move |state, tx| {
            state.close_side(tx);
            state.bring_card(&card);
        })));
    }
    let open = state.model.tasks().iter().filter(|task| crate::desks::holds(task, actor)).count();
    content = content.child(label(
        if open == 0 { messages::desks_nothing_open().to_string() } else { messages::desktop_shell_drop_on_desk(actor.display()) },
        META, text_2(),
    ).wrap().w_full());
    if actor.agent() {
        let mut lately = col().key("side-lately").w_full().gap(2.0).child(label(messages::desktop_shell_lately(), META_STRONG, text_2()).pb(4.0));
        lately = match state.team.lately.as_ref().map(|(_, slot)| slot) {
            Some(Some(Ok(events))) => {
                let rows: Vec<El> = events.iter().filter_map(|event| super::history::brief(state, event)).take(12).collect();
                if rows.is_empty() { lately.child(label(messages::desktop_agents_no_activity(), META, text_2())) } else { lately.children(rows) }
            }
            Some(Some(Err(error))) => lately.child(label(error.one_line(), META, glut_ink()).wrap()),
            _ => lately.child(label("…", META, text_3())),
        };
        content = content.child(lately);
        let whom = handle.to_string();
        content = content.child(row().gap(8.0)
            .child(ghost("side-history", messages::nav_history(), None, move |state, tx| {
                let whom = whom.clone();
                state.show(Screen::Verlauf, tx);
                state.history_of(&whom);
            }))
            .child(ghost("side-agents", messages::nav_agents(), None, |state, tx| state.show(Screen::Agents, tx))));
    }
    content
}

fn connect(state: &State) -> El {
    col().key("side-connect").w_full().gap(14.0)
        .child(label(messages::desks_connect(), PANEL, text_1()))
        .child(label(messages::desks_connect_hint(), BODY, text_2()).wrap())
        .child(super::agents_connect::hero(state))
        .children(super::agents_connect::consent(state))
        .child(row().child(ghost("side-agents", messages::nav_agents(), None, |state, tx| state.show(Screen::Agents, tx))))
}

/// The task a desk is about: the one its state names, or, for whoever gets a hand-over (the
/// card is about the giver's task), what lies on their own desk.
pub fn own_task<'a>(state: &'a State, desk: &Desk) -> Option<&'a crate::api::Task> {
    let data = state.model.data.as_ref()?;
    let actor = data.actor(None, Some(&desk.handle))?;
    let named = data.tasks.iter().find(|task| Some(task.num) == desk.task)?;
    if crate::desks::holds(named, actor) {
        return Some(named);
    }
    data.tasks.iter().find(|task| crate::desks::holds(task, actor) && task.status == crate::api::Status::Doing).or(Some(named))
}

/// What somebody at a desk is doing, in one sentence, with what it is about.
pub fn status(state: &State, desk: &Desk) -> String {
    let data = state.model.data.as_ref();
    let task = |num: Option<u32>| num.and_then(|num| data?.tasks.iter().find(|task| task.num == num));
    match desk.state {
        DeskState::Hands => {
            let to = desk.to.as_deref().unwrap_or_default();
            messages::desks_hands_to(data.and_then(|data| data.actor(None, Some(to))).map_or(to, |actor| actor.display()))
        }
        DeskState::Asks => {
            // The receiver of a hand-over waits for the release, not for an answer.
            let receives = desk.card.as_ref().is_some_and(|card| {
                state.desk_cards().iter().any(|c| c.key == *card && c.to.as_deref() == Some(desk.handle.as_str()))
            });
            if receives {
                return messages::desks_needs_release().into();
            }
            let card = desk.card.as_ref().and_then(|id| state.model.inbox().into_iter().find(|item| item.id == *id));
            match card {
                Some(card) => messages::desks_waits_for(super::inbox_cards::title(card)),
                None => {
                    let mine = task(desk.task).and_then(|stuck| stuck.blocked_by.iter().find_map(|num| task(Some(*num)).filter(|t| data.is_some_and(|d| d.mine(t)))));
                    mine.map_or_else(|| messages::desks_waits_for_you().into(), |task| messages::desks_waits_for(&task.title))
                }
            }
        }
        DeskState::Works => messages::desks_works().into(),
        DeskState::Waits => match task(desk.task).and_then(crate::api::Task::blocker_text) {
            // Many reasons begin with the word themselves ("Wartet auf …").
            Some(reason) if reason.to_lowercase().starts_with(messages::desks_waits()) => reason,
            Some(reason) => messages::desks_blocked_by(reason),
            None => messages::desks_waits().into(),
        },
        DeskState::Idle => {
            let next = data.and_then(|data| {
                let actor = data.actor(None, Some(&desk.handle))?;
                data.tasks.iter().find(|task| crate::desks::holds(task, actor) && task.status == crate::api::Status::Todo)
            });
            next.map_or_else(|| messages::desks_nothing_open().into(), |task| messages::desks_next_up(&task.title))
        }
    }
}
