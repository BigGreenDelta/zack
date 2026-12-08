use super::*;
use crate::{
    CARD_WAKE, Flight,
    api::{InboxAction, InboxItem, InboxKind},
    state::{eyebrow, inbox_label},
};
use rune::{Drag, Live, Phase, ScrollSpec, Spring, SpringPair};

const DURATION: f64 = 0.42;
/// A card is as tall as everything on it (title, text, options, footer), from a short
/// assignment up to four answer options, and never taller than the window leaves room for.
/// Only what still does not fit scrolls inside it.
const CARD_MIN: f32 = 200.0;
const CARD_MAX: f32 = 468.0;
const WIDTH: f32 = 560.0;
const THRESHOLD: f32 = 96.0;

pub fn view(state: &State, look: Look) -> El {
    let cards = state.model.inbox();
    let waiting = cards.len();
    let mut squares = row().gap(4.0).pb(6.0);
    for index in 0..waiting.min(12) {
        squares = squares.child(
            el().size(11.0, 11.0)
                .radius(3.0)
                .fill(if index == 0 { Color::WHITE.alpha(0.5) } else { Color::WHITE.alpha(0.08) })
                .border(1.0, Color::WHITE.alpha(0.12)),
        );
    }
    let lede = match waiting {
        0 => "Nichts wartet auf dich.".to_string(),
        1 => "1 wartet auf dich".into(),
        n => format!("{n} warten auf dich"),
    };
    let head = header("Inbox", Some(lede), Some(squares));
    let mut column = col()
        .key("inbox")
        .w_full()
        .max_w(WIDTH + 32.0)
        .grow(1.0)
        .min_h(0.0)
        .child(head);
    let Some(item) = cards.first().copied() else {
        let mut empty = super::empty("Alles erledigt.", "inbox-empty");
        if let Some(flight) = &state.flight {
            empty = col()
                .w_full()
                .child(col().w_full().h(CARD_MIN).px(16.0).child(outgoing(state, flight)))
                .child(empty);
        }
        if state.undo.is_some() {
            empty = empty.child(row().w_full().justify_center().child(undo()));
        }
        return wrap(column.child(empty));
    };
    // The card sits in the flow and sizes the stack; the cards behind it peek out underneath.
    let mut stack = col().key("inbox-stack").w_full().min_h(0.0).shrink().px(16.0).pb(26.0);
    for (depth, inset) in [(2usize, 32.0), (1, 16.0)] {
        if waiting > depth {
            stack = stack.child(tile(
                el().pin(Some(16.0 + inset), Some(0.0), Some(16.0 + inset), Some(26.0 - inset * 0.8))
                    .radius(26.0),
            )
            .opacity(1.0 - depth as f32 * 0.25));
        }
    }
    let mut card = card_face(state, item, true, look)
        .w_full()
        .shrink()
        .key(format!("card-{}", item.id))
        .live_offset(state.drag.smooth(Spring::new(0.24, 0.0)))
        .on_drag(move |state: &mut State, drag, tx| drag_card(state, drag, tx, look.reduced));
    if !look.reduced {
        card = card.transition(
            Transition::offset(0.0, 16.0)
                .combined(Transition::scale(0.97))
                .springs(SpringPair::new(Spring::new(0.34, 0.18), Spring::NONE)),
        );
    }
    stack = stack.child(card);
    if let Some(flight) = &state.flight {
        stack = stack.child(outgoing(state, flight));
    }
    let actions = row()
        .w_full()
        .pt(18.0)
        .gap(30.0)
        .justify_center()
        .items_start()
        .child(action(state, item, InboxAction::Drop, "↓", look))
        .child(action(state, item, InboxAction::Later, "←", look))
        .child(action(state, item, InboxAction::Pass(None), "↑", look))
        .child(action(state, item, InboxAction::Accept, "→", look));
    let options = item
        .task
        .as_ref()
        .and_then(|t| t.options.as_ref())
        .filter(|_| item.kind == InboxKind::Answer)
        .map_or(0, |o| o.len().min(4));
    let mut hints = row().w_full().pt(18.0).gap(18.0).justify_center();
    if options > 0 {
        hints = hints.child(shortcut(&format!("1 – {options}"), "Antwort wählen"));
    }
    hints = hints.child(shortcut("↵", "Öffnen"));
    if state.undo.is_some() {
        hints = hints.child(undo());
    }
    column = column.child(stack).child(actions).child(hints);
    wrap(column)
}

fn wrap(column: El) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .items_center()
        .child(column)
}

fn card_face(state: &State, item: &InboxItem, interactive: bool, look: Look) -> El {
    let data = state.model.data.as_ref();
    let mut card = sheet(
        col()
            .min_h(CARD_MIN)
            .max_h(CARD_MAX)
            .radius(26.0)
            .padding(22.0)
            .gap(14.0),
        false,
    );
    // The card's own light: a cool sheen from the top, as on the web.
    card = card.radial_gradient(
        [0.5, -0.2],
        [520.0, 260.0],
        [(0.0, hex("#8fa8ff").alpha(0.14)), (1.0, Color::TRANSPARENT)],
    );
    if matches!(item.kind, InboxKind::Draft | InboxKind::IdeaDraft) {
        card = card.border(1.2, Color::WHITE.alpha(0.3)).border_dash(5.0, 5.0);
    }
    if matches!(item.kind, InboxKind::Expiry | InboxKind::ExperimentDue) {
        card = card.border(1.0, glut().alpha(0.5));
    }
    let from = data.and_then(|d| d.actor(None, item.from.as_deref()));
    let person = from
        .map(|a| a.display().to_string())
        .or_else(|| item.from.clone())
        .unwrap_or_else(|| "Zack".into());
    let agent = from.is_some_and(|a| a.agent()) || item.from_kind.as_deref() == Some("agent");
    let mut who = col().grow(1.0).min_w(0.0).child(
        label(person, if agent { MONO.lh(18.0) } else { STRONG }, text_1()).truncate(),
    );
    if let Some(age) = ago(item.created_at.as_deref()) {
        who = who.child(label(age, META, text_3()));
    }
    let eyebrow_color = match item.kind {
        InboxKind::Expiry | InboxKind::ExperimentDue => glut(),
        InboxKind::Suggestion | InboxKind::Draft | InboxKind::IdeaDraft | InboxKind::IdeaSuggestion if agent => hex(SCHIMMER[0]),
        _ => text_2(),
    };
    let lead = if matches!(item.kind, InboxKind::ExperimentDue | InboxKind::IdeaRevisit) {
        el().size(40.0, 40.0)
            .radius(999.0)
            .center()
            .fill(fill_1())
            .border(1.0, line())
            .child(icon(&icons::BULB, 18.0, text_2()))
    } else {
        avatar(from, 40.0)
    };
    card = card.child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(lead)
            .child(who)
            .child(super::lists::capsule(eyebrow(item.kind), eyebrow_color)),
    );
    if let Some(idea) = &item.idea {
        return idea_card_body(card, item, idea, interactive);
    }
    let Some(task) = &item.task else {
        return card.child(label(item.comment.as_deref().unwrap_or("Eintrag"), CARD, text_1()).wrap());
    };
    // Sized by its content (no grow: that would zero its flex basis), shrinking only when the
    // card reaches its maximum or the window's height.
    let mut content = col()
        .w_full()
        .min_h(0.0)
        .shrink()
        .gap(12.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(24.0)
        .child(label(&task.title, CARD, text_1()).w_full().wrap());
    if item.kind == InboxKind::Draft && task.source_id.is_some() {
        content = content.child(label("aus einem Transkript", META, text_2()));
    }
    match item.kind {
        InboxKind::Answer => {
            if let Some(options) = &task.options {
                content = content.child(label("Welche Option?", META_STRONG, text_2()));
                for (index, option) in options.iter().take(4).enumerate() {
                    let mut choice = row()
                        .key(format!("answer-{}", index + 1))
                        .w_full()
                        .h(46.0)
                        .px(14.0)
                        .gap(12.0)
                        .center_y()
                        .radius(12.0)
                        .fill(Color::WHITE.alpha(0.05))
                        .border(1.0, line_strong())
                        .child(keycap(&(index + 1).to_string()))
                        .child(label(option, LEDE, text_1()).truncate());
                    if interactive {
                        choice = choice
                            .role("button")
                            .label(option)
                            .focusable(true)
                            .press_on_return()
                            .hover_fill(fill_2())
                            .press_scale(0.985)
                            .on_press_tx(move |state: &mut State, tx| {
                                state.inbox_action(InboxAction::Answer(index), tx);
                            });
                    }
                    content = content.child(choice);
                }
            }
        }
        InboxKind::Suggestion => {
            content = content.child(super::panel::patch_view(item.patch.as_ref(), task));
        }
        _ => {
            if let Some(body) = task.body.as_ref().or(task.preview.as_ref()).filter(|b| !b.trim().is_empty()) {
                content = content.child(label(body, LEDE, text_2()).w_full().wrap());
            }
        }
    }
    let mut footer = row().w_full().gap(8.0).center_y();
    if let Some(project) = data.and_then(|d| d.project(task)) {
        footer = footer
            .child(bead(project_hue(data, project), 7.0))
            .child(label(&project.name, BODY, text_2()));
    }
    footer = footer
        .child(el().grow(1.0))
        .child(label(task.reference(), MONO, text_3()));
    let _ = look;
    // A short card keeps its footer at the bottom.
    card.child(content).child(el().grow(1.0)).child(footer)
}

fn idea_card_body(card: El, item: &InboxItem, idea: &crate::api::ideas::InboxIdea, interactive: bool) -> El {
    let mut content = col()
        .w_full()
        .min_h(0.0)
        .shrink()
        .gap(10.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(24.0)
        .child(label(&idea.title, CARD, text_1()).w_full().wrap());
    match item.kind {
        InboxKind::ExperimentDue => {
            if let Some(title) = &idea.experiment_title {
                content = content.child(label(title, STRONG, text_1()).w_full().wrap());
            }
            if let Some(hyp) = &idea.experiment_hypothesis {
                content = content.child(label(hyp, LEDE, text_2()).w_full().wrap());
            }
            if let Some(th) = &idea.experiment_threshold {
                content = content.child(label(format!("Schwelle: {th}"), META, text_3()).w_full().wrap());
            }
            content = content.child(label("Experiment ist fällig. Jetzt auswerten?", META_STRONG, text_2()));
        }
        InboxKind::IdeaRevisit => {
            if let Some(trigger) = &idea.revisit_trigger {
                content = content.child(label(format!("Wiedervorlage-Auslöser: {trigger}"), LEDE, text_2()).w_full().wrap());
            }
            content = content.child(label("Wieder auf die Wand holen oder geparkt lassen?", META_STRONG, text_2()));
        }
        InboxKind::IdeaDraft => {
            if let Some(quote) = &idea.quote {
                content = content.child(label(format!("„{quote}“"), LEDE, text_2()).w_full().wrap());
            } else if let Some(body) = &idea.body {
                content = content.child(label(body, LEDE, text_2()).w_full().wrap());
            }
            content = content.child(label("Als Funke auf die Wand übernehmen?", META_STRONG, text_2()));
        }
        InboxKind::IdeaSuggestion => {
            if let Some(patch) = &idea.patch {
                content = content.child(label(patch.to_string(), MONO, text_2()).w_full().wrap());
            } else if let Some(comment) = idea.comment.as_ref().or(item.comment.as_ref()) {
                content = content.child(label(comment, LEDE, text_2()).w_full().wrap());
            }
            content = content.child(label("Vorschlag auf diese Idee anwenden?", META_STRONG, text_2()));
        }
        _ => {
            if let Some(comment) = &item.comment {
                content = content.child(label(comment, LEDE, text_2()).w_full().wrap());
            }
        }
    }
    let num = idea.num;
    let mut open_btn = row()
        .key(format!("inbox-open-idea-{num}"))
        .gap(6.0)
        .center_y()
        .child(icon(&icons::BULB, 13.0, text_2()))
        .child(label("Idee öffnen", META, text_2()));
    if interactive {
        open_btn = open_btn
            .role("button")
            .label(format!("Idee I-{num} öffnen"))
            .focusable(true)
            .press_on_return()
            .px(8.0)
            .py(4.0)
            .radius(999.0)
            .hover_fill(fill_1())
            .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx));
    }
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(open_btn)
        .child(el().grow(1.0))
        .child(label(format!("I-{num}"), MONO, text_3()));
    card.child(content).child(el().grow(1.0)).child(footer)
}

fn outgoing(state: &State, flight: &Flight) -> El {
    card_face(state, &flight.item, false, Look { vibrancy: false, blur: false, reduced: true })
        .pin(Some(16.0), Some(0.0), Some(16.0), None)
        .key(format!("flight-{}", flight.item.id))
        .live_offset(flight.offset.smooth(Spring::new(0.3, 0.0)))
}

/// One of the four round actions under the card. Accepting is chrome, dropping glows ember.
fn action(state: &State, item: &InboxItem, action: InboxAction, arrow: &str, look: Look) -> El {
    let caption = inbox_label(item, &action);
    let enabled = caption.is_some();
    let caption = caption.unwrap_or(match action {
        InboxAction::Accept => "Annehmen",
        InboxAction::Later => "Später",
        InboxAction::Pass(_) => "Weitergeben",
        _ => "Zurückgeben",
    });
    let size = match action {
        InboxAction::Accept => 64.0,
        InboxAction::Drop => 60.0,
        _ => 54.0,
    };
    let glyph = match action {
        InboxAction::Accept => &icons::CHECK,
        InboxAction::Later => &icons::CLOCK,
        InboxAction::Pass(_) => &icons::FORWARD,
        _ => &icons::CLOSE,
    };
    let mut face = match action {
        InboxAction::Accept => theme::orb(state.art.as_ref(), size)
            .shadow(10.0, 26.0, hex("#4678ff").alpha(0.55))
            .child(icon(glyph, 24.0, on_chrome())),
        InboxAction::Drop => el()
            .size(size, size)
            .radius(size / 2.0)
            .center()
            .fill(glut().alpha(0.16))
            .radial_gradient([0.5, 0.2], size, [(0.0, glut().alpha(0.28)), (1.0, Color::TRANSPARENT)])
            .border(1.2, glut().alpha(0.65))
            .shadow(0.0, 22.0, glut().alpha(0.35))
            .child(icon(glyph, 22.0, hex("#ffb59e"))),
        _ => float(el().size(size, size).radius(size / 2.0).center(), look.blur)
            .child(icon(glyph, 20.0, text_1())),
    };
    if !enabled {
        face = face.opacity(0.35);
    }
    let key = match action {
        InboxAction::Accept => "inbox-action-Accept",
        InboxAction::Later => "inbox-action-Later",
        InboxAction::Pass(_) => "inbox-action-Pass",
        _ => "inbox-action-Drop",
    };
    let mut button = col()
        .key(key)
        .w(96.0)
        .gap(7.0)
        .items_center()
        .child(face.press_scale(0.94).motion(rune::tok::motion::SNAPPY))
        .child(label(caption, META_STRONG, if enabled { text_1() } else { text_3() }))
        .child(keycap(arrow));
    if enabled {
        button = button
            .role("button")
            .label(caption)
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 4.0, strom().alpha(0.7))
            .on_press_tx(move |state: &mut State, tx| {
                state.inbox_action(action.clone(), tx);
            });
    }
    button
}

fn undo() -> El {
    row()
        .key("undo-inbox")
        .role("button")
        .label("Rückgängig")
        .focusable(true)
        .press_on_return()
        .h(28.0)
        .px(6.0)
        .radius(8.0)
        .center_y()
        .hover_fill(fill_1())
        .on_press_tx(State::undo_last)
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
            let action = if projected[0].abs() > projected[1].abs() && projected[0].abs() > THRESHOLD {
                Some(if projected[0] > 0.0 { InboxAction::Accept } else { InboxAction::Later })
            } else if projected[1] > THRESHOLD {
                Some(InboxAction::Drop)
            } else if projected[1] < -THRESHOLD {
                Some(InboxAction::Pass(None))
            } else {
                None
            };
            let old = state.card().cloned();
            let skip = old.as_ref().is_some_and(crate::state::skips);
            let acted = !drag.cancelled()
                && action.clone().is_some_and(|action| state.inbox_action(action, tx));
            if acted {
                let removed = !(action == Some(InboxAction::Later) && skip);
                if !reduced && removed {
                    if let (Some(item), Some(action)) = (old, action) {
                        let target = match action {
                            InboxAction::Accept => [700.0, delta[1] * 2.0],
                            InboxAction::Later => [-700.0, delta[1] * 2.0],
                            _ => [delta[0] * 2.0, 560.0],
                        };
                        // Mount the departing card at the release position before its spring starts.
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
