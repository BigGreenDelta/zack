//! The pile: the cards that wait for you, the top one in full, beside the list and in the team
//! room. What a card means, its options, order and keys are `crate::card` and
//! `crate::inbox_ui`; this is how it looks.

use super::*;
use super::inbox_cards as cards;
use crate::{
    CARD_WAKE, Flight,
    api::{InboxItem, InboxKind},
    card::{CardOption, Dir, Tone},
    i18n::messages as m,
    requests::{self, Sender},
    state::eyebrow,
};
use rune::{Drag, Live, Phase, ScrollSpec, Spring, SpringPair, TextStyle};

const DURATION: f64 = 0.42;
const THRESHOLD: f32 = 96.0;
/// What the cards behind the top one show of themselves under it.
const PEEK: f32 = 16.0;
const RADIUS: f32 = 26.0;
/// A card's own text begins this far inside it.
const PAD: f32 = 22.0;

/// Where a card is drawn: it takes the pile's whole height, or only what it needs in the room.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Pile,
    Room,
    /// Leaving, or beside others in a debug scene: nothing on it answers.
    Still,
}

/// The pile beside the list.
pub fn pile(state: &State, look: Look) -> El {
    if state.inbox_ui.gallery {
        return gallery(state, look);
    }
    let frame = |content: El| super::desks::card_pane(look, content);
    if state.inbox_ui.notiert {
        return frame(col().key("inbox-notiert").w_full().h_full().pt(16.0)
            .child(cards::switch(state))
            .child(cards::records(state, look)));
    }
    if state.inbox_ui.linked.is_some() {
        return frame(col().key("inbox-linked-scroll").w_full().h_full().py(16.0)
            .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(16.0).children(cards::linked(state)));
    }
    let mut column = col().key("inbox").w_full().h_full().min_h(0.0);
    // What stands above the card takes from its height; the card's gate counts it (`Room`).
    let mut above = 0.0;
    if let Some(line) = waiting_line(state, look) {
        column = column.child(line);
        above += 48.0;
    }
    if let Some(receipt) = cards::receipt(state) {
        column = column.child(receipt.mb(8.0));
        above += 76.0;
    }
    let time = super::time::inbox_time(state);
    let timed = time.is_some();
    if let Some(time) = time {
        // The card under it keeps the height its answers need; the hours scroll.
        let most = (look.height - 625.0).clamp(150.0, look.height * 0.42);
        column = column.child(el().w_full().max_h(most).shrink().min_h(0.0).pb(8.0).child(theme::pane(
            col().w_full().max_h(most), Glass::Card, RADIUS, look.blur,
            [col().w_full().max_h(most - 8.0).clip_rounded(RADIUS).scroll(ScrollSpec { stick_bottom: false }).child(time)],
        )));
        above += most;
    }
    let cards = state.model.inbox();
    let Some(item) = cards.first().copied() else {
        let mut stack = col().key("inbox-stack").w_full().grow(1.0).min_h(0.0).child(super::desks::card_pane(look, nobody_waits(state, timed)));
        if let Some(flight) = &state.flight {
            stack = stack.child(outgoing(state, flight));
        }
        return column.child(stack);
    };
    let mut stack = col().key("inbox-stack").w_full().grow(1.0).min_h(0.0).pb(PEEK);
    // The next cards show their lower edge under the top one, each a little narrower.
    for (depth, inset, foot) in [(2usize, 26.0, 0.0), (1, 13.0, 8.0)] {
        if cards.len() > depth {
            let (body, amount) = Glass::Card.body();
            stack = stack.child(
                el().pin(Some(inset), None, Some(inset), Some(foot)).h(56.0).radius(RADIUS)
                    .fill(body.alpha(amount * if depth == 1 { 0.75 } else { 0.5 }))
                    .border(1.0, Color::WHITE.alpha(theme::pick(0.1, 0.6)))
                    .shadow(3.0, 10.0, shade(0.2))
                    .inert(),
            );
        }
    }
    let room = Room::of((look.work, look.height - above));
    let mut card = card_face(state, item, Place::Pile, look, room)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .key(format!("card-{}", item.id))
        .live_offset(state.drag.smooth(Spring::new(0.24, 0.0)))
        .on_drag(move |state: &mut State, drag, tx| drag_card(state, drag, tx, look.reduced));
    if !look.reduced {
        card = card.transition(
            Transition::offset(0.0, 14.0)
                .combined(Transition::scale(0.97))
                .springs(SpringPair::new(Spring::new(0.34, 0.18), Spring::NONE)),
        );
    }
    stack = stack.child(with_card_menu(card, item));
    if let Some(flight) = &state.flight {
        stack = stack.child(outgoing(state, flight));
    }
    column.child(stack)
}

/// The first card in the team room, no taller than `most`.
pub fn room_card(state: &State, look: Look, width: f32, most: f32) -> El {
    let Some(item) = state.card() else {
        return theme::pane(
            col().key("room-card").w_full(), Glass::Card, 24.0, look.blur,
            [col().w_full().padding(20.0).gap(4.0)
                .child(label(m::desks_room_empty(), PANEL, text_1()).wrap())
                .child(label(m::desks_room_empty_hint(), BODY, text_2()).wrap())
                .children(state.undo.is_some().then(|| row().pt(6.0).child(undo())))],
        );
    };
    let room = Room { height: (most - 250.0).max(0.0), line_width: width - 2.0 * PAD, text_width: width - 2.0 * PAD };
    let mut card = card_face(state, item, Place::Room, look, room).w_full().max_h(most).key(format!("card-{}", item.id));
    if !look.reduced {
        card = card.transition(Transition::offset(0.0, 10.0).springs(SpringPair::new(Spring::new(0.34, 0.1), Spring::NONE)));
    }
    el().w_full().child(with_card_menu(card, item))
}

fn with_card_menu(card: El, item: &InboxItem) -> El {
    let id = item.id.clone();
    super::context::with_menu(
        card.focusable(true).focus_ring(2.0, 2.0, strom().alpha(0.7)).role("group").label(m::desktop_inbox_card_label()),
        move |state| context_items(state, &id),
    )
}

/// An agent waits on a card behind the pile: one quiet line above it, F or a click brings it
/// forward.
fn waiting_line(state: &State, look: Look) -> Option<El> {
    let waiting = state.model.waiting_behind()?;
    let id = waiting.id.clone();
    let who = waiting.request.as_ref().map(|r| r.who()).or(waiting.from.as_deref())
        .map_or(m::inbox_waiting_an_agent().to_string(), |who| format!("@{who}"));
    let line = row().key("inbox-waiting").role("button").label(m::inbox_waiting_forward()).focusable(true).press_on_return()
        .w_full().h(40.0).px(16.0).gap(10.0).center_y().radius(20.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 0.0, strom().alpha(0.7))
        .child(el().size(6.0, 6.0).radius(3.0).fill(glut()))
        .child(label(m::inbox_waiting_line(&cards::title(waiting), &who), META_STRONG, text_1()).grow(1.0).min_w(0.0).truncate())
        .child(keycap("F"))
        .on_press_tx(move |state: &mut State, _| { state.bring_card(&id); });
    Some(el().w_full().pb(8.0).child(theme::pane(el().w_full(), Glass::Card, 20.0, look.blur, [line])))
}

/// Nobody waits: said once, calmly, with the ways to what is not waiting.
fn nobody_waits(state: &State, timed: bool) -> El {
    let mut empty = col().key("inbox-empty").w_full().h_full().px(PAD).justify_center().gap(6.0);
    if !timed {
        empty = empty
            .child(label(m::desks_room_empty(), TextStyle::new(27.0, 650.0).lh(33.0).tracking(-0.65), text_1()).wrap())
            .child(label(m::web_inbox_all_done(), BODY, text_2()).wrap());
    }
    let mut ways = row().pt(10.0).gap(8.0).center_y().flex_wrap().children(cards::to_records(state));
    if state.undo.is_some() {
        ways = ways.child(undo());
    }
    empty.child(ways)
}

/// Whether the card shows its options as answers (a question's), with the keys `answer-1` on.
pub(super) fn options_inside(state: &State, item: &InboxItem) -> bool {
    if item.kind == InboxKind::Request {
        let (choices, _) = state.request_choices(item);
        return choices.len() > 1
            && item.request.as_ref().is_some_and(|r| {
                matches!(r.form(), requests::Form::Ask | requests::Form::Clarify | requests::Form::Prompt)
                    && r.key_review().is_none()
            });
    }
    question(item)
}

/// A task card that asks one of its options.
fn question(item: &InboxItem) -> bool {
    matches!(item.kind, InboxKind::Answer | InboxKind::Assigned)
        && item.task.as_ref().is_some_and(|t| t.answer.is_none() && t.options.as_ref().is_some_and(|o| !o.is_empty()))
}

/// The card's keys: the recommended one across the whole card in chrome, the others in brushed
/// metal, two in a row where their words are short.
fn option_bar(state: &State, item: &InboxItem, options: &[CardOption], width: f32, numbers: bool) -> El {
    let mut bar = col()
        .key(format!("inbox-options-{}-{}", item.id, state.inbox_ui.step(item)))
        .w_full()
        .gap(10.0);
    let (first, rest): (Vec<_>, Vec<_>) = options.iter().enumerate().partition(|(_, option)| option.tone == Tone::Primary);
    for (index, option) in first {
        bar = bar.child(option_button(state, item, index, option, width, numbers));
    }
    // Half a narrow card has no room for more than the word.
    let short = rest.iter().all(|(_, option)| option.label.chars().count() <= 22 && (width >= 330.0 || !(option.arm && option.hint.is_some())));
    if short && rest.len() > 1 {
        for pair in rest.chunks(2) {
            let mut line = row().w_full().gap(9.0);
            for (index, option) in pair {
                line = line.child(option_button(state, item, *index, option, (width - 9.0) / 2.0, numbers).grow(1.0).w(0.0).min_w(0.0));
            }
            bar = bar.child(line);
        }
    } else {
        for (index, option) in rest {
            bar = bar.child(option_button(state, item, index, option, width, numbers));
        }
    }
    bar
}

fn arrow(dir: Dir) -> &'static str {
    match dir {
        Dir::Right => "→",
        Dir::Left => "←",
    }
}

/// What a metal key says.
pub(super) struct Key<'a> {
    pub number: Option<usize>,
    pub caption: &'a str,
    pub hint: Option<&'a str>,
    pub arrow: Option<Dir>,
    pub chrome: bool,
    pub danger: bool,
    pub armed: bool,
}

/// One metal key: its number, its words, and what it does in small under them.
pub(super) fn metal_key(state: &State, id: &str, width: f32, key: Key) -> El {
    if theme::is_classic() {
        return answer_row(id, key);
    }
    let tall = key.chrome || key.hint.is_some();
    let height = if key.chrome { 60.0 } else if tall { 52.0 } else { 44.0 };
    let ink = if key.chrome { on_chrome() } else if key.danger { glut_ink() } else { text_1() };
    let quiet = if key.chrome { on_chrome().alpha(0.82) } else { text_2() };
    let radius = 15.0;
    let words = col().grow(1.0).min_w(0.0)
        .child(label(key.caption, if key.chrome { TextStyle::new(17.5, 600.0).lh(22.0).tracking(-0.2) } else { TextStyle::new(15.0, 550.0).lh(19.5) }, ink).wrap().w_full())
        .children(key.hint.map(|hint| label(hint, META, quiet).w_full().wrap().max_lines(2)));
    let face = row()
        .key(id)
        .w_full()
        .min_h(height)
        .px(14.0)
        .py(6.0)
        .gap(12.0)
        .center_y()
        .radius(radius)
        .children(theme::key_face(state.art.as_ref(), [width, height], radius, key.chrome))
        .children(key.number.map(|number| label(number.to_string(), TextStyle::new(15.0, 650.0).lh(20.0), if key.chrome { ink } else { quiet }).min_w(12.0)))
        .child(words)
        .children(key.arrow.map(|dir| label(arrow(dir), META_STRONG, quiet)));
    if key.armed { face.child(layer().radius(radius).border(2.0, if key.chrome { on_chrome() } else { strom() }).inert()) } else { face }
}

/// The same in Classic: a flat row with its number on a keycap, the main one in the accent.
fn answer_row(id: &str, key: Key) -> El {
    let ink = if key.danger { glut_ink() } else { text_1() };
    row()
        .key(id)
        .w_full()
        .min_h(44.0)
        .px(14.0)
        .py(6.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(if key.chrome { strom().alpha(0.2) } else { contrast().alpha(0.05) })
        .border(if key.armed { 1.6 } else { 1.0 }, if key.armed { strom() } else if key.chrome { strom().alpha(0.65) } else { line_strong() })
        .children(key.number.map(|number| keycap(&number.to_string())))
        .child(col().grow(1.0).min_w(0.0)
            .child(label(key.caption, if key.chrome { STRONG } else { BODY }, ink).wrap().w_full())
            .children(key.hint.map(|hint| label(hint, META, text_2()).w_full().wrap().max_lines(2))))
        .children(key.arrow.map(|dir| keycap(arrow(dir))))
}

/// What pressing a metal key feels like, wherever it is.
pub(super) fn pressable(key: El, spoken: &str) -> El {
    key.role("button")
        .label(spoken)
        .focusable(true)
        .press_on_return()
        .press_scale(0.98)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 3.0, strom().alpha(0.7))
}

/// One option as a key: its number, its label (or "Nochmal →" while armed), its hint and
/// its arrow. Beside the main answer only what cannot be taken back spells out what it does; the
/// others say it on hover. A click does it at once, as on the web.
fn option_button(state: &State, item: &InboxItem, index: usize, option: &CardOption, width: f32, numbers: bool) -> El {
    let armed = state.inbox_ui.armed(&item.id, index, state.shell.clock);
    let caption = match option.swipe.filter(|_| armed) {
        Some(dir) => m::desktop_inbox_again_arrow(arrow(dir)),
        None => option.label.clone(),
    };
    let number = option.shortcut_number(item, index);
    let chrome = option.tone == Tone::Primary;
    let told = chrome || option.arm;
    let button = metal_key(state, &format!("inbox-option-{number}"), width, Key {
        number: numbers.then_some(number),
        caption: &caption,
        hint: option.hint.as_deref().filter(|_| !armed && told),
        arrow: option.swipe.filter(|_| numbers),
        chrome,
        danger: option.tone == Tone::Danger,
        armed,
    });
    let (id, step, shown) = (item.id.clone(), state.inbox_ui.step(item), option.label.clone());
    let button = pressable(button, &option.label)
        .disabled(state.pending.is_some())
        .on_press_tx(move |state: &mut State, tx| {
            state.option_press(&id, step, index, &shown, tx);
        });
    match option.hint.as_deref().filter(|_| !told) {
        Some(hint) => button.help(hint),
        None => button,
    }
}

/// The card's foot: what else its keys do. The numbers and arrows stand on the options.
fn hints(state: &State, item: &InboxItem, options: &[CardOption], cards: usize, keys: bool, room: bool, width: f32) -> El {
    let mut hints = row().w_full().gap(12.0).center_y().flex_wrap();
    let front = keys && state.pile_focused();
    // A narrow card keeps its foot on one line, the text needs the height: "?" names every key.
    let told = room || width >= 400.0;
    let keys = keys && width >= if state.undo.is_some() { 430.0 } else { 330.0 };
    let front = front && keys;
    if !told {
    } else if front && cards > 1 && !room {
        hints = hints.child(shortcut(&format!("{} {}", crate::keys::hint_at("inbox.move", 0), crate::keys::hint_at("inbox.move", 2)), m::desktop_inbox_next_card()));
    } else if keys && cards > 1 && !options.iter().any(|o| o.swipe == Some(Dir::Left)) {
        hints = hints.child(shortcut(&crate::keys::hint_at("inbox.decide", 1), m::desktop_inbox_to_back()));
    }
    let open = state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let details = if open { m::common_close() } else { m::web_inbox_details() };
    let id = item.id.clone();
    // Beside the list Enter and D are the list's; a click unfolds the card everywhere.
    let mut more = link(&format!("card-details-{}", item.id), details, front.then(|| crate::keys::hint_at("inbox.card", 1)));
    more = more.expanded(open).on_press_tx(move |state: &mut State, tx| if state.on_card(&id) { state.toggle_card(tx); });
    hints = hints.child(more);
    if !item.is_burst() && (item.task.is_some() || item.request.as_ref().and_then(|r| r.task).is_some()) {
        hints = hints.child(
            link("card-open-task", m::web_inbox_open(), keys.then(|| crate::keys::hint_at("inbox.card", 3)))
                .on_press_tx(|state: &mut State, tx| { state.open_card_task(tx); }),
        );
    }
    hints = hints.children(super::snooze::trigger(state, item, keys));
    if state.undo.is_some() {
        hints = hints.child(undo());
    }
    if room { hints } else { hints.child(el().grow(1.0)).children(cards::to_records(state)) }
}

/// A quiet word on a card's foot that can be pressed, with its key.
pub(super) fn link(key: &str, caption: &str, hint: Option<String>) -> El {
    row()
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .h(28.0)
        .px(6.0)
        .mx(-6.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 0.0, strom().alpha(0.7))
        .children(hint.map(|hint| keycap(&hint)))
        .child(label(caption, META, text_2()))
}

pub(super) fn context_items(state: &State, id: &str) -> Vec<super::context::Item> {
    use super::context::{Item, references};
    let Some(item) = state.card().filter(|item| item.id == id) else {
        return vec![];
    };
    let mut items = Vec::new();
    if let Some(task) = &item.task {
        let num = task.num;
        items.push(Item::new(m::desktop_task_detail_open_task(), move |s, tx| s.open_task(num, tx)));
    }
    // The card's own options, each checked against the card and label it was drawn for.
    let mut danger = Vec::new();
    if state.pending.is_none() {
        let step = state.inbox_ui.step(item);
        for (index, option) in state.card_options(item).into_iter().enumerate() {
            let (id, shown) = (id.to_owned(), option.label.clone());
            let entry = Item::new(option.label.clone(), move |s, tx| {
                s.option_press(&id, step, index, &shown, tx);
            });
            if option.tone == Tone::Danger {
                danger.push(entry.danger());
            } else {
                items.push(entry);
            }
        }
    }
    let path = item
        .task
        .as_ref()
        .map_or_else(|| "/inbox".into(), |task| format!("/inbox?t={}", task.num));
    items.extend(references(id.to_owned(), path));
    items.extend(danger);
    items
}

/// What a window keeps from the card's scrolling content: the bar and the desks, the cards
/// peeking out, the card's padding, sender line, options and footer. A little more than measured,
/// so the estimate stays on the safe side.
const CHROME: f32 = 500.0;

/// How much of a card's content the person sees at once and how wide a digest line's text is.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub height: f32,
    pub line_width: f32,
    /// The width of the card's own text, inside its padding.
    pub text_width: f32,
}

impl Room {
    pub fn of(window: (f32, f32)) -> Self {
        let text = frame::pile_width(window.0) - 2.0 * PAD;
        Self { height: (window.1 - CHROME).max(0.0), line_width: text, text_width: text }
    }
}

/// What kind of card this is, in a word or two.
pub(super) fn card_caption(item: &InboxItem) -> &'static str {
    if item.blocker_names_you() {
        m::web_inbox_eyebrow_blocker()
    } else if item.is_burst() && !item.is_assignments() {
        m::web_inbox_drafts_eyebrow()
    } else if item.kind == InboxKind::Request {
        requests::eyebrow(item.request.as_deref())
    } else if item.meeting.as_ref().is_some_and(|m| m.late) {
        m::web_inbox_meeting_late()
    } else if item.google_lost() {
        m::web_inbox_google_eyebrow()
    } else if item.stands_still() {
        m::web_inbox_off_eyebrow()
    } else {
        eyebrow(item.kind)
    }
}

/// A nightly correction is read whole before it is taken over: beyond the card's height its
/// content scrolls, with no fade over the text. An opened meeting card is read the same way: its
/// proposals are accepted only where they are in view.
pub(super) fn correcting(item: &InboxItem, open: bool) -> bool {
    item.digest.as_ref().is_some_and(|d| d.lines.iter().any(|l| l.correction.is_some() && !l.resolved))
        || (open && item.meeting.as_ref().is_some_and(|m| m.open() > 0))
}

fn card_face(state: &State, item: &InboxItem, place: Place, look: Look, room: Room) -> El {
    let data = state.model.data.as_ref();
    let interactive = place != Place::Still;
    let open = interactive && state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let correcting = correcting(item, open);
    let caption = card_caption(item);
    let question = cards::title(item);
    let style = match place {
        Place::Room => TextStyle::new(20.5, 650.0).lh(25.0).tracking(-0.4),
        _ if theme::is_classic() => theme::classic::CARD,
        _ if look.height >= 860.0 && question.chars().count() <= 90 => theme::CARD_TALL,
        _ if look.height < 760.0 || question.chars().count() > 90 => TextStyle::new(20.5, 650.0).lh(25.0).tracking(-0.4),
        _ => CARD,
    };
    // Nobody answers what they cannot read: the question and two lines under it keep their
    // height, the keys scroll before that.
    let lines = (question.chars().count() as f32 * style.size * 0.52 / room.text_width.max(1.0)).ceil().clamp(1.0, 4.0);
    // What exactly is approved, or which keys: more of it stands before the keys do.
    let binding = crate::card::key_card(item).is_some()
        || item.request.as_ref().is_some_and(|request| request.form() == requests::Form::Approval);
    let facts = if !binding { 0.0 } else if look.height < 760.0 { 50.0 } else { 110.0 };
    // Sized by its content (no grow: that would zero its flex basis), shrinking only when the
    // card reaches its height.
    let mut content = col()
        .key(format!("card-content-{}", item.id))
        .w_full()
        .min_h(lines * style.line_height + 54.0 + facts)
        // The text gives way long before the keys do.
        .shrink_by(30.0)
        .gap(10.0)
        .scroll(ScrollSpec { stick_bottom: false });
    if !correcting {
        content = content.scroll_edge_fade(20.0);
    }
    content = content.child(label(&question, style, text_1()).key(format!("card-title-{}", item.id)).w_full().wrap());
    // One line on the face; the opened card has it in full. A card with a correction to read
    // gives that line's room to the correction.
    if let Some(why) = cards::why_line(item, data).filter(|_| !open && !correcting) {
        content = content.child(label(why, BODY, text_2()).w_full().wrap().max_lines(2));
    }
    content = content.child(cards::body(state, item, interactive, open, interactive.then_some(room)));
    let options = state.card_options(item);
    // On a project's page 1 to 3 are its tabs: the keys show no numbers they do not answer to.
    let numbers = interactive && state.pile_keys();
    let mut foot = col().w_full().shrink().min_h(0.0).gap(10.0);
    if let Some(ask) = cards::ask_line(state, item) {
        foot = foot.child(label(ask, META_STRONG, text_2()).w_full().wrap());
    }
    foot = if options_inside(state, item) {
        foot.children(cards::answers(state, item, interactive, numbers))
    } else {
        foot.child(option_bar(state, item, &options, room.text_width, numbers))
    };
    foot = foot.children(cards::fields(state, item, interactive));
    // More answers than the card has room for scroll on their own, never over the question.
    let foot = col().w_full().shrink().min_h(0.0).max_h((look.height * 0.5).max(180.0)).pt(4.0).pb(4.0)
        .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(14.0).child(foot.pb(3.0));
    let inside = col().w_full().shrink_by(30.0).min_h(0.0).pt(18.0).px(PAD).pb(12.0).gap(12.0)
        .child(if place == Place::Room {
            let total = state.model.inbox().len();
            cards::sender_head(state, item, &if total > 1 { m::desks_step(1, total) } else { String::new() }, 26.0, false)
        } else if theme::is_classic() {
            classic::inbox::sender_head(state, item, caption)
        } else {
            let narrow = room.text_width < 380.0;
            cards::sender_head(state, item, caption, if narrow { 32.0 } else { 36.0 }, narrow)
        })
        .child(content);
    let inside = if place == Place::Pile { inside.grow(1.0).h_full().child(el().grow(1.0)) } else { inside };
    let inside = inside.child(foot).children(interactive.then(|| hints(state, item, &options, state.model.inbox().len(), numbers, place == Place::Room, room.text_width)));
    let radius = if place == Place::Room { 24.0 } else { RADIUS };
    let mut card = theme::pane(col().min_h(0.0), Glass::Card, radius, look.blur, [inside]);
    if item.kind == InboxKind::Draft {
        card = card.child(layer().inert().radius(radius).border(1.2, contrast().alpha(0.3)).border_dash(5.0, 5.0));
    }
    if matches!(item.kind, InboxKind::Expiry | InboxKind::ExperimentDue) {
        card = card.child(layer().inert().radius(radius).border(1.2, glut().alpha(0.45)));
    }
    card
}

/// Debug scenes only: the first card of a person, of one of your agents and of a colleague's
/// agent under each other, to compare how a sender reads at a glance.
fn gallery(state: &State, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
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
    let mut cards = col().key("inbox-gallery").w_full().h_full().gap(14.0).scroll(ScrollSpec { stick_bottom: false });
    for item in picked {
        cards = cards.child(card_face(state, item, Place::Still, look, Room::of((look.work, look.height))).w_full());
    }
    cards
}

fn outgoing(state: &State, flight: &Flight) -> El {
    let look = Look { blur: false, reduced: true, width: 0.0, ..Look::plain(state) };
    card_face(state, &flight.item, Place::Still, look, Room::of((look.work, look.height)))
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .max_h(620.0)
        .key(format!("flight-{}", flight.item.id))
        .live_offset(flight.offset.smooth(Spring::new(0.3, 0.0)))
}

pub(super) fn undo() -> El {
    link("undo-inbox", m::web_inbox_undo(), Some(crate::keys::hint_at("undo", 1))).on_press_tx(State::undo_last)
}

pub(super) fn drag_card(state: &mut State, drag: &mut Drag, tx: &mut Tx, reduced: bool) {
    let delta = [drag.dx, drag.dy];
    match drag.phase {
        Phase::Down => {
            state.drag_begin();
            state.drag_sample = (tx.clock(), [0.0, 0.0]);
            state.velocity = [0.0, 0.0];
        }
        Phase::Move => {
            let (time, last) = state.drag_sample;
            let dt = (tx.clock() - time).max(0.008) as f32;
            state.velocity = [(delta[0] - last[0]) / dt, (delta[1] - last[1]) / dt];
            state.drag_sample = (tx.clock(), delta);
            // A refused drag does not move the card either.
            if !reduced && state.drag_face.is_some() {
                state.drag.snap(delta);
            }
        }
        Phase::Up => {
            if !state.drag_release() {
                state.drag.set([0.0, 0.0]);
                return;
            }
            let speed = if tx.clock() - state.drag_sample.0 < 0.1 {
                state.velocity
            } else {
                [0.0; 2]
            };
            let projected = [delta[0] + speed[0] * 0.08, delta[1] + speed[1] * 0.08];
            // Only sideways means something: → yes, ← no or not now. Up and down do nothing.
            let dir = (projected[0].abs() > projected[1].abs() && projected[0].abs() > THRESHOLD)
                .then(|| if projected[0] > 0.0 { Dir::Right } else { Dir::Left });
            // A press without travel opens the card in place (or closes it).
            if !drag.cancelled() && delta[0].abs() < 4.0 && delta[1].abs() < 4.0 {
                state.drag.set([0.0, 0.0]);
                state.toggle_card(tx);
                return;
            }
            let old = state.card().cloned();
            let acted = !drag.cancelled() && dir.is_some_and(|dir| state.inbox_direct(dir, tx));
            // Flies out only when it left the top (an armed option or a burst taken in part stays).
            let gone = acted && state.card().map(|c| &c.id) != old.as_ref().map(|c| &c.id);
            if gone {
                if !reduced && let (Some(item), Some(dir)) = (old, dir) {
                    let target = match dir {
                        Dir::Right => [700.0, delta[1] * 2.0],
                        Dir::Left => [-700.0, delta[1] * 2.0],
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
                state.drag = Live::new([0.0, 0.0]);
            } else {
                state.drag.set([0.0, 0.0]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Room;
    use crate::views::inbox_cards::{TITLE_HEIGHT, correction_height};

    fn digest_line(id: &str) -> crate::api::DigestLine {
        let mut mock = crate::mock::Mock::new();
        crate::mock::inbox::stapel(&mut mock);
        let rows = crate::api::Api::snapshot(&mut mock).unwrap().inbox;
        rows.iter().filter_map(|row| row.digest.as_ref()).flat_map(|d| d.lines.iter()).find(|l| l.id == id).cloned().unwrap()
    }

    #[test]
    fn a_correction_is_taken_over_on_the_stack_only_when_it_fits_whole() {
        let (short, long) = (digest_line("d-0"), digest_line("d-8"));
        let room = Room::of((1440.0, 900.0));
        // The first correction is seen whole under the card's title, without scrolling.
        assert!(TITLE_HEIGHT + correction_height(&short, room.line_width) <= room.height, "{room:?}");
        assert!(correction_height(&long, room.line_width) > room.height, "{room:?}");
        // A tall window has room for the long one too; the smallest window for neither.
        let tall = Room::of((1440.0, 1600.0));
        assert!(correction_height(&long, tall.line_width) <= tall.height);
        let small = Room::of((820.0, 560.0));
        assert!(correction_height(&short, small.line_width) > small.height);
    }
}
