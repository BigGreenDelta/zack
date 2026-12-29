//! What agents want and do at the screens of the person's computers. The question and the way to end it stand above
//! every screen of the app, and the switch stands with the computers.
use super::widgets::*;
use crate::{
    icons,
    screens::{ScreenAct, Shown},
    state::{Act, State},
};
use rune::{El, col, row};
use zack_proto::screen::TurnState;

const ICON: f32 = 16.0;
/// Below this the buttons get a line of their own.
const WIDE: f32 = 900.0;

fn title(shown: &Shown<'_>) -> String {
    let turn = shown.turn;
    let (agent, from) = (&turn.agent, &turn.from);
    let end = turn.until.with_timezone(&chrono::Local).format("%H:%M");
    // "This computer" stands in other forms in German, so each has a sentence of its own.
    match (turn.state, turn.stopping, shown.on) {
        (TurnState::Asks, _, Some(place)) => {
            t!("screens.asks", agent = agent, from = from, place = place)
        }
        (TurnState::Asks, _, None) => t!("screens.asks_here", agent = agent, from = from),
        (_, true, Some(place)) => t!("screens.stop_requested", place = place),
        (_, true, None) => t!("screens.stop_requested_here").into(),
        (TurnState::Looks, _, Some(place)) => {
            t!(
                "screens.looks",
                agent = agent,
                from = from,
                place = place,
                end = end
            )
        }
        (TurnState::Looks, _, None) => {
            t!("screens.looks_here", agent = agent, from = from, end = end)
        }
        (TurnState::Acts, _, Some(place)) => {
            t!(
                "screens.acts",
                agent = agent,
                from = from,
                place = place,
                end = end
            )
        }
        (TurnState::Acts, _, None) => {
            t!("screens.acts_here", agent = agent, from = from, end = end)
        }
    }
}
/// What the person has to know beside it.
fn more(shown: &Shown<'_>) -> String {
    let job = &shown.turn.job;
    let note = match (shown.turn.state, shown.on) {
        (TurnState::Asks, _) => t!("screens.sees_everything"),
        (_, None) => t!("screens.escape_ends_it"),
        (TurnState::Acts, Some(_)) => t!("screens.yes_does_not_count"),
        (TurnState::Looks, Some(_)) => return job.clone(),
    };
    format!("{job}\n{note}")
}
fn buttons(s: &State, shown: &Shown<'_>) -> El {
    let t = &s.t;
    let (on, id) = (shown.on.map(str::to_owned), shown.turn.id);
    let end = Act::Screen(ScreenAct::Stop { on: on.clone(), id });
    let line = row().gap(8.0).items_center().flex_wrap();
    if shown.turn.state != TurnState::Asks {
        let stop =
            || button(t, Kind::Primary, None, t!("screens.stop"), "", end).key("screen-stop");
        return line.children((!shown.turn.stopping).then(stop));
    }
    let hours = |text: &str, hours: u8| {
        let chosen = (hours > 1) == s.screens.long;
        let act = Act::Screen(ScreenAct::Hours(hours));
        (None, text.to_owned(), chosen, act)
    };
    let yes = |act: bool| {
        Act::Screen(ScreenAct::Yes {
            act,
            on: on.clone(),
            id,
        })
    };
    line.child(segment(
        t,
        t!("screens.how_long"),
        vec![
            hours(t!("screens.one_hour"), 1),
            hours(t!("screens.eight_hours"), 8),
        ],
    ))
    .child(
        button(
            t,
            Kind::Secondary,
            None,
            t!("screens.look_only"),
            "",
            yes(false),
        )
        .key("screen-look"),
    )
    .child(
        button(
            t,
            Kind::Secondary,
            None,
            t!("screens.look_and_act"),
            "",
            yes(true),
        )
        .key("screen-act"),
    )
    .child(button(t, Kind::Quiet, None, t!("screens.no"), "", end).key("screen-no"))
}
fn wide(shown: &Shown<'_>, width: f32) -> bool {
    width >= WIDE || shown.turn.state != TurnState::Asks
}
/// How wide the buttons get, with their gaps.
fn buttons_width(shown: &Shown<'_>) -> f32 {
    let text = |text: &str| rune::text::measure(text, &[], MEDIUM, None).0;
    match shown.turn.state {
        TurnState::Asks => {
            let hours = text(t!("screens.one_hour"))
                + text(t!("screens.eight_hours"))
                + 2.0 * 18.0
                + 6.0
                + 2.0 * 2.0;
            let words = text(t!("screens.look_only"))
                + text(t!("screens.look_and_act"))
                + text(t!("screens.no"));
            hours + words + 3.0 * 22.0 + 3.0 * 8.0
        }
        _ if shown.turn.stopping => 0.0,
        _ => text(t!("screens.stop")) + 22.0,
    }
}
fn text_width(shown: &Shown<'_>, width: f32) -> f32 {
    let beside = match wide(shown, width) {
        true => buttons_width(shown) + 12.0,
        false => 0.0,
    };
    // The border, the padding, the icon and its gap.
    (width - 2.0 - 14.0 - 8.0 - ICON - 10.0 - beside).max(1.0)
}
/// The lines above the panel, in the order of `State::turns`.
pub fn notices(s: &State, width: f32) -> Vec<El> {
    let t = &s.t;
    let all = s.turns();
    all.iter()
        .map(|shown| {
            let asks = shown.turn.state == TurnState::Asks;
            let (color, icon) = match asks {
                true => (t.needs.glyph, &icons::WARN),
                false => (t.accent.mark, &icons::EYE),
            };
            let text = title(shown);
            let label = text.clone();
            let room = text_width(shown, width);
            let words = col()
                .w(room)
                .gap(2.0)
                .child(para(text, MEDIUM, t.ink).w(room))
                .child(para(more(shown), META, t.ink2).w(room));
            let head = row().gap(10.0).child(ic(icon, ICON, color)).child(words);
            let wide = wide(shown, width);
            let line = match wide {
                true => row().gap(12.0).items_center(),
                false => col().gap(8.0),
            };
            line.key(format!("screen-{}", shown.turn.id))
                .mb(8.0)
                .pl(14.0)
                .pr(8.0)
                .py(8.0)
                .radius(10.0)
                .fill(t.panel)
                .border(1.0, color)
                .role("status")
                .label(label)
                .child(head)
                .child(match wide {
                    true => buttons(s, shown),
                    false => buttons(s, shown).pl(ICON + 10.0),
                })
        })
        .collect()
}
/// How high they get, with the space below each.
pub fn height(s: &State, width: f32) -> f32 {
    let all = s.turns();
    let one = |shown: &Shown<'_>| {
        let line = Some(text_width(shown, width));
        let high = |text: &str, style| rune::text::measure(text, &[], style, line).1;
        let words = high(&title(shown), MEDIUM) + 2.0 + high(&more(shown), META);
        let inner = match wide(shown, width) {
            true => words.max(if shown.turn.stopping { 0.0 } else { 28.0 }),
            false => words + 8.0 + 28.0,
        };
        inner + 16.0 + 2.0 + 8.0
    };
    all.iter().map(one).sum()
}

/// Whether agents of the other computers may work on this one at all.
fn agents_come(s: &State) -> bool {
    let all = s.computers.iter().flatten().filter(|c| !c.removed);
    let mut here = all.filter(|c| Some(&c.name) == s.screens.here.as_ref());
    here.next().is_none_or(|c| c.agents_allowed)
}
/// The switch of this computer, below the title of the list.
pub fn switch(s: &State) -> Option<El> {
    let t = &s.t;
    let is_on = s.screen_here()?;
    let turning = s.screens.turning && !is_on;
    let act = Act::Screen(ScreenAct::Switch(!is_on));
    let note = match (turning, is_on) {
        (true, _) => {
            t!("screens.a_minute_first")
        }
        (_, true) if !agents_come(s) => {
            t!("screens.others_need_agents_on")
        }
        (_, true) => {
            t!("screens.every_job_asks")
        }
        (_, false) => {
            t!("screens.only_after_your_yes")
        }
    };
    let word = match (turning, is_on) {
        (true, _) => t!("screens.turning_on"),
        (_, true) => t!("screens.on"),
        (_, false) => t!("screens.off"),
    };
    let line = row()
        .key("screen-switch")
        .px(8.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .role("switch")
        .label(t!("screens.may_use"))
        .checked(is_on)
        .child(checkbox(t, is_on))
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .gap(2.0)
                .child(txt(t!("screens.may_use"), MEDIUM, t.ink))
                .child(para(note, META, t.ink2)),
        )
        .child(txt(word, META, if is_on { t.ink } else { t.ink3 }));
    Some(match turning {
        true => line,
        false => focusable(line.on_press(on(act)), t),
    })
}
