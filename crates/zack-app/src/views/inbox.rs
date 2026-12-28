//! Inbox: open questions on the left, one full decision on the right.
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::{ACCESS, Act, State, access_label};
use rune::text::measure;
use rune::{Color, El, TextEdit, TextStyle, Tx, col, el, row, text_input};
use zack_proto::card::Offer;

const CARD: f32 = 592.0;
/// Below this the access times no longer have room for their note beside them.
const TIGHT: f32 = 490.0;

/// Whether these stand side by side in `room`, with `more` for what is between them. Otherwise they
/// stand below each other. No line of a card holds this many bytes, so longer text is not measured.
fn beside(texts: [(&str, TextStyle); 2], more: f32, room: f32) -> bool {
    let wide = |(s, style): (&str, TextStyle)| measure(s, &[], style, None).0.ceil();
    texts.iter().all(|t| t.0.len() < 400 && !t.0.contains('\n'))
        && texts.into_iter().map(wide).sum::<f32>() + more <= room
}

pub fn view(s: &State, width: f32) -> El {
    // Room inside the card: the window less sidebar, list, page margin and card padding.
    let side = if s.mini { 52.0 } else { 220.0 };
    let room = (width - side - 10.0 - 341.0 - 64.0).min(CARD) - 50.0;
    let t = &s.t;
    let d = &s.db;
    let mut list = pane("inbox-list")
        .w(341.0)
        .pt(4.0)
        .pb(8.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.line)
        .role("listbox")
        .label("Inbox")
        .child(group(s, "Needs you", d.inbox.len(), None));
    for a in &d.inbox {
        list = list.child(entry(s, &a.id, &a.from, &a.q, &a.issue, &a.at, false));
    }
    if d.inbox.is_empty() {
        list = list.child(txt("All answered.", BODY, t.ink3).px(16.0).pt(6.0).pb(14.0));
    }
    list = list.child(group(s, "Handled", d.quiet.len(), Some(s.fold_quiet)).mt(8.0));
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
        (Some(a), _) => decision(s, a, room),
        (_, Some(q)) => receipt(s, q),
        _ => {
            let n = d.working().count();
            let body = match n {
                0 => "A question shows up here the moment an agent needs you.".into(),
                1 => "1 agent is working. A question shows up here the moment it stops.".into(),
                n => format!(
                    "{n} agents are working. A question shows up here the moment one of them stops."
                ),
            };
            let line = interrupted_alone(s);
            empty(t, "Nobody is waiting for you", &body, line)
        }
    };
    let key = s.item.clone().unwrap_or_default();
    let page = row().grow(1.0).min_h(0.0);
    let pane = scroll(&format!("card-{key}"))
        .fill(t.recess)
        .px(32.0)
        .pt(32.0)
        .pb(24.0)
        .items_center()
        .child(body);
    page.child(list).child(s.frame(pane))
}

fn group(s: &State, name: &str, n: usize, folded: Option<bool>) -> El {
    let t = &s.t;
    let mut e = row()
        .h(32.0)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .child(txt(name, MEDIUM, t.ink2))
        .child(txt(n.to_string(), num(BODY), t.ink3))
        .child(gap());
    if let Some(f) = folded {
        let e2 = e.child(ic(
            if f { &icons::CHEV } else { &icons::DOWN },
            12.0,
            t.ink3,
        ));
        e = focusable(
            e2.role("button")
                .label(format!("Handled, {n}"))
                .expanded(!f)
                .on_press(on(Act::FoldQuiet)),
            t,
        );
    }
    e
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
        e = e.fill(t.cursor).child(tick(t));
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
        format!("{issue}, {}", s.db.name(from))
    };
    e.child(badge(s, from))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .w(0.0)
                .child(para(whole(s, q), style, ink).wrap_anywhere())
                .child(cut(who, META.lh(20.0), t.ink3)),
        )
        .child(txt(at, num(META).lh(20.0), t.ink3))
        .key(format!("item-{id}"))
        .role("option")
        .label(q)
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
        .px(12.0)
        .py(10.0)
        .gap(4.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], s.t.line)
}

fn receipt(s: &State, q: &Quiet) -> El {
    let t = &s.t;
    let at = match q.at.as_str() {
        "" | "now" => q.at.clone(),
        at => format!("{at} ago"),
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
                .child(txt(s.db.name(&q.from), MEDIUM, t.ink))
                .child(txt(at, num(BODY), t.ink3)),
        )
        .child(para(&q.q, QUESTION, t.ink).wrap_anywhere().mt(14.0).mb(6.0))
        .child(para(&q.text, CONTEXT, t.ink2).wrap_anywhere())
        .child(row().mt(16.0).child(issue_chip(s, &q.issue, true)));
    let b = |i, l: &str, k: &str, a| button(t, Kind::Quiet, Some(i), l, k, a);
    surface(s)
        .child(body)
        .child(footer(s).child(match q.receipt {
            Receipt::Key => b(&icons::KEY, "Open Vault", "", Act::OpenVault),
            Receipt::Undo if s.can_undo() => b(&icons::UNDO, "Undo", "Z", Act::Undo { sure: true }),
            _ => b(&icons::X, "Dismiss", "E", Act::Dismiss(q.id.clone())),
        }))
}

fn decision(s: &State, a: &Ask, room: f32) -> El {
    let t = &s.t;
    let tight = room < TIGHT;
    let verb = match a.kind {
        AskKind::Handoff => "hands over",
        AskKind::Keys => "asks for keys",
        AskKind::Proposal => "suggests",
        _ => "asks",
    };
    let ago = match a.at.as_str() {
        "" => verb.to_string(),
        "now" => format!("{verb}, just now"),
        at => format!("{verb}, {at} ago"),
    };
    let mut body = col()
        .px(24.0)
        .pt(20.0)
        .pb(24.0)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(badge(s, &a.from))
                .child(s.text("from", s.db.name(&a.from), MEDIUM, t.ink))
                .child(txt(ago, num(BODY), t.ink3))
                .child(gap())
                .child(issue_chip(s, &a.issue, false)),
        )
        .child(
            s.watch(
                a,
                col().child(
                    s.text("question", &whole(s, &a.q), QUESTION, t.ink)
                        .role("heading"),
                ),
            )
            .mt(14.0)
            .mb(6.0),
        )
        .child(match &a.suggested {
            Some(x) => changes(s, x, room),
            None => s.text("context", &whole(s, &a.cx), CONTEXT, t.ink2),
        });
    body = match a.kind {
        AskKind::Handoff => body
            .child(route(s, a))
            .child(facts(s, a, room))
            .child(options(s, a, room)),
        AskKind::Keys => body
            .child(keys(s, a, room))
            .child(access(s, a, true, tight))
            .child(options(s, a, room)),
        AskKind::Multi if !s.cut(a) => body.child(ticks(s, a, room)).child(confirm(s, a, room)),
        _ => body.child(options(s, a, room)),
    };
    let none = TextEdit::default();
    let edit = s.reply.get(&a.id).unwrap_or(&none);
    let (card, sent) = (s.card(a), a.id.clone());
    let input = text_input(edit, BODY)
        .key("reply")
        .label("Answer in your own words")
        .placeholder("Or answer in your own words", t.ink3)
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
    let card = |body: El| surface(s).role("article").label("Decision").child(body);
    let suggests = a.kind == AskKind::Proposal;
    let line = interrupted(s, tight).map(|e| {
        e.key("interrupted")
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.go_on();
                if !suggests {
                    tx.focus_when_shown("reply", false);
                }
            })
    });
    if suggests {
        // It takes no words of one's own, but the keyboard can still be with an older reply.
        return sheen(t, card(body.children(line.map(|e| e.mt(12.0)))));
    }
    let input = line.unwrap_or_else(|| {
        field(t, input, focused).child(cap(t, Cap::T(if focused { "Enter" } else { "R" }), false))
    });
    body = body.child(input.mt(12.0));
    let mut foot = footer(s)
        .child(
            button(
                t,
                Kind::Quiet,
                Some(&icons::CLOCK),
                "Snooze",
                "H",
                Act::SnoozeMenu(a.id.clone()),
            )
            .key("snooze"),
        )
        .child(button(
            t,
            Kind::Quiet,
            Some(&icons::X),
            "Dismiss",
            "E",
            Act::Dismiss(a.id.clone()),
        ))
        .child(gap());
    if let Some(i) = s.db.issue(&a.issue).filter(|i| !i.blocks.is_empty()) {
        foot = foot.child(
            s.text(
                "unblocks",
                &format!("Unblocks {}", i.blocks.join(", ")),
                META,
                t.ink3,
            )
            .pr(10.0),
        );
    }
    sheen(t, card(body).child(foot))
}

/// Every change with what it replaces, each on its own, so no text can pass for another field. Then
/// why it cannot be approved here, if that is so.
fn changes(s: &State, x: &Suggested, room: f32) -> El {
    let t = &s.t;
    let shown = x.card.shown(x.full);
    let more = x.card.lines.len() - shown.len();
    let mut e = col().gap(10.0).mt(8.0);
    for (n, l) in shown.iter().enumerate() {
        let name = s.text(&format!("field-{n}"), &l.field, META, t.ink3);
        let arrow = || ic(&icons::RIGHT, 12.0, t.ink3);
        let after = s.text(&format!("after-{n}"), &l.after, CONTEXT, t.ink);
        let value = match &l.before {
            None => after,
            Some(b) => {
                let before = s.text(&format!("before-{n}"), b, CONTEXT, t.ink3);
                if beside([(b, CONTEXT), (&l.after, CONTEXT)], 28.0, room) {
                    row().gap(8.0).items_center()
                } else {
                    col().gap(4.0)
                }
                .child(before)
                .child(arrow())
                .child(after)
            }
        };
        e = e.child(col().child(name).child(value));
    }
    if more > 0 {
        e = e.child(s.text("more", &format!("{more} more fields"), META, t.ink3));
    }
    match x.offer() {
        Offer::Never(why) => e.child(s.text("never", &why, CONTEXT, t.ink2)),
        _ => e,
    }
}

/// Where the person was typing when news took the question away: the keyboard is still there.
fn interrupted(s: &State, tight: bool) -> Option<El> {
    let t = &s.t;
    let (b, gone) = s.broken()?;
    let what = if gone {
        "The question you were on is closed."
    } else {
        "Your reply was interrupted."
    };
    let hint = |keys, what: &str| {
        let caps = row().gap(6.0).items_center().children(caps(t, keys));
        caps.child(txt(what, META, t.ink3))
    };
    let mut keys = row().gap(12.0).pr(4.0).child(hint("Esc", "Go on"));
    let mut words = what.to_string();
    if !b.text.is_empty() {
        words += if gone {
            " Copy your text before you go on."
        } else {
            " Your text is kept."
        };
        let copy = hint("copy", "Copy").key("copy-reply").role("button");
        keys = keys.child(
            copy.label("Copy")
                .on_press(|s: &mut State, tx: &mut Tx| s.held_back(true, tx)),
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
        .on_press(|s: &mut State, _: &mut Tx| s.go_on());
    Some(col().pt(14.0).child(line.w(300.0)))
}

/// From → to, with the machines.
fn route(s: &State, a: &Ask) -> El {
    let t = &s.t;
    let side = |slot: &str, who: &str, more: &str| {
        let machine =
            s.db.agent(who)
                .map(|a| a.machine.as_str())
                .unwrap_or("Unknown machine");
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
                    .child(s.text(slot, who, MEDIUM, t.ink))
                    .child(s.text(
                        &format!("{slot}-machine"),
                        &format!("{machine}{more}"),
                        META,
                        t.ink3,
                    )),
            )
    };
    row()
        .mt(16.0)
        .gap(14.0)
        .items_center()
        .child(side("giver", &a.from, ""))
        .child(ic(&icons::RIGHT, 16.0, t.ink3))
        .child(side("taker", &a.to, ", waiting"))
}

fn access(s: &State, a: &Ask, standalone: bool, tight: bool) -> El {
    let t = &s.t;
    let now = s.access_of(a);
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
        format!("on {machine} only, then access ends")
    } else {
        "then it ends by itself".into()
    };
    let e = if tight {
        col().gap(6.0).items_start()
    } else {
        row().gap(8.0).items_center()
    };
    let e = e
        .child(segment(t, "Access time", parts))
        .child(s.text("access", &note, META, t.ink3));
    if standalone { e.mt(12.0) } else { e }
}

fn facts(s: &State, a: &Ask, room: f32) -> El {
    let t = &s.t;
    let stand =
        s.db.issue(&a.issue)
            .and_then(|i| i.stand.clone())
            .unwrap_or_default();
    let mut rows: Vec<(&str, El)> = vec![];
    if !a.key.is_empty() {
        // What the key may do, as the vault states it. Only a key we know nothing about shows its place.
        let scope =
            s.db.vault
                .iter()
                .filter(|c| c.name == a.collection)
                .flat_map(|c| &c.keys)
                .find(|k| k.0 == a.key)
                .map_or(a.collection.as_str(), |k| k.1.as_str());
        let (name, what) = (MONO.lh(20.0), META_M.lh(20.0));
        let first = if beside([(&a.key, name), (scope, what)], 112.0, room) {
            row().gap(10.0).items_center()
        } else {
            col()
        };
        let key = col()
            .child(
                first
                    .child(s.text("key", &a.key, name, t.ink))
                    .child(s.text("scope", scope, what, t.ink2)),
            )
            .child(s.text("value", "Value stays in the vault", META, t.ink3));
        rows.push(("Key", key));
        rows.push(("Access", access(s, a, false, room < TIGHT)));
    }
    let line = |slot: &str, x: &str| s.text(slot, x, BODY, t.ink);
    if !stand.done.is_empty() {
        rows.push(("Done", line("done", &stand.done)));
    }
    if !stand.next.is_empty() {
        rows.push(("Next", line("next", &stand.next)));
    }
    col()
        .mt(16.0)
        .radius(8.0)
        .border(1.0, t.line)
        .children(rows.into_iter().enumerate().map(|(n, (k, v))| {
            let e = row().px(12.0).py(9.5).child(
                row()
                    .w(76.0)
                    .h(if k == "Access" { 28.0 } else { 20.0 })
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

/// Label left and note right. If they do not fit, the note moves under the label.
fn pair(
    s: &State,
    slot: &str,
    label: (&str, TextStyle, Color),
    note: (&str, TextStyle, Color),
    room: f32,
) -> El {
    let text = |slot: &str, x: (&str, TextStyle, Color)| s.text(slot, x.0, x.1, x.2);
    let left = text(slot, label);
    let right = (!note.0.is_empty()).then(|| text(&format!("{slot}-note"), note));
    if right.is_some() && beside([(label.0, label.1), (note.0, note.1)], 10.0, room) {
        row().items_center().child(left).child(gap())
    } else {
        col().py(8.0).child(left)
    }
    .children(right)
    .grow(1.0)
    .min_w(0.0)
    .shrink()
}

/// One answer: key cap, label, consequence.
fn option(s: &State, n: usize, [label, note]: [&str; 2], filled: bool, room: f32, act: Act) -> El {
    let t = &s.t;
    let mut e = row()
        .min_h(40.0)
        .pl(11.0)
        .pr(13.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .press_scale(0.98);
    let (ink, sub) = if filled {
        (t.on, t.on2)
    } else {
        (t.ink, t.ink3)
    };
    e = if filled {
        e.pr(10.0).fill(t.accent.solid).hover_fill(t.accent.hover)
    } else {
        e.fill(t.control).border(1.0, t.line2).hover_fill(t.hover)
    };
    e = e
        .child(cap(t, Cap::T(&(n + 1).to_string()), filled))
        .child(pair(
            s,
            &format!("option-{n}"),
            (label, MEDIUM, ink),
            (note, if filled { META_M } else { META }, sub),
            room - 84.0,
        ));
    if filled {
        e = e.child(cap(t, Cap::I(&icons::REPLY), true));
    }
    let name = if note.is_empty() {
        label.to_string()
    } else {
        format!("{label}. {note}")
    };
    focusable(
        e.key(format!("option-{}", n + 1))
            .role("button")
            .label(name)
            .on_press(on(act)),
        t,
    )
}
fn options(s: &State, a: &Ask, room: f32) -> El {
    if s.cut(a) {
        let why = "This window is too small to show all of it.";
        let left = s.offered(a).into_iter().enumerate().map(|(n, o)| {
            let act = Act::Choose(a.id.clone(), n);
            option(s, n, [&o.label, ""], n == 0, room, act)
        });
        let why = para(why, CONTEXT, s.t.ink2).wrap_anywhere();
        return col().mt(18.0).gap(6.0).child(why).children(left);
    }
    let picked = a.keys.iter().filter(|k| k.on).count();
    let time = access_label(s.access_of(a));
    col()
        .mt(18.0)
        .gap(6.0)
        .children(a.opts.iter().enumerate().map(|(n, o)| {
            let act = Act::Choose(a.id.clone(), n);
            if a.kind == AskKind::Keys {
                let blocked = format!("{} stays blocked", a.issue);
                return match (n, picked) {
                    (0, 0) => option(s, 0, ["Select a key", ""], true, room, act).opacity(0.45),
                    (0, 1) => option(
                        s,
                        0,
                        [
                            &format!("Approve 1 key for {time}"),
                            &format!("{} starts now", a.from),
                        ],
                        true,
                        room,
                        act,
                    ),
                    (0, k) => option(
                        s,
                        0,
                        [
                            &format!("Approve {k} keys for {time}"),
                            &format!("{} starts now", a.from),
                        ],
                        true,
                        room,
                        act,
                    ),
                    _ => option(s, n, [&o.label, &blocked], false, room, act),
                };
            }
            // The recommended answer repeats the time picked above, so Enter holds no surprise.
            if a.kind == AskKind::Handoff && n == 0 && !a.key.is_empty() {
                let label = format!("{} for {time}", o.label);
                return option(s, n, [&label, &o.note], true, room, act);
            }
            option(s, n, [&o.label, &o.note], n == 0, room, act)
        }))
}

fn keys(s: &State, a: &Ask, room: f32) -> El {
    let t = &s.t;
    col()
        .mt(18.0)
        .radius(8.0)
        .border(1.0, t.line)
        .children(a.keys.iter().enumerate().map(|(n, k)| {
            let mut e = row()
                .min_h(40.0)
                .px(12.0)
                .gap(10.0)
                .items_center()
                .hover_fill(t.hover);
            if n > 0 {
                e = e.border_sides([1.0, 0.0, 0.0, 0.0], t.line);
            }
            let e = e.child(checkbox(t, k.on)).child(pair(
                s,
                &format!("key-{n}"),
                (&k.name, MONO, t.ink),
                (&k.right, META, t.ink3),
                room - 54.0,
            ));
            focusable(
                e.role("checkbox")
                    .checked(k.on)
                    .label(format!("{}, {}", k.name, k.right))
                    .on_press(on(Act::TickKey(a.id.clone(), n))),
                t,
            )
        }))
}

fn ticks(s: &State, a: &Ask, room: f32) -> El {
    let t = &s.t;
    col()
        .mt(18.0)
        .gap(6.0)
        .children(a.opts.iter().enumerate().map(|(n, o)| {
            let mut e = row()
                .min_h(40.0)
                .pl(11.0)
                .pr(13.0)
                .gap(10.0)
                .items_center()
                .radius(8.0)
                .press_scale(0.98);
            e = if o.on {
                e.fill(t.accent.tint).border(1.0, t.accent.mark)
            } else {
                e.fill(t.control).border(1.0, t.line2).hover_fill(t.hover)
            };
            let e = e
                .child(cap(t, Cap::T(&(n + 1).to_string()), false))
                .child(checkbox(t, o.on))
                .child(pair(
                    s,
                    &format!("option-{n}"),
                    (&o.label, MEDIUM, t.ink),
                    (&o.note, META, t.ink3),
                    room - 80.0,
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
    let label = if on_.is_empty() {
        "Pick at least one".into()
    } else {
        // They stand above in full. A name that does not fit is not repeated here.
        let names = format!("Confirm {}", on_.join(", "));
        if beside([(&names, MEDIUM), ("", MEDIUM)], 60.0, room) {
            names
        } else {
            format!("Confirm {} answers", on_.len())
        }
    };
    let b = button(
        t,
        Kind::Primary,
        None,
        &label,
        "ret",
        Act::Choose(a.id.clone(), 0),
    )
    .h(36.0)
    .px(14.0)
    .radius(8.0);
    row()
        .mt(12.0)
        .child(if on_.is_empty() { b.opacity(0.45) } else { b })
        .child(el())
}
