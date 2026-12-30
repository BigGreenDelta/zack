//! Inbox: open questions on the left, one full decision on the right.
use super::Room;
use super::voice::mic;
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::clips::{self, Clip};
use crate::state::voice::Place;
use crate::state::{ACCESS, AccessTab, Act, FADE, Screen, Sheet, State, access_label};
use crate::theme::Tokens;
use rune::text::{RichLayoutOptions, measure, measure_with};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text_input};
use std::borrow::Cow;
use zack_i18n::worded;
use zack_proto::FeedbackKind;
use zack_proto::card::{HIDDEN, Offer, Part, spelled};

const CARD: f32 = 592.0;
/// Below this the access times no longer have room for their note beside them.
const TIGHT: f32 = 490.0;
const LIST: f32 = 341.0;
/// Below this the list and a card a person can read do not fit side by side.
const TWO: f32 = 785.0;
/// Below this height the answers come before what an agent did and does next. V-03.
const LOW: f32 = 790.0;
/// The bar that leads back to the list where there is one pane.
const BAR: f32 = 36.0;
/// So high an answer in own words gets in a low window: three lines.
const SAID: f32 = 60.0;
/// How high a picture on a card gets. Pressing it opens it as large as it is.
const PICTURE: f32 = 280.0;
/// Below the card or the list, always: for what Enter does while there is more to read, and for what
/// Zack has to say. So a message covers nothing, and nothing moves when it comes or goes.
const FOOT: f32 = 48.0;
/// In a low window the card ends this far above it.
const END: f32 = 4.0;
/// What an answer needs beside its text: the edges, the number, a mark. With a box to tick likewise.
const OPTION: f32 = 84.0;
const TICKS: f32 = 80.0;
/// Where the lines of a difference begin, behind the sign that says what became of them.
const SIGN: f32 = 18.0;
/// Above and below text that stands in more than one line.
const PAD: f32 = 8.0;
const TOO_SMALL: &str = "This window is too small to show all of it.";

/// Whether these stand side by side in `room`, with `more` for what is between them. Otherwise they
/// stand below each other. No line of a card holds this many bytes, so longer text is not measured.
fn beside(texts: [(&str, TextStyle); 2], more: f32, room: f32) -> bool {
    let wide = |(s, style): (&str, TextStyle)| measure(s, &[], style, None).0.ceil();
    texts.iter().all(|t| t.0.len() < 400 && !t.0.contains('\n'))
        && texts.into_iter().map(wide).sum::<f32>() + more <= room
}

/// How the decision is laid out in the room there is.
#[derive(Clone, Copy)]
struct Fit {
    /// Width inside the card.
    room: f32,
    /// Notes go below their labels.
    tight: bool,
    /// So low that an answer is only 32 points high and the question comes before who asks it.
    short: bool,
    /// In a low window: the key stands with the time it is lent for, above the answers. Where the
    /// question would get too little room, it scrolls with it.
    joined: bool,
    /// In a low window: how much height is left above the answers.
    above: Option<f32>,
    /// What it leaves below the answers.
    left: f32,
    /// Space around the card.
    margin: f32,
}
impl Fit {
    fn new(s: &State, room: Room, one: bool) -> Self {
        let low = room.window < LOW;
        let margin = match room.height {
            h if h < 420.0 => 10.0,
            h if low && h < 640.0 => 16.0,
            _ => 32.0,
        };
        let list = if one { 0.0 } else { LIST };
        // 24 points inside the card on each side, and its border.
        let card = (room.width - list - 2.0 * margin).min(CARD) - 50.0;
        let mut fit = Self {
            room: card,
            tight: card < TIGHT,
            short: false,
            joined: false,
            above: None,
            left: 0.0,
            margin,
        };
        let ask = s.item.as_ref().and_then(|id| s.ask(id));
        let Some(a) = ask.filter(|_| low) else {
            return fit;
        };
        // The field for an answer in own words has its place as well, until the text is so large that
        // the question or an answer would have to go for it.
        let reply = match a.kind {
            kind if kind.mute() => 0.0,
            _ if s.shell.zoom() < 1.3 => {
                let said = s.reply.get(&a.id).map_or("", |x| &x.text);
                let review = a.kind == AskKind::Review;
                // The field has 12 and 8 points inside, and the keys that send beside the text.
                let send = match review {
                    true => measure(t!("inbox.send_back"), &[], MEDIUM, None).0 + 34.0,
                    false => 0.0,
                };
                // The button for a file is as high as the one that sends work back.
                let clip = if clips::takes(a.kind) { 36.0 } else { 0.0 };
                let text = measure(said, &[], BODY, Some(card - 90.0 - send - clip)).1;
                let held = if s.clips.held(&a.id).is_empty() {
                    0.0
                } else {
                    36.0
                };
                let least = if review || clip > 0.0 { 28.0 } else { 20.0 };
                let readers = s.db.readers(a).filter(|_| comments(a, said));
                28.0 + held
                    + text.clamp(least, SAID)
                    + readers.map_or(0.0, |l| high(&l, META, card) + 6.0)
            }
            _ => 0.0,
        };
        let bar = if one { BAR } else { 0.0 };
        // The answers never scroll away, so whatever is above them gets what they leave.
        let rest = room.height - bar - margin - END - FOOT - reply;
        let above = |fit: Fit| rest - held(s, a, fit) - below(s, a, fit);
        // Who asks, and a question of two lines, with the space around them.
        const LEAST: f32 = 118.0;
        fit.joined = a.kind == AskKind::Handoff && !a.key.is_empty();
        fit.joined &= above(fit) >= LEAST;
        fit.short = above(fit) < LEAST;
        let (high, left) = whole_line(s, a, fit, above(fit).max(66.0));
        (fit.above, fit.left) = (Some(high), left);
        fit
    }
}
/// Whether the words in the field of this card become a comment. An empty one sends no work back.
fn comments(a: &Ask, said: &str) -> bool {
    a.kind != AskKind::Review || !said.trim().is_empty()
}
/// How long a key is lent stands right above the answers of a low window, where it is always in sight.
/// This is what it takes there.
fn held(s: &State, a: &Ask, fit: Fit) -> f32 {
    let line = match fit.tight {
        _ if s.in_browser(a) => 20.0,
        true => 52.0,
        false => 28.0,
    };
    match a.kind {
        AskKind::Keys => line + 12.0,
        AskKind::Handoff if fit.joined => line + 36.0 + 20.0 + key_high(s, a, fit.room),
        AskKind::Handoff if !a.key.is_empty() => line + 29.0,
        _ => 0.0,
    }
}
fn high(text: &str, style: TextStyle, room: f32) -> f32 {
    let how = RichLayoutOptions::new().wrap_anywhere();
    measure_with(text, &[], style, Some(room), how).1
}
/// The most of `room` in which the fade at its end begins below a line and never inside one, and what
/// is left of it. Text that fits has no fade.
fn whole_line(s: &State, a: &Ask, fit: Fit, room: f32) -> (f32, f32) {
    let lines = |text: &str, style, line: f32, room: f32| match text {
        "" => (line, 0.0),
        text => (line, (high(&spelled(text), style, room) / line).round()),
    };
    let cx = if a.suggested.is_some() { "" } else { &*a.cx };
    let question = lines(&whole(s, asked(s, a).0), QUESTION, 26.0, fit.room);
    let context = lines(&whole(s, cx), CONTEXT, 22.0, fit.room);
    // The space above some lines of one height, their height and how many there are.
    let mut all = match fit.short {
        true => vec![(8.0, question), (6.0, (24.0, 1.0)), (4.0, context)],
        false => vec![(16.0, (24.0, 1.0)), (14.0, question), (6.0, context)],
    };
    let shown = a.suggested.iter().flat_map(|x| x.card.shown(x.full));
    for (n, l) in shown.enumerate() {
        all.push((if n == 0 { 8.0 } else { 10.0 }, (18.0, 1.0)));
        for part in &l.parts {
            all.push((0.0, lines(&said(part).1, CONTEXT, 22.0, fit.room - SIGN)));
        }
        if !l.parts.is_empty() {
            continue;
        }
        let before = l.before.as_deref().unwrap_or_default();
        let both = [(before, CONTEXT), (l.after.as_str(), CONTEXT)];
        let mut space = 0.0;
        if !before.is_empty() && !beside(both, 28.0, fit.room) {
            all.push((0.0, lines(before, CONTEXT, 22.0, fit.room)));
            space = 20.0;
        }
        all.push((space, lines(&l.after, CONTEXT, 22.0, fit.room)));
    }
    match a.kind {
        AskKind::Keys => all.push((19.0, (40.0, a.keys.len() as f32))),
        AskKind::Handoff if !a.key.is_empty() && !fit.joined => {
            all.push((26.5, (20.0, 1.0)));
            all.push((0.0, (18.0, a.keys.len() as f32)));
        }
        _ => {}
    }
    // Facts are what finished work has. A handoff tells the same below its answers.
    let done = stood(s, a).filter(|_| a.kind == AskKind::Review);
    let done = done.map(|(k, text)| (k, text, ""));
    let facts = a.facts.iter().map(|(k, text, more)| (*k, &**text, &**more));
    let rows: Vec<_> = done.chain(facts).collect();
    let width = fit.room - 26.0 - names(rows.iter().map(|r| r.0));
    for (n, (_, text, more)) in rows.iter().enumerate() {
        let space = if n == 0 { 26.5 } else { 20.0 };
        if link(more) {
            all.push((space, (20.0, 1.0)));
            continue;
        }
        all.push((space, lines(text, BODY, 20.0, width)));
        all.push((0.0, lines(&whole(s, more), META, 18.0, width)));
    }
    let (mut end, mut best) = (0.0, room);
    for (space, (line, n)) in all {
        end += space;
        for _ in 0..n as usize {
            end += line;
            if end + FADE <= room {
                best = end + FADE;
            }
        }
    }
    // A table has space and its edge below its last line. A handoff can end in plain text.
    let plain = a.kind == AskKind::Handoff && rows.is_empty() && (fit.joined || a.key.is_empty());
    let left = room - end - if plain { 0.0 } else { 10.5 };
    if left >= 0.0 {
        (room, left)
    } else {
        (best, room - best)
    }
}
/// Below the answers of a low window. What does not fit whole begins below the edge, so no line of it
/// stands in the fade there.
fn after(e: El, high: f32, left: &mut f32) -> El {
    let space = match *left >= 16.0 + high + FADE {
        true => 16.0,
        false => *left + 20.0,
    };
    *left = (*left - space - high).max(0.0);
    e.mt(space)
}
/// What a card says, and the page of this Zack that it leads to. An address of anybody else stays in
/// the words, where one can read it.
fn asked<'a>(s: &State, a: &'a Ask) -> (&'a str, Option<&'a str>) {
    match zack_proto::card::announced(&a.q) {
        (words, Some(to)) if a.kind.tells() && s.leads_home(to) => (words, Some(to)),
        _ => (&a.q, None),
    }
}
/// The height of the answers as they are drawn, with the space above them.
fn below(s: &State, a: &Ask, fit: Fit) -> f32 {
    let (least, space) = step(fit);
    let ticks = a.kind == AskKind::Multi && !s.cut(a);
    let (room, more) = match ticks {
        true => (fit.room - TICKS, 48.0),
        false => (fit.room - OPTION, 0.0),
    };
    if a.kind.tells() {
        return 0.0;
    }
    let why = unread(s, a).map_or(0.0, |x| high(&x, CONTEXT, fit.room) + space);
    let each = answers(s, a).into_iter().map(|x| {
        let note = if x.filled { META_M } else { META };
        let alone = x.note.is_empty();
        let text = if !alone && beside([(&x.label, MEDIUM), (&x.note, note)], 10.0, room) {
            0.0
        } else if alone {
            high(&x.label, MEDIUM, room) + 2.0 * PAD
        } else {
            high(&x.label, MEDIUM, room) + high(&x.note, note, room) + 2.0 * PAD
        };
        text.max(least) + space
    });
    22.0 + why + each.sum::<f32>() + more
}

pub fn view(s: &State, room: Room) -> El {
    let one = room.width < TWO;
    let fit = Fit::new(s, room, one);
    let t = &s.t;
    let d = &s.db;
    let title = head(t)
        .child(txt(t!("actions.inbox"), BOLD, t.ink).role("heading"))
        .child(txt(d.inbox.len().to_string(), num(BODY), t.ink3))
        .child(gap())
        .children(people_first(s))
        .child(icon_button(t, &icons::MORE, t!("context.menu"), Act::InboxMenu).key("inbox-more"));
    let mut list = scroll("inbox-list")
        .pt(8.0)
        .pb(8.0)
        .role("listbox")
        .label(t!("actions.inbox"));
    let waiting = d.inbox.iter().filter(|a| a.blocks()).count();
    let both = waiting > 0 && waiting < d.inbox.len();
    for (n, a) in d.inbox.iter().enumerate() {
        if both && (n == 0 || n == waiting) {
            let words = if n == 0 {
                t!("asks.waits_for_you")
            } else {
                t!("asks.no_hurry")
            };
            let part = txt(words, META_M, t.ink3).role("heading");
            list = list.child(part.px(16.0).pt(if n == 0 { 2.0 } else { 14.0 }).pb(6.0));
        }
        list = list.child(entry(
            s,
            &a.id,
            &a.from,
            asked(s, a).0,
            &a.issue,
            &a.at,
            false,
        ));
    }
    if d.inbox.is_empty() {
        // Only where there was something to answer.
        let words = match d.quiet.is_empty() {
            true => t!("inbox.no_questions_yet"),
            false => t!("inbox.all_answered"),
        };
        list = list.child(txt(words, BODY, t.ink3).px(16.0).pt(6.0).pb(14.0));
    }
    list = list.child(handled(s).mt(12.0));
    if !s.fold_quiet {
        for q in &d.quiet {
            list = list.child(entry(s, &q.id, &q.from, &q.q, &q.issue, &q.at, true));
        }
    }
    let ask = s.item.as_ref().and_then(|id| s.ask(id));
    let quiet = s
        .item
        .as_ref()
        .and_then(|id| d.quiet.iter().find(|q| q.id == *id));
    let body = match (ask, quiet) {
        (Some(a), _) => decision(s, a, fit),
        (_, Some(q)) => receipt(s, q),
        _ => {
            let n = d.working().count();
            let body = match n {
                0 => t!("inbox.a_question_shows_up_here").into(),
                1 => t!("inbox.1_agent_is_working_a").into(),
                n => t!("inbox.agents_are_working_a_question", n = n),
            };
            let first = s.live.is_some() && d.agents.is_empty();
            let first = first.then(|| {
                button(
                    t,
                    Kind::Primary,
                    None,
                    t!("agents.connect_an_agent"),
                    "",
                    Act::Go(Screen::Agents),
                )
            });
            let line = interrupted_alone(s).or(first.map(|b| b.mt(8.0)));
            empty(t, t!("inbox.nobody_is_waiting_for_you"), &body, line)
        }
    };
    let body = motion::step(s.stepping.is_some() && s.stepping == s.item, body);
    let list = col()
        .key("inbox-side")
        .min_h(0.0)
        .child(title)
        .child(motion::still(list));
    let page = row().grow(1.0).min_h(0.0);
    if one && s.listing {
        return page.child(list.grow(1.0).min_w(0.0).child(foot(s, fit, false)));
    }
    let pane = scroll(&s.pane())
        .fill(t.recess)
        .px(fit.margin)
        .pt(fit.margin)
        .pb(if fit.above.is_some() {
            END
        } else {
            fit.margin.min(24.0)
        })
        .scroll_edge_fade(fit.margin.min(FADE))
        .items_center()
        .child(body);
    // Always the same place in the tree, so nothing on the card starts anew when the line goes.
    // Named, or the drawer of the next page would pass for it and slide in from here.
    let side = col()
        .key("beside-list")
        .on_wheel(|s: &mut State, e, tx| s.flick(&e, tx))
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .children(one.then(|| back(s, d.inbox.len())))
        .child(s.frame(pane, false))
        .child(foot(s, fit, ask.is_some() && s.unread()).fill(t.recess));
    let side = takes_files(s, side);
    if one {
        return page.child(side);
    }
    let list = list.w(LIST).border_sides([0.0, 1.0, 0.0, 0.0], t.line);
    page.child(list).child(side)
}

/// The other order of the list, while it is on. The menu beside it and Cmd K turn it on.
fn people_first(s: &State) -> Option<El> {
    let t = &s.t;
    if !s.people {
        return None;
    }
    let e = row()
        .key("people-first")
        .h(26.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(t.selected)
        .child(txt(t!("asks.people_first"), META_M, t.ink))
        .child(ic(&icons::X, 12.0, t.ink3))
        .role("checkbox")
        .checked(true)
        .label(t!("asks.people_first"));
    Some(focusable(e.on_press(on(Act::PeopleFirst)), t))
}

/// Where only one pane fits: the way from the question to the others.
fn back(s: &State, n: usize) -> El {
    let t = &s.t;
    let words = match n {
        0 => t!("actions.inbox").into(),
        n => t!("inbox.needs_you", n = n),
    };
    let all = row()
        .key("inbox-back")
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(ic(&icons::CHEVL, 14.0, t.ink3))
        .child(txt(words, num(MEDIUM), t.ink2))
        .role("button")
        .label(t!("inbox.all_questions"))
        .on_press(on(Act::Listing));
    row()
        .h(BAR)
        .px(8.0)
        .items_center()
        .window_drag()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(focusable(all, t))
}

/// As wide as the card: what Enter does on the left, what Zack says on the right.
fn foot(s: &State, fit: Fit, more: bool) -> El {
    let line = row()
        .grow(1.0)
        .min_w(0.0)
        .max_w(CARD)
        .gap(8.0)
        .items_center()
        .children(more.then(|| read_on(&s.t)))
        .child(gap())
        .children(super::overlays::seated(s));
    row()
        .key("foot")
        .h(FOOT)
        .px(fit.margin)
        .items_center()
        .justify_center()
        .child(line)
}
/// What Enter does while some of the question has not been in sight. The answers may be out of sight
/// themselves, so it stands below the pane.
fn read_on(t: &Tokens) -> El {
    let press = |s: &mut State, tx: &mut Tx| {
        tx.instant();
        s.read_on(tx);
    };
    let e = button_press(t, Kind::Secondary, None, t!("inbox.read_on"), "ret", press);
    e.key("read-on").h(32.0).radius(8.0)
}

/// The questions that are behind you, folded away until you want them.
fn handled(s: &State) -> El {
    let t = &s.t;
    let n = s.db.quiet.len();
    let open = !s.fold_quiet;
    let e = row()
        .h(32.0)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(txt(t!("inbox.handled_2"), MEDIUM, t.ink2))
        .child(txt(n.to_string(), num(BODY), t.ink3))
        .child(gap())
        .child(motion::turn(open, ic(&icons::CHEV, 14.0, t.ink3)));
    focusable(
        e.key("handled")
            .role("button")
            .label(t!("inbox.handled", n = n))
            .expanded(open)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                s.pointer = !tx.by_keys();
                // By pointer the chevron turns. All else in the list is told to stand still.
                if !s.pointer {
                    tx.instant();
                }
                s.run(Act::FoldQuiet, tx);
            }),
        t,
    )
}

fn entry(s: &State, id: &str, from: &str, q: &str, issue: &str, at: &str, quiet: bool) -> El {
    let t = &s.t;
    let cur = s.item.as_deref() == Some(id);
    let mut e = row()
        .mx(8.0)
        .mb(1.0)
        .px(8.0)
        .py(9.0)
        .gap(10.0)
        .items_start()
        .radius(6.0);
    if cur {
        e = e.fill(t.cursor);
    } else {
        e = e.hover_fill(t.hover);
    }
    let (style, ink) = if quiet {
        (BODY, t.ink2)
    } else {
        (MEDIUM, t.ink)
    };
    let who = if issue.is_empty() {
        s.db.name(from).to_string()
    } else {
        format!("{}, {}", s.db.called(issue), s.db.name(from))
    };
    // Enough to know which one it is. The card beside it has the rest.
    let glance = glance(q);
    let e = e
        .held(t.pressed)
        .child(badge(s, from))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .w(0.0)
                .child(
                    para(spelled(&whole(s, &glance)), style, ink)
                        .wrap_anywhere()
                        .max_lines(3),
                )
                .child(cut(spelled(&who), META.lh(20.0), t.ink3)),
        )
        .child(low20(txt(worded(at), num(META).lh(20.0), t.ink3)));
    // Last and with a key, so the rest of the row keeps its place and its identity.
    let e = if cur { e.child(tick(t).key("tick")) } else { e };
    e.key(format!("item-{id}"))
        .role("option")
        .label(spelled(q))
        .checked(cur)
        .on_press(on(Act::Item(id.into())))
}

fn surface(s: &State) -> El {
    let t = &s.t;
    let [top, bottom] = t.card();
    let mut e = col()
        .key("decision")
        .w_full()
        .max_w(CARD)
        .gradient(top, bottom)
        .border(1.0, t.line)
        .radius(12.0);
    if let Some(x) = t.card_shadow() {
        e = e.box_shadow(x);
    }
    e
}
fn footer(s: &State) -> El {
    row()
        .px(14.0)
        .py(10.0)
        .gap(4.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], s.t.line)
}

fn receipt(s: &State, q: &Quiet) -> El {
    let t = &s.t;
    let at = match q.at.as_str() {
        "" | "now" => worded(&q.at).into(),
        at => t!("inbox.ago_2", at = worded(at)),
    };
    let body = col()
        .px(24.0)
        .pt(20.0)
        .pb(24.0)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(badge(s, &q.from))
                .child(txt(spelled(s.db.name(&q.from)), MEDIUM, t.ink))
                .child(txt(at, num(BODY), t.ink3)),
        )
        .child(
            para(spelled(&q.q), QUESTION, t.ink)
                .wrap_anywhere()
                .mt(14.0)
                .mb(6.0),
        )
        .child(para(spelled(&q.text), CONTEXT, t.ink2).wrap_anywhere())
        .children((!q.went.is_empty()).then(|| {
            para(spelled(&q.went), CONTEXT, t.ink2)
                .wrap_anywhere()
                .mt(6.0)
        }))
        .children((!q.line.is_empty()).then(|| {
            let copy = Act::CopyLine(q.id.clone());
            let copy = button(
                t,
                Kind::Secondary,
                Some(&icons::COPY),
                t!("inbox.copy"),
                "",
                copy,
            );
            col()
                .mt(14.0)
                .gap(8.0)
                .items_start()
                .child(txt(t!("inbox.paste_this_there"), BODY, t.ink3))
                .child(para(spelled(&q.line), BODY, t.ink2).wrap_anywhere())
                .child(copy.key("copy-line"))
        }))
        .children((!q.issue.is_empty()).then(|| {
            let chip = issue_chip(s, &q.issue, true);
            row().mt(16.0).child(chip)
        }));
    let b = |i, l: &str, k: &str, a| button(t, Kind::Quiet, Some(i), l, k, a);
    surface(s)
        .child(body)
        .child(footer(s).child(match q.receipt {
            Receipt::Key => {
                let act = Act::AccessTab(AccessTab::List);
                b(&icons::KEY, t!("access.open_access"), "", act)
            }
            _ => b(
                &icons::X,
                t!("inbox.dismiss"),
                "E",
                Act::Dismiss(q.id.clone()),
            ),
        }))
}

fn decision(s: &State, a: &Ask, fit: Fit) -> El {
    let t = &s.t;
    let (room, tight, low) = (fit.room, fit.tight, fit.above.is_some());
    // In a low window what is above the answers scrolls by itself.
    let (sheet, upper) = (&s.sheet(a, false), &s.sheet(a, low));
    let review = a.kind == AskKind::Review;
    let verb = match a.kind {
        AskKind::Handoff => t!("inbox.hands_over"),
        AskKind::Keys => t!("inbox.asks_for_keys"),
        AskKind::Review => t!("inbox.finished"),
        AskKind::Proposal => t!("inbox.suggests"),
        AskKind::Notice => t!("inbox.waits_in_its_own_window"),
        AskKind::Mention => t!("first-morning.mentioned_you"),
        AskKind::Backlog => t!("inbox.has_it_in_the_backlog"),
        AskKind::Report(FeedbackKind::Bug) => t!("feedback.reports_a_bug"),
        AskKind::Report(FeedbackKind::Idea) => t!("feedback.has_an_idea"),
        AskKind::Report(FeedbackKind::Other) => t!("feedback.says_something"),
        AskKind::Reported => t!("feedback.answered_you"),
        _ => t!("inbox.asks"),
    };
    let ago = match a.at.as_str() {
        "" => verb.to_string(),
        "now" => t!("inbox.just_now", verb = verb),
        at => t!("inbox.ago", verb = verb, at = worded(at)),
    };
    let head = row()
        .gap(8.0)
        .items_center()
        .child(badge(s, &a.from))
        // The age goes below a name that needs the line for itself.
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .child(upper.text("from", s.db.name(&a.from), MEDIUM, t.ink))
                .child(para(ago, num(BODY), t.ink3).shrink()),
        );
    // In a narrow card the title of the issue would push everything aside.
    let head = if tight {
        head.child(txt(s.db.called(&a.issue), num(META), t.ink3))
    } else {
        head.child(issue_chip(s, &a.issue, false))
    };
    // Letter by letter what the answer is for: a sign left out could turn a command into another one.
    // The words have a key of their own for every version.
    let words = upper.text("question", &whole(s, asked(s, a).0), QUESTION, t.ink);
    let words = s.watch(a, col().child(words.role("heading")));
    let question = col().key("asked").mb(6.0).child(words);
    let mut top = if fit.short {
        col().child(question).child(head.mb(4.0))
    } else {
        col().child(head).child(question.mt(14.0))
    }
    .children(match &a.suggested {
        Some(x) => Some(changes(upper, x, room)),
        None if a.cx.is_empty() => None,
        None => Some(upper.text("context", &whole(s, &a.cx), CONTEXT, t.ink2)),
    })
    .children(hung(s, a, room, low));
    let mut time = None;
    top = match a.kind {
        AskKind::Handoff if low => {
            let mut rows = vec![(t!("agents.access"), access(sheet, a, false, tight))];
            let space = if fit.joined { 15.0 } else { 8.0 };
            if fit.joined {
                rows.insert(0, (t!("agents.key"), key(sheet, a, room)));
            }
            time = (!a.key.is_empty()).then(|| table(t, rows).mt(space));
            let first =
                (!a.key.is_empty() && !fit.joined).then(|| (t!("agents.key"), key(upper, a, room)));
            top.children(facts(upper, a, first.into_iter().collect()))
        }
        AskKind::Handoff => {
            top.child(route(upper, a, room))
                .children(facts(upper, a, told(upper, a, room)))
        }
        AskKind::Keys => {
            time = Some(access(sheet, a, true, tight));
            top.child(keys(upper, a, room))
        }
        AskKind::Review => top.children(facts(upper, a, told(upper, a, room))),
        _ => top,
    };
    if let Some(h) = fit.above {
        top = top
            .key(s.part())
            .max_h(h)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(FADE);
        top = s.frame(top, true);
    }
    let mut body = col()
        .px(24.0)
        .pt(if low { 0.0 } else { 20.0 })
        .pb(24.0)
        .child(match (low, fit.short) {
            (_, true) => top.pt(8.0),
            (true, _) => top.pt(16.0),
            _ => top,
        })
        .children(time);
    body = match a.kind {
        AskKind::Multi if !s.cut(a) => body.child(ticks(sheet, a, fit)).child(confirm(s, a, room)),
        kind if kind.tells() => body,
        _ => body.child(options(sheet, a, fit)),
    };
    let none = TextEdit::default();
    let edit = s.reply.get(&a.id).unwrap_or(&none);
    let (card, sent) = (s.card(a), a.id.clone());
    let input = text_input(edit, BODY)
        .key("reply")
        .label(t!("inbox.answer_in_your_own_words"))
        .placeholder(
            if review {
                t!("inbox.or_say_what_is_missing")
            } else if a.opts.is_empty() {
                t!("overlays.your_answer")
            } else {
                t!("inbox.or_answer_in_your_own")
            },
            t.ink3,
        )
        .color(t.ink)
        .on_edit(move |s: &mut State| s.write(&card))
        .on_submit(move |s: &mut State, tx| {
            tx.instant();
            s.pointer = false;
            s.run(Act::Reply(sent.clone()), tx);
            // What did not go out stays under the cursor.
            if s.reply.get(&sent).is_none_or(|t| t.text.trim().is_empty()) {
                tx.blur();
            }
        });
    let focused = edit.focused;
    let card = |body: El| {
        surface(s)
            .role("article")
            .label(t!("inbox.decision"))
            .child(body)
    };
    // Neither takes words of one's own, but the keyboard can still be with an older reply.
    let mute = a.kind.mute();
    let line = interrupted(s, tight).map(|e| {
        e.key("interrupted")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.instant();
                s.go_on();
                if !mute {
                    tx.focus_when_shown("reply", false);
                }
            })
    });
    if mute {
        body = body.children(line.map(|e| e.mt(12.0)));
        if a.kind == AskKind::Proposal {
            return sheen(t, card(body));
        }
        if a.kind == AskKind::Backlog {
            return card(body);
        }
    } else {
        // These words become a comment on the issue. Whoever writes them has to know who reads that.
        let comment = line.is_none() && comments(a, &edit.text);
        let input = line.unwrap_or_else(|| {
            let key = if focused { "cmd ret" } else { "R" };
            // The key stands behind the words it is for, as on every other button.
            let send = if review {
                let act = Act::Reply(a.id.clone());
                button(t, Kind::Quiet, None, t!("inbox.send_back"), key, act).key("send-back")
            } else {
                row().key("reply-key").children(caps(t, key, false))
            };
            let clip = clips::takes(a.kind).then(|| {
                let act = Act::Clip(Clip::Choose(a.id.clone()));
                icon_button(t, &icons::CLIP, t!("asks.add_a_file"), act).key("add-file")
            });
            field(t, lines(input, if low { SAID } else { 160.0 }), focused)
                .py(if clip.is_some() { 3.0 } else { 7.0 })
                .children(clip)
                .children(mic(s, Place::Reply))
                .child(send)
        });
        body = body.child(input.mt(12.0)).children(held_files(s, a));
        if comment {
            body = body.children(s.db.readers(a).map(|l| para(l, META, t.ink3).mt(6.0)));
        }
    }
    if low && a.kind == AskKind::Handoff {
        let mut left = fit.left;
        body = body.child(after(route(sheet, a, room), 40.0, &mut left));
        body = body.children(progress(sheet, a).map(|e| after(e, 80.0, &mut left)));
    }
    let mut foot = footer(s);
    // Finished work stays until it is accepted or sent back.
    let mention = matches!(a.kind, AskKind::Mention | AskKind::Reported);
    if !review {
        foot = foot
            .child(
                button(
                    t,
                    Kind::Quiet,
                    Some(&icons::CLOCK),
                    t!("inbox.snooze"),
                    "H",
                    Act::SnoozeMenu(a.id.clone()),
                )
                .key("snooze"),
            )
            .child(
                button(
                    t,
                    Kind::Quiet,
                    Some(if mention { &icons::CHECK } else { &icons::X }),
                    if mention {
                        t!("first-morning.done")
                    } else {
                        t!("inbox.dismiss")
                    },
                    "E",
                    Act::Dismiss(a.id.clone()),
                )
                .key("dismiss"),
            );
        if let (_, Some(to)) = asked(s, a) {
            let open = Act::OpenUrl(to.into());
            let open = button(t, Kind::Secondary, None, t!("actions.open"), "", open);
            foot = foot.child(gap()).child(open.key("open-told"));
        }
        if mention && !a.issue.is_empty() {
            let open = Act::Open(a.issue.clone());
            let key = if s.unread() { "" } else { "ret" };
            foot = foot.child(gap()).child(
                button(
                    t,
                    Kind::Secondary,
                    None,
                    t!("first-morning.open_the_issue"),
                    key,
                    open,
                )
                .key("open-issue"),
            );
        }
    }
    foot = foot.child(gap());
    // What only tells something holds nothing up.
    let waits = s.db.issue(&a.issue).filter(|_| !a.kind.tells());
    if let Some(i) = waits.filter(|i| !i.blocks.is_empty()) {
        let what = t!("inbox.unblocks", join = i.blocks.join(", "));
        let what = para(what, META, t.ink3).wrap_anywhere().shrink();
        // On a line of its own where the buttons leave no room.
        foot = foot.flex_wrap().child(what.px(10.0));
    }
    sheen(t, card(body).child(foot))
}

/// What hangs on the question: a picture as it is, anything else by its name. In a low window every
/// file has only its name, because the answers need the room.
fn hung(s: &State, a: &Ask, room: f32, low: bool) -> Option<El> {
    let t = &s.t;
    // What goes along with the answer stands at the answer.
    let own = |id| s.clips.held(&a.id).iter().any(|h| h.id == id);
    let files: Vec<&Hung> = a.files.iter().filter(|f| !own(f.id)).collect();
    if files.is_empty() {
        return None;
    }
    let mut e = col().key("hung").gap(8.0).mt(12.0).items_start();
    for f in files {
        let open = on(Act::Clip(Clip::Open(f.id)));
        let name = spelled(&f.name).into_owned();
        let label = t!("asks.open_file", name = name);
        let shown = s.clips.picture(f.id).filter(|_| !low);
        let one = match shown {
            Some((image, [w, h])) => {
                let (w, h) = (w.max(1) as f32, h.max(1) as f32);
                let scale = (room / w).min(PICTURE / h).min(1.0);
                el().size((w * scale).max(24.0), (h * scale).max(24.0))
                    .radius(8.0)
                    .border(1.0, t.line)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                    .radius(8.0)
                    .help(name)
            }
            None => row()
                .h(32.0)
                .max_w(room)
                .px(10.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .border(1.0, t.line)
                .hover_fill(t.hover)
                .held(t.pressed)
                .child(ic(&icons::CLIP, 14.0, t.ink3))
                .child(cut(name, MEDIUM, t.ink))
                .child(txt(crate::papers::size(f.size), num(META), t.ink3)),
        };
        let one = one
            .key(format!("file-{}", f.id))
            .role("button")
            .label(label);
        e = e.child(focusable(one.on_press(open), t));
    }
    Some(e)
}
/// What goes along with the answer, on one line.
fn held_files(s: &State, a: &Ask) -> Option<El> {
    let t = &s.t;
    let held = s.clips.held(&a.id);
    if held.is_empty() {
        return None;
    }
    let going = s.clips.going(&a.id);
    let mut e = row().key("held").h(28.0).mt(8.0).gap(6.0).items_center();
    if going {
        e = e.child(txt(t!("asks.sending"), META_M, t.ink3).role("status"));
    }
    for h in held {
        let name = spelled(&h.name).into_owned();
        let mut one = row()
            .key(format!("held-{}", h.id))
            .h(28.0)
            .min_w(0.0)
            .shrink()
            .pl(8.0)
            .pr(if going { 8.0 } else { 0.0 })
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .fill(t.selected)
            .child(ic(&icons::CLIP, 12.0, t.ink3))
            .child(cut(&name, META_M, t.ink2));
        if !going {
            let leave = Act::Clip(Clip::Leave(a.id.clone(), h.id));
            let label = t!("asks.leave_out", name = name);
            one = one.child(icon_button(t, &icons::X, &label, leave));
        }
        e = e.child(one);
    }
    Some(e)
}
/// Lets files be dropped beside the list, for the answer to the open question.
fn takes_files(s: &State, e: El) -> El {
    let ask = s.item.as_ref().and_then(|id| s.ask(id));
    let Some(a) = ask.filter(|a| clips::takes(a.kind) && !s.clips.going(&a.id)) else {
        return e;
    };
    let id = a.id.clone();
    let e = e
        .on_drop_files(
            move |s: &mut State, files: &[std::path::PathBuf], tx: &mut Tx| {
                tx.instant();
                s.pointer = true;
                s.run(Act::Clip(Clip::Add(id.clone(), files.to_vec())), tx);
            },
        )
        .on_drop_hover(|s: &mut State, over, tx| {
            tx.instant();
            s.clips.over = over;
        });
    match s.clips.over && s.ov.is_none() {
        true => {
            super::adding::drop_here(&s.t, e, &icons::CLIP, t!("asks.add_to_your_answer").into())
        }
        false => e,
    }
}

/// Every change with what it replaces, each on its own, so no text can pass for another field. Then
/// why it cannot be approved here, if that is so.
fn changes(sheet: &Sheet, x: &Suggested, room: f32) -> El {
    let s = sheet.s;
    let t = &s.t;
    let shown = x.card.shown(x.full);
    let more = x.card.lines.len() - shown.len();
    let mut e = col().gap(10.0).mt(8.0);
    for (n, l) in shown.iter().enumerate() {
        let name = sheet.text(&format!("field-{n}"), &worded(&l.field), META, t.ink3);
        if !l.parts.is_empty() {
            let parts = l.parts.iter().enumerate();
            let parts = parts.map(|(m, p)| part(sheet, &format!("part-{n}-{m}"), p));
            e = e.child(col().child(name).children(parts));
            continue;
        }
        let after = sheet.text(&format!("after-{n}"), &l.after, CONTEXT, t.ink);
        let value = match &l.before {
            None => after,
            Some(b) => {
                let before = sheet.text(&format!("before-{n}"), b, CONTEXT, t.ink3);
                let both = [(b.as_str(), CONTEXT), (l.after.as_str(), CONTEXT)];
                let (line, arrow) = if beside(both, 28.0, room) {
                    (row().gap(8.0).items_center(), &icons::RIGHT)
                } else {
                    (col().gap(4.0), &icons::ARROWDOWN)
                };
                line.child(before)
                    .child(ic(arrow, 12.0, t.ink3))
                    .child(after)
            }
        };
        e = e.child(col().child(name).child(value));
    }
    if more > 0 {
        e = e.child(sheet.text("more", &t!("inbox.more_fields", more = more), META, t.ink3));
    }
    match x.offer() {
        Offer::Never(why) => e.child(sheet.text("never", &worded(&why), CONTEXT, t.ink2)),
        _ => e,
    }
}

/// The sign and the words of a part. How much is left out is said by us.
fn said(part: &Part) -> (&'static str, Cow<'_, str>) {
    match part {
        Part::Rest(n) => ("", tn!("first-morning.lines_stay", *n).into()),
        part => part.told(),
    }
}
/// Some lines of a difference. The sign says it without the color.
fn part(sheet: &Sheet, slot: &str, part: &Part) -> El {
    let t = &sheet.s.t;
    let (sign, words) = said(part);
    let (mark, ink, ground) = match part {
        Part::New(_) => (t.done.glyph, t.ink, Some(t.done.solid.alpha(0.14))),
        Part::Gone(_) => (t.blocked.glyph, t.ink2, Some(t.blocked.solid.alpha(0.12))),
        Part::Same(_) => (t.ink3, t.ink2, None),
        Part::Rest(_) => (t.ink3, t.ink3, None),
    };
    let e = row()
        .items_start()
        .child(txt(sign, CONTEXT, mark).w(SIGN).pl(4.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(sheet.text(slot, &words, CONTEXT, ink)),
        );
    match ground {
        Some(ground) => e.fill(ground),
        None => e,
    }
}

/// Where the person was typing when news took the question away: the keyboard is still there.
fn interrupted(s: &State, tight: bool) -> Option<El> {
    let t = &s.t;
    let (b, gone) = s.broken()?;
    let what = if gone {
        t!("inbox.the_question_you_were_on")
    } else {
        t!("inbox.your_reply_was_interrupted")
    };
    let hint = |keys, what: &str| {
        let words = row().gap(6.0).items_center().child(txt(what, META, t.ink3));
        words.children(caps(t, keys, false))
    };
    let mut keys = row()
        .gap(12.0)
        .pr(4.0)
        .child(hint(t!("inbox.esc"), t!("inbox.go_on")));
    let mut words = what.to_string();
    if !b.text.is_empty() {
        words += if gone {
            t!("inbox.copy_your_text_before_you")
        } else {
            t!("inbox.your_text_is_kept")
        };
        let copy = hint("cmd C", t!("inbox.copy"))
            .key("copy-reply")
            .role("button");
        keys = keys.child(
            copy.label(t!("inbox.copy"))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    tx.instant();
                    s.held_back(true, tx);
                }),
        );
    }
    let label = words.clone();
    let words = para(words, BODY, t.ink);
    let e = if tight || !b.text.is_empty() {
        field(t, col().gap(6.0).child(words).child(keys), true).py(8.0)
    } else {
        field(t, words, true).child(keys)
    };
    Some(e.role("status").label(label))
}

/// The same line where no other question took the place.
pub fn interrupted_alone(s: &State) -> Option<El> {
    let line = interrupted(s, true)?;
    let line = line
        .key("interrupted")
        .on_press(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.go_on();
        });
    Some(col().pt(14.0).child(line.w(300.0)))
}

/// From → to, with the machines.
fn route(sheet: &Sheet, a: &Ask, room: f32) -> El {
    let s = sheet.s;
    let t = &s.t;
    let side = |slot: &str, who: &str, more: &str| {
        let machine =
            s.db.agent(who)
                .map(|a| a.machine.as_str())
                .unwrap_or(t!("inbox.unknown_machine"));
        row()
            .gap(10.0)
            .items_center()
            .min_w(0.0)
            .shrink()
            .child(badge_sized(s, who, 28.0))
            .child(
                col()
                    .min_w(0.0)
                    .shrink()
                    .child(sheet.text(slot, who, MEDIUM, t.ink))
                    .child(
                        row()
                            .gap(5.0)
                            .items_center()
                            .min_w(0.0)
                            .children(crate::marks::known(machine, 12.0, t.ink3))
                            .child(sheet.text(
                                &format!("{slot}-machine"),
                                &format!("{machine}{more}"),
                                META,
                                t.ink3,
                            )),
                    ),
            )
    };
    // Two badges, the arrow and the gaps take 120.
    let (line, arrow) = if beside([(&a.from, MEDIUM), (&a.to, MEDIUM)], 120.0, room) {
        (row().gap(14.0).items_center(), &icons::RIGHT)
    } else {
        (col().gap(8.0).items_start(), &icons::ARROWDOWN)
    };
    line.mt(16.0)
        .child(side("giver", &a.from, ""))
        .child(ic(arrow, 16.0, t.ink3))
        .child(side("taker", &a.to, t!("inbox.waiting")))
}

fn access(sheet: &Sheet, a: &Ask, standalone: bool, tight: bool) -> El {
    let s = sheet.s;
    let t = &s.t;
    let now = s.access_of(a);
    if s.in_browser(a) {
        let time = t!("inbox.asked_for_then_it_ends", now = access_label(now));
        let e = sheet.text("access", &time, BODY, t.ink);
        return if standalone { e.mt(12.0) } else { e };
    }
    let parts = ACCESS
        .map(|m| {
            (
                None,
                access_label(m),
                m == now,
                Act::Access(a.id.clone(), m),
            )
        })
        .to_vec();
    let machine =
        s.db.agent(&a.from)
            .map(|a| a.machine.clone())
            .unwrap_or_default();
    let note = if standalone {
        t!("inbox.on_only_then_access_ends", machine = machine)
    } else {
        t!("inbox.then_it_ends_by_itself").into()
    };
    let e = if tight {
        col().gap(6.0).items_start()
    } else {
        row().gap(8.0).items_center()
    };
    let e = e
        .child(segments(t, t!("inbox.access_time"), parts))
        .child(sheet.text("access", &note, META, t.ink3));
    if standalone { e.mt(12.0) } else { e }
}

/// What the key may do, as the vault states it. Only a key we know nothing about shows its place.
fn scope<'a>(s: &'a State, a: &'a Ask) -> &'a str {
    let mut keys = s.db.vault.iter().filter(|c| c.name == a.collection);
    let found = keys.find_map(|c| c.keys.iter().find(|k| k.0 == a.key));
    found.map_or(a.collection.as_str(), |k| k.1.as_str())
}
fn rights(a: &Ask) -> impl Iterator<Item = String> {
    a.keys.iter().map(|k| match a.keys.len() {
        1 => worded(&k.right).into(),
        _ => format!("{}: {}", k.name, worded(&k.right)),
    })
}
const KEY_NAME: TextStyle = MONO.lh(20.0);
const KEY_SCOPE: TextStyle = META_M.lh(20.0);
/// `RAILWAY_TOKEN` starts with the logo of Railway.
fn logo_room(a: &Ask) -> f32 {
    zack_proto::mark::of(&a.key).map_or(0.0, |_| 22.0)
}
fn one_line(s: &State, a: &Ask, room: f32) -> bool {
    let taken = 112.0 + logo_room(a);
    beside([(&a.key, KEY_NAME), (scope(s, a), KEY_SCOPE)], taken, room)
}
fn key(sheet: &Sheet, a: &Ask, room: f32) -> El {
    let (s, t) = (sheet.s, &sheet.s.t);
    let first = if one_line(s, a, room) {
        row().gap(10.0).items_center()
    } else {
        col()
    };
    let rights = rights(a).enumerate();
    let name = sheet.text("key", &a.key, KEY_NAME, t.ink);
    let name = match crate::marks::known(&a.key, 16.0, t.ink2) {
        Some(logo) => row()
            .gap(6.0)
            .items_center()
            .min_w(0.0)
            .child(logo)
            .child(name),
        None => name,
    };
    col()
        .child(
            first
                .child(name)
                .child(sheet.text("scope", scope(s, a), KEY_SCOPE, t.ink2)),
        )
        .children(rights.map(|(n, r)| sheet.text(&format!("right-{n}"), &r, META, t.ink3)))
}
/// The height of the same.
fn key_high(s: &State, a: &Ask, room: f32) -> f32 {
    let width = room - 26.0 - names([t!("agents.key")].into_iter());
    let first = match one_line(s, a, room) {
        true => 20.0,
        false => high(&a.key, KEY_NAME, width - logo_room(a)) + high(scope(s, a), KEY_SCOPE, width),
    };
    first + rights(a).map(|r| high(&r, META, width)).sum::<f32>()
}
/// What stands before the facts where there is room for all of it.
fn told<'a>(sheet: &Sheet, a: &Ask, room: f32) -> Vec<(&'a str, El)> {
    let mut rows = vec![];
    if !a.key.is_empty() {
        rows.push((t!("agents.key"), key(sheet, a, room)));
        rows.push((t!("agents.access"), access(sheet, a, false, room < TIGHT)));
    }
    rows.extend(stand(sheet, a));
    rows
}
fn facts<'a>(sheet: &Sheet, a: &'a Ask, mut rows: Vec<(&'a str, El)>) -> Option<El> {
    let s = sheet.s;
    let t = &s.t;
    for (n, (name, value, more)) in a.facts.iter().enumerate() {
        let slot = format!("fact-{n}");
        let fact = if link(more) {
            let open = Act::OpenUrl(more.clone());
            let open = button(t, Kind::Secondary, None, value, "", open);
            // As high as a line of text, so the name of the row stands beside the middle of it.
            row().my(-4.0).child(open.key(format!("open-work-{n}")))
        } else {
            let more = (!more.is_empty())
                .then(|| sheet.text(&format!("{slot}-more"), &whole(s, more), META, t.ink3));
            col()
                .child(sheet.text(&slot, value, BODY, t.ink))
                .children(more)
        };
        rows.push((name, fact));
    }
    (!rows.is_empty()).then(|| table(t, rows))
}
/// Whether a fact is a button that opens this.
fn link(more: &str) -> bool {
    more.starts_with("https://")
}
/// What the agent did and what comes next.
fn stood<'a>(s: &'a State, a: &Ask) -> impl Iterator<Item = (&'static str, &'a str)> {
    let stand = s.db.issue(&a.issue).and_then(|i| i.stand.as_ref());
    let both = stand.map(|x| [(t!("model.done"), &*x.done), (t!("inbox.next"), &*x.next)]);
    both.into_iter()
        .flatten()
        .filter(|(_, text)| !text.is_empty())
}
fn stand(sheet: &Sheet, a: &Ask) -> Vec<(&'static str, El)> {
    stood(sheet.s, a)
        .map(|(k, text)| (k, sheet.text(k, text, BODY, sheet.s.t.ink)))
        .collect()
}
/// The same two in a low window, below the answers.
fn progress(sheet: &Sheet, a: &Ask) -> Option<El> {
    let rows = stand(sheet, a);
    (!rows.is_empty()).then(|| table(&sheet.s.t, rows))
}
/// The width of the names in a table.
fn names<'a>(mut all: impl Iterator<Item = &'a str>) -> f32 {
    if all.any(|k| k.len() > 10) {
        92.0
    } else {
        76.0
    }
}
fn table(t: &Tokens, rows: Vec<(&str, El)>) -> El {
    let names = names(rows.iter().map(|r| r.0));
    col()
        .mt(16.0)
        .radius(8.0)
        .border(1.0, t.line)
        .children(rows.into_iter().enumerate().map(|(n, (k, v))| {
            let e = row().px(12.0).py(9.5).child(
                row()
                    .w(names)
                    .h(if k == t!("agents.access") { 28.0 } else { 20.0 })
                    .items_center()
                    .child(txt(k, BODY, t.ink3)),
            );
            let e = e.child(v.grow(1.0).min_w(0.0).shrink());
            if n > 0 {
                e.border_sides([1.0, 0.0, 0.0, 0.0], t.line)
            } else {
                e
            }
        }))
}

/// How high an answer is at least, and the space to the next.
fn step(fit: Fit) -> (f32, f32) {
    if fit.short { (32.0, 4.0) } else { (40.0, 6.0) }
}

/// Label left and note right. If they do not fit, the note moves under the label.
fn pair(
    sheet: &Sheet,
    slot: &str,
    label: (&str, TextStyle, Color),
    note: (&str, TextStyle, Color),
    room: f32,
) -> El {
    let text = |slot: &str, x: (&str, TextStyle, Color)| sheet.text(slot, x.0, x.1, x.2);
    let left = text(slot, label);
    let right = (!note.0.is_empty()).then(|| text(&format!("{slot}-note"), note));
    if right.is_some() && beside([(label.0, label.1), (note.0, note.1)], 10.0, room) {
        row().items_center().child(left).child(gap())
    } else {
        col().py(PAD).child(left)
    }
    .children(right)
    .grow(1.0)
    .min_w(0.0)
    .shrink()
}

/// Why the answers of this question are not offered here.
fn unread(s: &State, a: &Ask) -> Option<Cow<'static, str>> {
    let why = if s.hides(a) { HIDDEN } else { TOO_SMALL };
    s.cut(a).then(|| worded(why))
}
/// One answer as it stands on the card.
struct Answer {
    label: String,
    note: String,
    filled: bool,
    /// Nothing is picked yet, so it does nothing.
    dim: bool,
}
fn answers(s: &State, a: &Ask) -> Vec<Answer> {
    let cut = s.cut(a);
    let picked = a.keys.iter().filter(|k| k.on).count();
    let time = access_label(s.access_of(a));
    let all = s.offered(a).into_iter().enumerate().map(|(n, o)| {
        let first = n == 0 && !cut;
        let (label, note) = if cut {
            (o.label, String::new())
        } else if first && s.in_browser(a) {
            (
                t!("inbox.release_in_browser").into(),
                t!("inbox.opens_the_decision_page").into(),
            )
        } else if a.kind == AskKind::Keys {
            let starts = t!("sync.starts_now", to = a.from);
            match (n, picked) {
                (0, 0) => (t!("inbox.select_a_key").into(), String::new()),
                (0, 1) => (t!("inbox.approve_1_key_for", time = time), starts),
                (0, k) => (t!("inbox.approve_keys_for", k = k, time = time), starts),
                _ => (
                    o.label,
                    t!("inbox.stays_blocked", issue = s.db.called(&a.issue)),
                ),
            }
        } else if first && a.kind == AskKind::Handoff && !a.key.is_empty() {
            // The recommended answer repeats the time picked above, so Enter holds no surprise.
            (t!("inbox.for", label = o.label, time = time), o.note)
        } else {
            (o.label, o.note)
        };
        // Measured and read out as it is drawn.
        Answer {
            label: spelled(&label).into(),
            note: spelled(&note).into(),
            filled: n == 0 && (cut || a.kind != AskKind::Multi),
            dim: first && a.kind == AskKind::Keys && !s.in_browser(a) && picked == 0,
        }
    });
    all.collect()
}

/// One answer: key cap, label, consequence. `by_number`: Enter only reads on here.
fn option(sheet: &Sheet, n: usize, a: &Answer, fit: Fit, by_number: bool, act: Act) -> El {
    let s = sheet.s;
    let t = &s.t;
    let mut e = row()
        .min_h(step(fit).0)
        .pl(11.0)
        .pr(13.0)
        .gap(10.0)
        .items_center()
        .radius(8.0);
    let (ink, sub) = if a.filled {
        (t.on, t.on2)
    } else {
        (t.ink, t.ink3)
    };
    e = if a.filled {
        e.pr(10.0)
            .fill(t.accent.solid)
            .hover_fill(t.accent.hover)
            .held(t.accent.solid)
    } else {
        e.fill(t.control)
            .border(1.0, t.line2)
            .hover_fill(t.hover)
            .held(t.pressed)
    };
    e = e
        .child(cap(t, [Cap::T(&(n + 1).to_string())], a.filled))
        .child(pair(
            sheet,
            &format!("option-{n}"),
            (&a.label, MEDIUM, ink),
            (&a.note, if a.filled { META_M } else { META }, sub),
            fit.room - OPTION,
        ));
    if a.filled && !by_number {
        e = e.child(cap(t, [Cap::I(&icons::REPLY)], true));
    }
    let name = if a.note.is_empty() {
        a.label.clone()
    } else {
        format!("{}. {}", a.label, a.note)
    };
    let e = if a.dim { e.opacity(0.45) } else { e };
    focusable(
        e.key(format!("option-{}", n + 1))
            .role("button")
            .label(name)
            .on_press(on(act)),
        t,
    )
}
fn options(sheet: &Sheet, a: &Ask, fit: Fit) -> El {
    let s = sheet.s;
    let why = unread(s, a);
    let all = answers(s, a).into_iter().enumerate();
    let by_number = s.unread() || s.paged(a);
    col()
        .mt(18.0)
        .gap(step(fit).1)
        .children(why.map(|x| para(x, CONTEXT, s.t.ink2).wrap_anywhere()))
        .children(
            all.map(|(n, x)| option(sheet, n, &x, fit, by_number, Act::Choose(a.id.clone(), n))),
        )
}

fn keys(sheet: &Sheet, a: &Ask, room: f32) -> El {
    let s = sheet.s;
    let t = &s.t;
    col()
        .mt(18.0)
        .radius(8.0)
        .border(1.0, t.line)
        .children(a.keys.iter().enumerate().map(|(n, k)| {
            let mut e = row().min_h(40.0).px(12.0).gap(10.0).items_center();
            if n > 0 {
                e = e.border_sides([1.0, 0.0, 0.0, 0.0], t.line);
            }
            // All keys of a request are released together, so there is nothing to tick.
            let whole = s.in_browser(a);
            let e = if whole { e } else { e.child(checkbox(t, k.on)) };
            let logo = crate::marks::known(&k.name, 16.0, t.ink2);
            let room = room - logo.as_ref().map_or(54.0, |_| 80.0);
            let e = e.children(logo).child(pair(
                sheet,
                &format!("key-{n}"),
                (&k.name, MONO, t.ink),
                (&worded(&k.right), META, t.ink3),
                room,
            ));
            if whole {
                return e;
            }
            focusable(
                e.hover_fill(t.hover)
                    .role("checkbox")
                    .checked(k.on)
                    .label(format!("{}, {}", k.name, worded(&k.right)))
                    .on_press(on(Act::TickKey(a.id.clone(), n))),
                t,
            )
        }))
}

fn ticks(sheet: &Sheet, a: &Ask, fit: Fit) -> El {
    let s = sheet.s;
    let t = &s.t;
    col()
        .mt(18.0)
        .gap(step(fit).1)
        .children(a.opts.iter().enumerate().map(|(n, o)| {
            let mut e = row()
                .min_h(step(fit).0)
                .pl(11.0)
                .pr(13.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .held(t.pressed);
            e = if o.on {
                e.fill(t.accent.tint).border(1.0, t.accent.mark)
            } else {
                e.fill(t.control).border(1.0, t.line2).hover_fill(t.hover)
            };
            let e = e
                .child(cap(t, [Cap::T(&(n + 1).to_string())], false))
                .child(checkbox(t, o.on))
                .child(pair(
                    sheet,
                    &format!("option-{n}"),
                    (&o.label, MEDIUM, t.ink),
                    (&o.note, META, t.ink3),
                    fit.room - TICKS,
                ));
            let e = e
                .key(format!("option-{}", n + 1))
                .role("checkbox")
                .checked(o.on)
                .label(format!("{}, {}", o.label, o.note));
            focusable(e.on_press(on(Act::Tick(a.id.clone(), n))), t)
        }))
}
fn confirm(s: &State, a: &Ask, room: f32) -> El {
    let t = &s.t;
    let on_: Vec<&str> = a
        .opts
        .iter()
        .filter(|o| o.on)
        .map(|o| o.label.as_str())
        .collect();
    let takes = a.pick.takes(on_.len());
    let label = if !takes {
        worded(&a.pick.says()).into_owned()
    } else {
        // They stand above in full. A name that does not fit is not repeated here.
        let names = t!("inbox.confirm", join = on_.join(", "));
        if beside([(&names, MEDIUM), ("", MEDIUM)], 60.0, room) {
            names
        } else {
            t!("inbox.confirm_answers", on = on_.len())
        }
    };
    let b = button(
        t,
        Kind::Primary,
        None,
        &label,
        // Until all of it was in sight, Enter reads on.
        if s.unread() || s.paged(a) { "" } else { "ret" },
        Act::Choose(a.id.clone(), 0),
    )
    .h(36.0)
    .px(14.0)
    .radius(8.0);
    row()
        .mt(12.0)
        .child(if takes { b } else { b.opacity(0.45) })
        .child(el())
}
