use super::*;
use super::inbox_cards as cards;
use crate::{
    CARD_WAKE, Flight,
    api::{InboxAction, InboxItem, InboxKind},
    requests::{self, Sender, Side},
    state::{eyebrow, inbox_label},
};
use rune::{Drag, Live, Phase, ScrollSpec, Spring, SpringPair};

const DURATION: f64 = 0.42;
/// A card is as tall as everything on it (title, text, options, footer), from a short
/// assignment up to four answer options, and never taller than the window leaves room for.
/// Only what still does not fit scrolls inside it.
const CARD_MIN: f32 = 200.0;
const CARD_MAX: f32 = 468.0;
/// An opened card makes room for its whole text, still inside the window.
const CARD_OPEN: f32 = 640.0;
const WIDTH: f32 = 560.0;
const THRESHOLD: f32 = 96.0;

pub fn view(state: &State, look: Look) -> El {
    let cards = state.model.inbox();
    let review = state.model.data.as_ref().and_then(|data| data.area_review.clone());
    let has_review = review.is_some();
    let waiting = cards.len() + usize::from(has_review) + super::time::inbox_time_weeks(state);
    let mut squares = row().gap(4.0).pb(6.0);
    for index in 0..waiting.min(12) {
        squares = squares.child(
            el().size(11.0, 11.0)
                .radius(3.0)
                .fill(if index == 0 { Color::WHITE.alpha(0.5) } else { Color::WHITE.alpha(0.08) })
                .border(1.0, Color::WHITE.alpha(0.12)),
        );
    }
    let newer = state.model.data.as_ref().map_or(0, |data| data.newer_inbox_items);
    let lede = match (waiting, newer) {
        (0, 0) => "Nichts wartet auf dich.".to_string(),
        (0, _) => "Keine Karten in dieser Version sichtbar.".into(),
        (1, _) => "1 Karte wartet auf dich".into(),
        (n, _) => format!("{n} Karten warten auf dich"),
    };
    let head = header("Inbox", Some(lede), Some(squares));
    if state.inbox_ui.gallery {
        return gallery(state, look, head);
    }
    let mut column = col()
        .key("inbox")
        .w_full()
        .max_w(WIDTH + 32.0)
        .grow(1.0)
        .min_h(0.0)
        .child(head)
        .child(cards::switch(state));
    if state.inbox_ui.notiert {
        return wrap(column.child(cards::records(state, look)));
    }
    if let Some(id) = review {
        let dismiss = ghost("review-areas-dismiss", "Erledigt", None, move |state, tx| {
            state.submit(crate::api::Edit::DismissAreaReview(id.clone()), crate::Submitted::None, tx);
        }).disabled(state.pending.is_some());
        column = column.child(col().w_full().gap(10.0).padding(20.0)
            .child(label("Bereiche prüfen", PANEL, text_1()))
            .child(label("Wir empfehlen Zeit, Wiki, Ideen und Agent-Ausführung. Die übrigen Bereiche kannst du in den Einstellungen ausschalten.", BODY, text_2()).wrap())
            .child(row().gap(8.0)
                .child(ghost("review-areas-settings", "Einstellungen öffnen", None, State::open_settings))
                .child(dismiss)));
    }
    // Where the last answer went, right above the next card.
    if let Some(receipt) = cards::receipt(state) {
        column = column.child(receipt);
    }
    if newer > 0 {
        let notice = if newer == 1 {
            "1 Karte braucht eine neuere Version.".into()
        } else {
            format!("{newer} Karten brauchen eine neuere Version.")
        };
        column = column.child(row().px(16.0).pb(8.0).child(label(notice, META, text_2())));
    }
    column = column.children(super::time::inbox_time(state));
    let Some(item) = cards.first().copied() else {
        if (has_review || newer > 0) && state.flight.is_none() && state.undo.is_none() {
            return wrap(column);
        }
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
        if cards.len() > depth {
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
    let id = item.id.clone();
    stack = stack.child(super::context::with_menu(
        card.focusable(true).role("group").label("Inbox-Eintrag"),
        move |state| context_items(state, &id),
    ));
    if let Some(flight) = &state.flight {
        stack = stack.child(outgoing(state, flight));
    }
    // Keyed by the card and its question: a press that began on one card's action, or on one
    // step of a clarification, never lands on the next.
    let actions = row()
        .key(format!("inbox-actions-{}-{}", item.id, state.inbox_ui.step(item)))
        .w_full()
        .pt(18.0)
        .gap(30.0)
        .justify_center()
        .items_start()
        .child(action(state, item, InboxAction::Drop, "↓", look))
        .child(action(state, item, InboxAction::Later, "←", look))
        .child(action(state, item, InboxAction::Pass(None), "↑", look))
        .child(action(state, item, InboxAction::Accept, "→", look));
    let options = if item.kind == InboxKind::Request {
        state.request_choices(item).0.len().min(4)
    } else {
        item.task
            .as_ref()
            .and_then(|t| t.options.as_ref())
            .filter(|_| item.kind == InboxKind::Answer)
            .map_or(0, |o| o.len().min(4))
    };
    let mut hints = row().w_full().pt(18.0).gap(18.0).justify_center();
    if options > 1 {
        hints = hints.child(shortcut(&format!("1 – {options}"), "Antwort wählen"));
    }
    let open = state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let recommended = item.kind == InboxKind::Request && state.request_choices(item).0.iter().any(|c| c.recommended);
    hints = hints.child(shortcut("↵", if recommended { "Empfohlen" } else if open { "Schließen" } else { "Öffnen" }));
    if recommended || open {
        hints = hints.child(shortcut("D", if open { "Schließen" } else { "Details" }));
    }
    if item.kind == InboxKind::Request && state.request_choices(item).1.contains(&requests::Field::Reply) {
        hints = hints.child(shortcut("R", "Antworten"));
    }
    if item.task.is_some() || item.request.as_ref().and_then(|r| r.task).is_some() {
        hints = hints.child(shortcut("O", "Aufgabe"));
    }
    if state.undo.is_some() {
        hints = hints.child(undo());
    }
    column = column.child(stack).child(actions).child(hints);
    wrap(column)
}

pub(super) fn context_items(state: &State, id: &str) -> Vec<super::context::Item> {
    use super::context::{Item, references};
    let Some(item) = state.card().filter(|item| item.id == id) else {
        return vec![];
    };
    let mut items = Vec::new();
    if let Some(task) = &item.task {
        let num = task.num;
        items.push(Item::new("Aufgabe öffnen", move |s, tx| {
            s.open_task(num, tx)
        }));
    }
    if state.pending.is_none() {
        let actions = [
            InboxAction::Accept,
            InboxAction::Later,
            InboxAction::Pass(None),
        ];
        for action in actions {
            if let Some(label) = inbox_label(item, &action) {
                items.push(menu_action(id, label, action));
            }
        }
        if item.kind == InboxKind::Answer
            && let Some(options) = item.task.as_ref().and_then(|task| task.options.as_ref())
        {
            for (index, option) in options.iter().take(4).enumerate() {
                let (id, option) = (id.to_owned(), option.clone());
                items.push(Item::new(format!("Antwort: {option}"), move |s, tx| {
                    if s.card()
                        .filter(|item| item.id == id)
                        .and_then(|item| item.task.as_ref())
                        .and_then(|task| task.options.as_ref())
                        .and_then(|options| options.get(index))
                        == Some(&option)
                    {
                        s.inbox_action_for(Some(&id), InboxAction::Answer(index), tx);
                    }
                }));
            }
        }
    }
    let path = item
        .task
        .as_ref()
        .map_or_else(|| "/inbox".into(), |task| format!("/inbox?t={}", task.num));
    items.extend(references(id.to_owned(), path));
    if let Some(label) = inbox_label(item, &InboxAction::Drop).filter(|_| state.pending.is_none()) {
        items.push(menu_action(id, label, InboxAction::Drop).danger());
    }
    items
}

fn menu_action(id: &str, label: impl Into<String>, action: InboxAction) -> super::context::Item {
    let id = id.to_owned();
    super::context::Item::new(label, move |s, tx| {
        s.inbox_action_for(Some(&id), action.clone(), tx);
    })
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
    let open = interactive && state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let sender = data.map_or(Sender::System, |d| requests::sender(item, d));
    let mut card = sheet(
        col()
            .min_h(CARD_MIN)
            .max_h(if open { CARD_OPEN } else { CARD_MAX })
            .radius(26.0)
            .padding(22.0)
            .gap(14.0),
        false,
    );
    // The card's own light: from the top, in the project's colour when it has one.
    let project = item
        .task
        .as_ref()
        .and_then(|task| data.and_then(|d| d.project(task)))
        .or_else(|| {
            let num = item.request.as_ref()?.task?;
            let task = data?.tasks.iter().find(|t| t.num == num)?;
            data?.project(task)
        });
    let sheen = project.map_or(hex("#8fa8ff"), |p| project_hue(data, p));
    card = card.radial_gradient(
        [0.5, -0.2],
        [520.0, 260.0],
        [(0.0, sheen.alpha(0.14)), (1.0, Color::TRANSPARENT)],
    );
    // An agent's card carries the agent shimmer on its edge; a draft is dashed.
    if sender.agent() {
        card = card.border_gradient(1.2, hex(SCHIMMER[0]).alpha(0.7), hex(SCHIMMER[2]).alpha(0.35));
    }
    if item.kind == InboxKind::Draft {
        card = card.border(1.2, Color::WHITE.alpha(0.3)).border_dash(5.0, 5.0);
    }
    if item.kind == InboxKind::Expiry {
        card = card.border(1.0, glut().alpha(0.5));
    }
    let eyebrow_color = match item.kind {
        InboxKind::Expiry => glut(),
        _ if sender.agent() => hex(SCHIMMER[0]),
        _ => text_2(),
    };
    let caption = if item.kind == InboxKind::Request {
        requests::eyebrow(item.request.as_deref())
    } else {
        eyebrow(item.kind)
    };
    card = card.child(cards::sender_head(state, item, caption, eyebrow_color));
    // Sized by its content (no grow: that would zero its flex basis), shrinking only when the
    // card reaches its maximum or the window's height.
    let mut content = col()
        .w_full()
        .min_h(0.0)
        .shrink()
        .gap(12.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(24.0);
    // One line on the face; the opened card has it in full.
    if let Some(why) = cards::why_line(item, data).filter(|_| !open) {
        content = content.child(label(why, META, text_2()).w_full().truncate());
    }
    let Some(task) = item.task.as_ref().filter(|_| item.kind != InboxKind::Request) else {
        // A request, or a card without a task.
        if item.kind == InboxKind::Request {
            content = content.child(label(cards::title(item), CARD, text_1()).w_full().wrap());
            // Opened, the answers stay first: answering is still one click.
            content = content.child(cards::request_content(state, item, interactive));
            if open {
                content = content.child(cards::opened(state, item));
            }
        } else {
            content = content.child(label(item.comment.as_deref().unwrap_or("Eintrag"), CARD, text_1()).wrap());
        }
        return card.child(content).child(el().grow(1.0)).child(footer(item, None));
    };
    content = content.child(label(&task.title, CARD, text_1()).w_full().wrap());
    if item.kind == InboxKind::Draft && task.source_id.is_some() {
        content = content.child(label("aus einem Transkript", META, text_2()));
    }
    if open {
        content = content.child(cards::opened(state, item));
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
                            .on_press_tx({
                                let (id, shown) = (item.id.clone(), option.clone());
                                move |state: &mut State, tx| {
                                    let same = state.card().filter(|card| card.id == id)
                                        .and_then(|card| card.task.as_ref()?.options.as_ref()?.get(index).cloned());
                                    if same.as_ref() == Some(&shown) {
                                        state.inbox_action_for(Some(&id), InboxAction::Answer(index), tx);
                                    }
                                }
                            });
                    }
                    content = content.child(choice);
                }
            }
        }
        InboxKind::Suggestion => {
            content = content.child(super::panel::patch_view(item.patch.as_ref(), task));
        }
        _ if open => {}
        _ => {
            if let Some(body) = task.body.as_ref().or(task.preview.as_ref()).filter(|b| !b.trim().is_empty()) {
                content = content.child(label(body, LEDE, text_2()).w_full().wrap());
            }
        }
    }
    let _ = look;
    // A short card keeps its footer at the bottom.
    card.child(content).child(el().grow(1.0)).child(footer(item, Some(task)))
}

/// What is needed from you, and the task's reference.
fn footer(item: &InboxItem, task: Option<&crate::api::Task>) -> El {
    let mut footer = row().w_full().gap(8.0).center_y();
    if let Some(ask) = cards::ask_line(item) {
        footer = footer.child(label(ask, META_STRONG, text_2()).grow(1.0).min_w(0.0).truncate());
    } else {
        footer = footer.child(el().grow(1.0));
    }
    let reference = task.map(|t| t.reference()).or_else(|| {
        item.request.as_ref().and_then(|r| r.task).map(|num| format!("Z-{num}"))
    });
    if let Some(reference) = reference {
        footer = footer.child(label(reference, MONO, text_3()));
    }
    footer
}

/// Debug scenes only: the first card of a person, of one of your agents and of a colleague's
/// agent side by side, to compare how a sender reads at a glance.
fn gallery(state: &State, look: Look, head: El) -> El {
    let Some(data) = state.model.data.as_ref() else { return wrap(col().child(head)) };
    let mut picked: Vec<&InboxItem> = Vec::new();
    let all: Vec<&InboxItem> = state.model.inbox();
    for want in [0u8, 1, 2] {
        let found = all.iter().copied().find(|item| match (want, requests::sender(item, data)) {
            (0, Sender::Person(_)) => true,
            (1, Sender::MyAgent(_)) => item.kind == InboxKind::Request,
            (2, Sender::TheirAgent(..)) => true,
            _ => false,
        });
        picked.extend(found);
    }
    let mut cards = row().key("inbox-gallery").w_full().gap(18.0).px(16.0).items_start();
    for item in picked {
        cards = cards.child(col().w(400.0).shrink().child(card_face(state, item, false, look).w_full()));
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .child(head)
        .child(cards)
}

fn outgoing(state: &State, flight: &Flight) -> El {
    card_face(state, &flight.item, false, Look { vibrancy: false, blur: false, reduced: true })
        .pin(Some(16.0), Some(0.0), Some(16.0), None)
        .key(format!("flight-{}", flight.item.id))
        .live_offset(flight.offset.smooth(Spring::new(0.3, 0.0)))
}

/// One of the four round actions under the card. Accepting is chrome, dropping glows ember.
fn action(state: &State, item: &InboxItem, action: InboxAction, arrow: &str, look: Look) -> El {
    // On a request card → and ↓ are the request's own yes and no (`requests::choices`); an
    // answer that cannot be taken back is armed by a key or swipe and says so.
    let side = match (item.kind, &action) {
        (InboxKind::Request, InboxAction::Accept) => Some(Side::Right),
        (InboxKind::Request, InboxAction::Drop) => Some(Side::Down),
        _ => None,
    };
    let request_caption = side.and_then(|side| {
        let (choices, _) = state.request_choices(item);
        let index = choices.iter().position(|c| c.side == Some(side))?;
        let armed = state.inbox_ui.armed(&item.id, index, state.shell.clock);
        Some(if armed {
            format!("Nochmal {arrow}")
        } else if choices[index].recommended {
            "Empfohlen".to_string()
        } else {
            choices[index].label.clone()
        })
    });
    let caption: Option<String> = match side {
        Some(_) => request_caption,
        None => inbox_label(item, &action).map(str::to_string),
    };
    let enabled = caption.is_some();
    let caption = caption.unwrap_or_else(|| match action {
        InboxAction::Accept => "Annehmen",
        InboxAction::Later => "Später",
        InboxAction::Pass(_) => "Weitergeben",
        _ => "Zurückgeben",
    }.to_string());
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
        .child(label(caption.clone(), META_STRONG, if enabled { text_1() } else { text_3() }).max_w(96.0).truncate())
        .child(keycap(arrow));
    if enabled {
        button = button
            .role("button")
            .label(caption)
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 4.0, strom().alpha(0.7))
            .on_press_tx({
                let (id, step) = (item.id.clone(), state.inbox_ui.step(item));
                move |state: &mut State, tx| {
                    // Only on the card and question it was drawn for. A click is deliberate:
                    // it answers at once, without arming.
                    if !state.on_step(&id, step) {
                        return;
                    }
                    if let Some(side) = side {
                        state.request_side(side, false, tx);
                    } else {
                        state.inbox_action_for(Some(&id), action.clone(), tx);
                    }
                }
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
            // The card and question the drag began on: a release after either changed does nothing.
            state.drag_face = state.card().map(|card| (card.id.clone(), state.inbox_ui.step(card)));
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
            let face = state.drag_face.take();
            if !face.is_some_and(|(id, step)| state.on_step(&id, step)) {
                state.drag.set([0.0, 0.0]);
                return;
            }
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
            // A press without travel opens the card in place (or closes it).
            if !drag.cancelled() && delta[0].abs() < 4.0 && delta[1].abs() < 4.0 {
                state.drag.set([0.0, 0.0]);
                state.toggle_card(tx);
                return;
            }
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
