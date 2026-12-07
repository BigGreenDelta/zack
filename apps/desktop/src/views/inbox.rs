use super::*;
use crate::{
    CARD_WAKE, Flight,
    api::{InboxAction, InboxItem, InboxKind},
    state::inbox_label,
};
use rune::{Drag, Live, Phase, ScrollSpec, Spring, Transition};

const DURATION: f64 = 0.4;
const CARD_HEIGHT: f32 = 276.0;

pub fn view(state: &State, reduced: bool) -> El {
    let mut column = col().key("inbox").w_full().grow(1.0).min_h(0.0).center();
    let Some(item) = state.card() else {
        if let Some(flight) = &state.flight {
            column = column.child(
                col()
                    .w_full()
                    .max_w(560.0)
                    .h(CARD_HEIGHT)
                    .child(outgoing(state, flight)),
            );
        }
        let empty = label("Alles erledigt.", BODY, muted()).key("inbox-empty");
        if state.undo.is_some() {
            return column.child(empty).child(row().py(10.0).child(undo(state)));
        }
        return column.child(empty);
    };
    let inbox_len = state.model.data.as_ref().map_or(0, |d| d.inbox.len());
    let mut stack = col()
        .key("inbox-stack")
        .w_full()
        .max_w(560.0)
        .h(CARD_HEIGHT + 22.0);
    for (depth, inset) in [(2, 20.0), (1, 10.0)] {
        if inbox_len > depth {
            stack = stack.child(
                el().pin(Some(inset), Some(0.0), Some(inset), None)
                    .h(CARD_HEIGHT + inset)
                    .radius(12.0)
                    .fill(surface())
                    .border(1.0, line()),
            );
        }
    }
    let mut card = card_face(state, item, true, reduced)
        .key(format!("card-{}", item.id))
        .live_offset(state.drag.smooth(Spring::new(0.24, 0.0)))
        .on_drag(move |state: &mut State, drag, tx| drag_card(state, drag, tx, reduced));
    if !reduced && state.flight.is_some() {
        card = card.transition(
            Transition::offset(0.0, 13.0)
                .springs(rune::SpringPair::new(Spring::new(0.28, 0.0), Spring::NONE)),
        );
    }
    stack = stack.child(card);
    if let Some(flight) = &state.flight {
        stack = stack.child(outgoing(state, flight));
    }
    let mut actions = row().w_full().h(38.0).center_y().gap(6.0);
    for (key, action) in [
        ("←", InboxAction::Later),
        ("→", InboxAction::Accept),
        ("↓", InboxAction::Drop),
    ] {
        if let Some(name) = inbox_label(item, action) {
            actions = actions.child(action_button(key, name, action));
        }
    }
    actions = actions.child(el().grow(1.0));
    if state.undo.is_some() {
        actions = actions.child(undo(state));
    }
    column.child(
        col()
            .w_full()
            .max_w(560.0)
            .gap(8.0)
            .child(stack)
            .child(actions),
    )
}

fn card_face(state: &State, item: &InboxItem, interactive: bool, reduced: bool) -> El {
    let mut card = col()
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .h(CARD_HEIGHT)
        .radius(12.0)
        .fill(surface())
        .padding(24.0)
        .gap(12.0);
    if item.kind == InboxKind::Draft {
        card = card.border(1.0, tone("#69717f")).border_dash(3.0, 4.0);
    } else {
        let mut bezel = el()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(12.0)
            .border_gradient(1.0, tone("#a3acb9"), tone("#565e6c"));
        if interactive && !state.plain && !reduced {
            bezel = bezel.shader(metal::sheen(0.26, true));
        }
        card = card.child(bezel);
    }
    let purpose = match item.kind {
        InboxKind::Assigned => "Neue Aufgabe",
        InboxKind::Draft => "Entwurf",
        InboxKind::Expiry => "Noch relevant?",
        InboxKind::Answer => "Antwort erbeten",
        InboxKind::Approval => "Freigabe nötig",
        InboxKind::Suggestion => "Änderungsvorschlag",
        InboxKind::Mention => "Erwähnung",
    };
    let Some(task) = &item.task else {
        return card.child(label(purpose, PANEL, ink()));
    };
    let (sender, agent) = overlays::actor(
        state.model.data.as_ref(),
        task.creator_id.as_deref(),
        task.creator.as_deref(),
    );
    let agent = task
        .creator_kind
        .as_deref()
        .map_or(agent, |kind| kind == "agent");
    let heading = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(label(
            purpose,
            TITLE,
            if item.kind == InboxKind::Expiry {
                danger()
            } else {
                ink()
            },
        ))
        .child(label("·", META, muted()))
        .child(actor_label(sender, META, muted(), agent).grow(1.0))
        .child(label(task.reference(), MONO, quiet()));
    let mut content = col()
        .w_full()
        .min_h(0.0)
        .grow(1.0)
        .shrink()
        .gap(10.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(label(&task.title, PAGE, ink()).w_full().wrap_anywhere());
    if let Some(body) = &task.body {
        content = content.child(label(body, BODY, muted()).w_full().wrap_anywhere());
    }
    if let Some(options) = task
        .options
        .as_ref()
        .filter(|_| item.kind == InboxKind::Answer)
    {
        for (index, option) in options.iter().take(4).enumerate() {
            if interactive {
                content = content.child(action_button(
                    &(index + 1).to_string(),
                    option,
                    InboxAction::Answer(index),
                ));
            }
        }
    }
    card.child(heading).child(content)
}

fn outgoing(state: &State, flight: &Flight) -> El {
    card_face(state, &flight.item, false, true)
        .key(format!("flight-{}", flight.item.id))
        .live_offset(flight.offset.smooth(Spring::new(0.28, 0.0)))
}

fn action_button(key: &str, name: &str, action: InboxAction) -> El {
    row()
        .key(format!("inbox-action-{action:?}"))
        .h(34.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .hover_fill(surface())
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .on_press_tx(move |state: &mut State, tx| {
            state.inbox_action(action, tx);
        })
        .child(keycap(key))
        .child(label(name, META, muted()).min_w(0.0).truncate())
}

fn undo(_: &State) -> El {
    row()
        .key("undo-inbox")
        .h(34.0)
        .px(6.0)
        .center_y()
        .radius(8.0)
        .hover_fill(surface())
        .role("button")
        .label("Rückgängig")
        .focusable(true)
        .press_on_return()
        .on_press_tx(|state: &mut State, tx| {
            if let Some(undo) = state.undo.clone() {
                state.submit(crate::api::Edit::Undo(undo), crate::Submitted::Undo, tx);
            }
        })
        .child(shortcut("Z", "Rückgängig"))
}

fn drag_card(state: &mut State, drag: &mut Drag, tx: &mut Tx, reduced: bool) {
    let delta = [drag.dx, drag.dy];
    match drag.phase {
        Phase::Down => {
            state.drag_sample = (tx.clock(), [0.0, 0.0]);
            state.velocity = [0.0, 0.0];
        }
        Phase::Move => {
            let (time, last) = state.drag_sample;
            let dt = (tx.clock() - time).max(0.008) as f32;
            state.velocity = [(delta[0] - last[0]) / dt, (delta[1] - last[1]) / dt];
            state.drag_sample = (tx.clock(), delta);
            if !reduced {
                state.drag.snap(delta);
            }
        }
        Phase::Up => {
            let speed = if tx.clock() - state.drag_sample.0 < 0.1 {
                state.velocity
            } else {
                [0.0; 2]
            };
            let projected = [delta[0] + speed[0] * 0.08, delta[1] + speed[1] * 0.08];
            let action = if projected[0].abs() > projected[1].abs() && projected[0].abs() > 96.0 {
                Some(if projected[0] > 0.0 {
                    InboxAction::Accept
                } else {
                    InboxAction::Later
                })
            } else if projected[1] > 96.0 {
                Some(InboxAction::Drop)
            } else {
                None
            };
            let old = state.card().cloned();
            if !drag.cancelled() && action.is_some_and(|action| state.inbox_action(action, tx)) {
                if !reduced {
                    if let Some(item) = old {
                        let target = match action.unwrap() {
                            InboxAction::Accept => [640.0, delta[1] * 2.0],
                            InboxAction::Later => [-640.0, delta[1] * 2.0],
                            _ => [delta[0] * 2.0, 540.0],
                        };
                        // Mount the departing card at the release position before starting its spring.
                        let launch_at = tx.clock() + 0.016;
                        let velocity = speed.map(|axis| axis.clamp(-4500.0, 4500.0));
                        state.flight = Some(Flight {
                            item,
                            offset: Live::new(delta),
                            launch: Some((launch_at, target, velocity)),
                            until: launch_at + DURATION,
                        });
                        tx.wake_at_key(CARD_WAKE, launch_at);
                    }
                }
                state.drag = Live::new([0.0, 0.0]);
            } else {
                state.drag.set([0.0, 0.0]);
            }
        }
    }
}
