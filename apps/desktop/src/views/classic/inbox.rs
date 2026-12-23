//! Classic's Inbox: a page of its own, one card at a time in the middle, its options under it.
//! What a card means, its options, order and keys are the shared ones (`crate::card`,
//! `crate::inbox_ui`), and so is what stands on it (`inbox_cards`).

use super::*;
use super::super::inbox::{Room, card_caption, context_items, correcting, drag_card, options_inside, undo};
use super::super::inbox_cards as cards;
use crate::{
    Flight,
    api::{InboxItem, InboxKind},
    card::{CardOption, Dir, Tone},
    i18n::messages as m,
    requests::{self, Sender},
};
use rune::{Spring, SpringPair};

/// A card is as tall as everything on it (title, text, options, footer), from a short
/// assignment up to four answer options, and never taller than the window leaves room for.
/// Only what still does not fit scrolls inside it.
const CARD_MIN: f32 = 200.0;
const CARD_MAX: f32 = 468.0;
/// An opened card makes room for its whole text, still inside the window.
const CARD_OPEN: f32 = 640.0;
const WIDTH: f32 = 560.0;

pub fn view(state: &State, look: Look) -> El {
    let cards = state.model.inbox();
    // The server's count (`waitingCards`): every blocker card, the time weeks included.
    let waiting = state.model.waiting();
    let lede = match waiting {
        0 => m::inbox_nothing().to_string(),
        n => m::inbox_waiting(n as i64),
    };
    let head = header(m::inbox_title(), Some(lede), None);
    if state.inbox_ui.gallery {
        return gallery(state, look, head);
    }
    // An agent waits on a card behind the pile: one quiet line beside the tabs (it takes no
    // height from the card), F or a click brings it forward.
    let mut switch = cards::switch(state);
    if let Some(waiting) = state.model.waiting_behind().filter(|_| !state.inbox_ui.notiert && state.inbox_ui.linked.is_none()) {
        let id = waiting.id.clone();
        let who = waiting.request.as_ref().map(|r| r.who()).or(waiting.from.as_deref())
            .map_or(m::inbox_waiting_an_agent().to_string(), |who| format!("@{who}"));
        switch = switch.child(
            row().key("inbox-waiting").role("button").label(m::inbox_waiting_forward()).focusable(true).press_on_return()
                .grow(1.0).min_w(0.0).h(32.0).px(10.0).gap(10.0).center_y().radius(999.0)
                .hover_fill(fill_2())
                .child(el().size(6.0, 6.0).radius(3.0).fill(glut()))
                .child(label(m::inbox_waiting_line(&cards::title(waiting), &who), META_STRONG, text_2()).grow(1.0).min_w(0.0).truncate())
                .child(keycap("F"))
                .child(label(m::inbox_waiting_forward(), META_STRONG, text_2()))
                .on_press_tx(move |state: &mut State, _| { state.bring_card(&id); }),
        );
    }
    let column = col()
        .key("inbox")
        .w_full()
        .max_w(WIDTH + 32.0)
        .grow(1.0)
        .min_h(0.0)
        .child(head)
        .child(switch);
    if state.inbox_ui.notiert {
        return wrap(look, column.child(cards::records(state, look)));
    }
    if state.inbox_ui.linked.is_some() {
        return wrap(look, column.child(col().key("inbox-linked-scroll").w_full().grow(1.0).min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(16.0).children(cards::linked(state))));
    }
    let mut body: Vec<_> = cards::receipt(state).into_iter().collect();
    body.extend(time::inbox_time(state));
    let Some(item) = cards.first().copied() else {
        let mut empty = super::super::empty(m::web_inbox_all_done(), "inbox-empty");
        if let Some(flight) = &state.flight {
            empty = col()
                .w_full()
                .child(col().w_full().h(CARD_MIN).px(16.0).child(outgoing(state, flight)))
                .child(empty);
        }
        if state.undo.is_some() {
            empty = empty.child(row().w_full().justify_center().child(undo()));
        }
        body.push(empty);
        return wrap(look, column.children(body));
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
    let mut card = card_face(state, item, true, room(look), Some(look.height - look.shelf))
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
    stack = stack.child(context::with_menu(
        card.focusable(true).role("group").label(m::desktop_inbox_card_label()),
        move |state| context_items(state, &id),
    ));
    if let Some(flight) = &state.flight {
        stack = stack.child(outgoing(state, flight));
    }
    // Keyed by the card and its question: a press that began on one card's option, or on one
    // step of a clarification, never lands on the next.
    let options = state.card_options(item);
    body.push(stack);
    if !options_inside(state, item) {
        body.push(option_bar(state, item, &options));
    }
    let on_buttons = !options_inside(state, item);
    body.push(hints(state, item, &options, cards.len(), on_buttons));
    wrap(look, column.children(body))
}

/// The card's options under it, numbered as 1 to 4 choose them, with the arrow of the one a
/// swipe in that direction takes.
fn option_bar(state: &State, item: &InboxItem, options: &[CardOption]) -> El {
    let mut bar = row()
        .key(format!("inbox-options-{}-{}", item.id, state.inbox_ui.step(item)))
        .w_full()
        .pt(18.0)
        .px(16.0)
        .gap(10.0)
        .justify_center()
        .flex_wrap();
    for (index, option) in options.iter().enumerate() {
        bar = bar.child(option_button(state, item, index, option));
    }
    bar
}

fn arrow(dir: Dir) -> &'static str {
    match dir {
        Dir::Right => "→",
        Dir::Left => "←",
    }
}

/// One option as a button: its number, its label (or "Nochmal →" while armed), its hint and
/// its arrow. A click does it at once, as on the web.
fn option_button(state: &State, item: &InboxItem, index: usize, option: &CardOption) -> El {
    let armed = state.inbox_ui.armed(&item.id, index, state.shell.clock);
    let (fill, border, color) = match option.tone {
        Tone::Primary => (strom().alpha(0.22), strom().alpha(0.7), text_1()),
        Tone::Danger => (fill_1(), line_strong(), glut_ink()),
        Tone::Plain => (fill_1(), line_strong(), text_1()),
    };
    let caption = match option.swipe.filter(|_| armed) {
        Some(dir) => m::desktop_inbox_again_arrow(arrow(dir)),
        None => option.label.clone(),
    };
    let number = option.shortcut_number(item, index);
    let mut button = row()
        .key(format!("inbox-option-{number}"))
        .h(44.0)
        .px(14.0)
        .gap(9.0)
        .center_y()
        .radius(999.0)
        .fill(fill)
        .border(if armed { 1.6 } else { 1.0 }, if armed { strom() } else { border })
        .child(keycap(&number.to_string()))
        .child(label(caption, STRONG, color).max_w(220.0).truncate());
    if let Some(hint) = option.hint.as_deref().filter(|_| !armed) {
        // The hint sits on a tinted button, so it takes the secondary ink (≥ 5.2:1 there).
        button = button.child(label(hint, META, text_2()).max_w(300.0).truncate());
    }
    if let Some(dir) = option.swipe {
        button = button.child(keycap(arrow(dir)));
    }
    let (id, step, shown) = (item.id.clone(), state.inbox_ui.step(item), option.label.clone());
    button
        .role("button")
        .label(option.label.clone())
        .focusable(true)
        .press_on_return()
        .press_scale(0.97)
        .hover_fill(fill_2())
        .focus_ring(2.0, 3.0, strom().alpha(0.7))
        .disabled(state.pending.is_some())
        .on_press_tx(move |state: &mut State, tx| {
            state.option_press(&id, step, index, &shown, tx);
        })
}

/// The keys of the pile, as the web lists them under its card.
/// Keys the option buttons already carry (their numbers and arrows) are not repeated here.
fn hints(state: &State, item: &InboxItem, options: &[CardOption], cards: usize, on_buttons: bool) -> El {
    let mut hints = row().w_full().pt(16.0).gap(14.0).justify_center().flex_wrap();
    if options.len() > 1 && !on_buttons {
        hints = hints.child(shortcut(&format!("1 – {}", options.len()), m::desktop_inbox_option_hint()));
    }
    if let Some(right) = options.iter().find(|o| o.swipe == Some(Dir::Right)).filter(|_| !on_buttons) {
        hints = hints.child(shortcut(&crate::keys::hint_at("inbox.decide", 0), &right.label));
    }
    match options.iter().find(|o| o.swipe == Some(Dir::Left)) {
        Some(left) if !on_buttons => hints = hints.child(shortcut(&crate::keys::hint_at("inbox.decide", 1), &left.label)),
        Some(_) => {}
        None if cards > 1 => hints = hints.child(shortcut(&crate::keys::hint_at("inbox.decide", 1), m::desktop_inbox_to_back())),
        None => {}
    }
    if cards > 1 {
        hints = hints.child(shortcut(&format!("{} {}", crate::keys::hint_at("inbox.move", 0), crate::keys::hint_at("inbox.move", 2)), m::desktop_inbox_next_card()));
    }
    let open = state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let recommended = item.kind == InboxKind::Request && state.request_choices(item).0.iter().any(|c| c.recommended);
    hints = hints.child(shortcut(&crate::keys::hint_at("inbox.card", 0), if recommended { m::web_inbox_recommended() } else if open { m::common_close() } else { m::web_inbox_details() }));
    if recommended {
        hints = hints.child(shortcut(&crate::keys::hint_at("inbox.card", 1), if open { m::common_close() } else { m::web_inbox_details() }));
    }
    if let Some(field) = state.request_choices(item).1.first().filter(|_| item.kind == InboxKind::Request) {
        hints = hints.child(shortcut(&crate::keys::hint_at("inbox.card", 2), if *field == requests::Field::Reply { m::desktop_requests_reply() } else { field.caption() }));
    }
    if !item.is_burst() && (item.task.is_some() || item.request.as_ref().and_then(|r| r.task).is_some()) {
        hints = hints.child(shortcut(&crate::keys::hint_at("inbox.card", 3), m::web_inbox_open()));
    }
    hints = hints.children(snooze::trigger(state, item, true));
    if state.undo.is_some() {
        hints = hints.child(undo());
    }
    hints
}

fn wrap(look: Look, column: El) -> El {
    pages::page(look, "inbox-page", WIDTH + 32.0, column)
}

/// What a window keeps from the card's scrolling content at the card's tallest: the header and
/// tabs above the stack, the option bar and key hints below it, the card's padding, sender line
/// and footer. Measured at 427 points; a little more keeps the estimate on the safe side.
const CHROME: f32 = 440.0;

/// How much of a card's content the person sees at once, when the card is as tall as the window
/// allows, and how wide its text is.
pub fn room(look: Look) -> Room {
    let text = WIDTH.min(look.width - 88.0).max(320.0) - 44.0;
    Room { height: (look.height - look.shelf - CHROME).max(0.0), line_width: text, text_width: text }
}

fn card_face(state: &State, item: &InboxItem, interactive: bool, room: Room, window: Option<f32>) -> El {
    let data = state.model.data.as_ref();
    let open = interactive && state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let correcting = correcting(item, open);
    let tallest = match (window, correcting) {
        (Some(height), true) => height,
        _ if open => CARD_OPEN,
        _ => CARD_MAX,
    };
    let mut card = theme::sheet(
        col()
            .min_h(CARD_MIN)
            .max_h(tallest)
            .radius(26.0)
            .padding(22.0)
            .gap(14.0),
        false,
    );
    if item.kind == InboxKind::Draft {
        card = card.border(1.2, contrast().alpha(0.3)).border_dash(5.0, 5.0);
    }
    if matches!(item.kind, InboxKind::Expiry | InboxKind::ExperimentDue) {
        card = card.border(1.0, glut().alpha(0.5));
    }
    let caption = card_caption(item);
    card = card.child(sender_head(state, item, caption));
    // Sized by its content (no grow: that would zero its flex basis), shrinking only when the
    // card reaches its maximum or the window's height.
    let mut content = col()
        .key(format!("card-content-{}", item.id))
        .w_full()
        .min_h(0.0)
        .shrink()
        .gap(12.0)
        .scroll(ScrollSpec { stick_bottom: false });
    if !correcting {
        content = content.scroll_edge_fade(24.0);
    }
    // One line on the face; the opened card has it in full. A card with a correction to read
    // gives that line's room to the correction.
    if let Some(why) = cards::why_line(item, data).filter(|_| !open && !correcting) {
        content = content.child(label(why, META, text_2()).w_full().truncate());
    }
    content = content.child(label(cards::title(item), theme::classic::CARD, text_1()).key(format!("card-title-{}", item.id)).w_full().wrap());
    content = content.child(cards::body(state, item, interactive, open, window.map(|_| room)));
    // A question's answers and the free ones stand in the card, under what is asked.
    if options_inside(state, item) {
        content = content.children(cards::answers(state, item, interactive, true));
    }
    content = content.children(cards::fields(state, item, interactive));
    // A short card keeps its footer at the bottom.
    card.child(content).child(el().grow(1.0)).child(footer(state, item))
}

/// What is needed from you, and the task's reference.
fn footer(state: &State, item: &InboxItem) -> El {
    let mut footer = row().w_full().gap(8.0).center_y();
    if let Some(ask) = cards::ask_line(state, item) {
        footer = footer.child(label(ask, META_STRONG, text_2()).grow(1.0).min_w(0.0).wrap());
    } else {
        footer = footer.child(el().grow(1.0));
    }
    let reference = if item.is_burst() {
        None
    } else {
        item.task.as_ref().map(|t| t.reference())
            .or_else(|| item.idea.as_ref().map(|idea| format!("I-{}", idea.num)))
            .or_else(|| item.request.as_ref().and_then(|r| r.task).map(|num| format!("Z-{num}")))
    };
    if let Some(reference) = reference {
        footer = footer.child(label(reference, MONO, text_3()));
    }
    footer
}

/// Debug scenes only: the first card of a person, of one of your agents and of a colleague's
/// agent side by side, to compare how a sender reads at a glance.
fn gallery(state: &State, look: Look, head: El) -> El {
    let Some(data) = state.model.data.as_ref() else { return wrap(look, col().child(head)) };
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
        cards = cards.child(col().w(400.0).shrink().child(card_face(state, item, false, room(look), None).w_full()));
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
    card_face(state, &flight.item, false, Room { height: 0.0, line_width: WIDTH, text_width: WIDTH }, None)
        .pin(Some(16.0), Some(0.0), Some(16.0), None)
        .key(format!("flight-{}", flight.item.id))
        .live_offset(flight.offset.smooth(Spring::new(0.3, 0.0)))
}

/// Who sent the card, at a glance: a person's face and name; an agent's robot, its handle in
/// mono and whose it is (a colleague's agent carries its owner's face); the project and age.
pub fn sender_head(state: &State, item: &InboxItem, eyebrow: &str) -> El {
    let data = state.model.data.as_ref();
    let sender = data.map_or(Sender::System, |d| requests::sender(item, d));
    let handle = match &sender {
        Sender::MyAgent(h) | Sender::TheirAgent(h, _) => Some(h.as_str()),
        Sender::Person(_) => item.from.as_deref(),
        Sender::System => None,
    };
    let actor = data.and_then(|d| d.actor(None, handle));
    let mut face = el().child(avatar(actor, 40.0));
    if let Sender::TheirAgent(..) = &sender {
        let owner = data.and_then(|d| d.actor(actor.and_then(|a| a.owner_id.as_deref()), None));
        face = face.child(
            el().pin(None, None, Some(-5.0), Some(-5.0))
                .radius(999.0)
                .border(2.0, sheet_fill())
                .child(avatar(owner, 20.0)),
        );
    }
    if sender == Sender::System {
        face = el().size(40.0, 40.0).radius(20.0).center().fill(fill_1()).border(1.0, line())
            .child(icon(&icons::CLOCK, 18.0, text_2()));
    }
    let name = label(
        sender.name(),
        if sender.agent() { TextStyle::new(14.0, 500.0).lh(18.0).mono() } else { STRONG },
        text_1(),
    )
    .truncate();
    // A hand-over names who gives and who gets.
    let to = item.request.as_ref().filter(|r| r.handoff.is_some() && !r.taken_over()).and_then(|r| r.to.as_deref());
    let name = row().w_full().min_w(0.0).gap(6.0).center_y().child(name.min_w(0.0).shrink())
        .children(to.map(|to| label(m::desks_hands_short(to), TextStyle::new(14.0, 500.0).lh(18.0).mono(), text_1()).truncate().min_w(0.0).shrink()));
    let mut sub = row().gap(6.0).center_y().min_w(0.0);
    if let Some(relation) = sender.relation() {
        sub = sub.child(label(relation, META, text_2()).truncate());
    }
    if let Some(agent) = &item.assignment_agent {
        let via = m::task_handover_via_agent(agent);
        sub = sub.child(label(&via, META, text_2()).truncate());
    }
    let project = item
        .task
        .as_ref()
        .and_then(|task| data.and_then(|d| d.project(task)))
        .or_else(|| {
            let num = item.request.as_ref()?.task?;
            let task = data?.tasks.iter().find(|t| t.num == num)?;
            data?.project(task)
        });
    if let Some(project) = project {
        if sender.relation().is_some() || item.assignment_agent.is_some() {
            sub = sub.child(label("·", META, text_3()));
        }
        sub = sub
            .child(bead(project_hue(data, project), 7.0))
            .child(label(&project.name, META, text_2()).min_w(48.0).truncate());
    }
    let mut side = col().gap(3.0).items_end().child(super::super::lists::capsule(eyebrow, text_1()));
    if let Some(age) = ago(item.created_at.as_deref()) {
        side = side.child(label(age, META, text_3()));
    }
    row()
        .key("card-sender")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(face)
        .child(col().grow(1.0).min_w(0.0).gap(1.0).child(name).child(sub))
        .child(side)
}
