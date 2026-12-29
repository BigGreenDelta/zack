//! Issue inspector, 480 wide, over the list.
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::{Act, Looked, Prop, State};
use crate::theme::Tokens;
use rune::{Align, Color, El, Icon, Side as Edge, col, el, row, text_input};
use zack_i18n::worded;
use zack_proto::{StepKind, TalkReadOutput, TalkStep};

pub fn view(s: &State) -> El {
    let t = &s.t;
    let Some(i) = s.open.as_ref().and_then(|id| s.db.issue(id)) else {
        return el();
    };
    let mut head = head(t)
        .child(number(t, i, BODY, t.ink3))
        .children(lock(t, i.private));
    if let Some((n, st)) = i.pr {
        head = head.child(pr_chip(t, n, st, true));
    }
    let archive = Act::Archive(i.id.clone());
    let head = head
        .child(gap())
        .children(
            (!i.draft).then(|| icon_button(t, &icons::ARCHIVE, t!("actions.archive"), archive)),
        )
        .child(icon_button(
            t,
            &icons::LINK,
            t!("actions.copy_link"),
            Act::CopyLink(i.id.clone()),
        ))
        .child(icon_button(
            t,
            &icons::X,
            t!("contacts.close_esc"),
            Act::Close,
        ));
    let commit = |s: &mut State, tx: &mut rune::Tx| {
        tx.instant();
        s.pointer = false;
        s.commit_inspector();
        tx.blur();
    };
    let title = text_input(&s.title_edit, QUESTION)
        .key("issue-title")
        .label(t!("inspector.title"))
        .placeholder(t!("inspector.title"), t.ink3)
        .color(t.ink)
        .wrap()
        .on_edit(|s: &mut State| &mut s.title_edit)
        .on_submit(commit);
    let mut body = scroll(&format!("inspector-{}", i.lasting()))
        .px(24.0)
        .pt(20.0)
        .pb(24.0)
        .child(title);
    if i.draft {
        body = body.child(
            row()
                .mt(12.0)
                .pl(12.0)
                .pr(6.0)
                .py(6.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .border(1.0, t.idle)
                .border_dash(3.0, 3.0)
                .child(
                    cut(
                        t!("inspector.draft_by", who = s.db.name(&i.who)),
                        BODY,
                        t.ink,
                    )
                    .grow(1.0),
                )
                .child(button(
                    t,
                    Kind::Quiet,
                    None,
                    t!("inspector.discard"),
                    "",
                    Act::Discard(i.id.clone()),
                ))
                .child(button(
                    t,
                    Kind::Primary,
                    None,
                    t!("actions.approve"),
                    "",
                    Act::Approve(i.id.clone()),
                )),
        );
    }
    body = body.child(props(s, i));
    if let Some(x) = &i.stand {
        body = body.child(stand(s, x, true).mt(16.0));
    }
    if let Some(e) = proof(s, i) {
        body = body.child(e.mt(16.0));
    }
    body = body.child(
        text_input(&s.desc_edit, CONTEXT)
            .key("issue-desc")
            .label(t!("inspector.description"))
            .placeholder(t!("inspector.add_details"), t.ink3)
            .color(t.ink)
            .wrap()
            .return_inserts_newline(true)
            .on_edit(|s: &mut State| &mut s.desc_edit)
            .mt(18.0),
    );
    let subs: Vec<&Issue> = i.subs.iter().filter_map(|x| s.db.issue(x)).collect();
    if !subs.is_empty() {
        let done = subs.iter().filter(|x| x.st == St::Done).count();
        body = body.child(
            section(
                s,
                t!("inspector.sub_issues"),
                &t!("inspector.of", done = done, subs = subs.len()),
            )
            .children(subs.iter().map(|x| {
                line(s, &x.id)
                    .child(issue_ring(t, x))
                    .child(number(t, x, BODY, t.ink3))
                    .child(cut(&x.title, BODY, t.ink))
                    .child(gap())
                    .child(badge(s, &x.who))
            })),
        );
    }
    let by = s.db.blockers(&i.id);
    if !by.is_empty() || !i.blocks.is_empty() {
        let rel = |g: &'static Icon, l: &str, x: &Issue| {
            line(s, &x.id)
                .child(
                    row()
                        .w(88.0)
                        .gap(6.0)
                        .items_center()
                        .child(ic(g, 14.0, t.ink3))
                        .child(txt(l, BODY, t.ink3)),
                )
                .child(issue_ring(t, x))
                .child(number(t, x, BODY, t.ink3))
                .child(cut(&x.title, BODY, t.ink))
        };
        body = body.child(
            section(s, t!("inspector.relations"), "")
                .children(
                    by.into_iter()
                        .map(|x| rel(&icons::BLOCK, t!("inspector.blocked_by"), x)),
                )
                .children(
                    i.blocks
                        .iter()
                        .filter_map(|x| s.db.issue(x))
                        .map(|x| rel(&icons::RIGHT, t!("inspector.blocks"), x)),
                ),
        );
    }
    if let Some(talk) = &s.talk {
        body = body.child(conversation(s, talk));
    }
    body = body.child(activity(s, i));
    let input = text_input(&s.comment, BODY)
        .key("comment")
        .label(t!("inspector.comment"))
        .placeholder(t!("inspector.comment_or_an_agent_to"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.comment)
        .on_input_change(|s: &mut State, _| s.mention = Some(0))
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            s.pointer = false;
            s.run(Act::Comment, tx);
        });
    let input = field(t, lines(input, 160.0), s.comment.focused);
    let foot = col()
        .px(16.0)
        .pt(10.0)
        .pb(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
        .child(input.py(7.0).children(caps(t, "cmd ret", false)));
    let foot = foot.children(mentions(s));
    let label = format!("{} {}", i.number(), i.title);
    drawer(s, "inspector", label, [head, body, foot])
}
/// People and agents for the "@" in the comment.
fn mentions(s: &State) -> Option<El> {
    let t = &s.t;
    let (_, who) = s.mentions()?;
    let rows = who.into_iter().enumerate().map(|(n, w)| {
        let e = row().h(32.0).px(8.0).gap(10.0).items_center().radius(6.0);
        let e = if Some(n) == s.mention {
            e.fill(t.selected)
        } else {
            e.hover_fill(t.hover)
        };
        e.child(badge(s, &w.id))
            .child(cut(&w.name, BODY, t.ink))
            .key(format!("mention-{n}"))
            .role("option")
            .label(&*w.name)
            .checked(Some(n) == s.mention)
            .preserve_focus_on_press(true)
            .on_press(on(Act::Mention(n)))
    });
    let list = col()
        .w(260.0)
        .padding(4.0)
        .role("listbox")
        .label(t!("inspector.mention"));
    let list = overlay(t, list.children(rows)).key("mentions");
    let list = list.anchored("comment", Edge::Top, Align::Start, 14.0);
    Some(list.paint_order(30))
}
/// Width of the panel.
pub(super) const DRAWER: f32 = 480.0;
/// The panel over the right side of a list, with its header, its scrolling body and its foot.
pub(super) fn drawer(s: &State, key: &'static str, label: String, parts: [El; 3]) -> El {
    let t = &s.t;
    let mut e = col()
        .key(key)
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(DRAWER)
        .max_w_full()
        .fill(t.drawer)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.line2)
        .role("complementary")
        .label(label)
        .child(motion::slide(
            s.pointer,
            col().grow(1.0).min_h(0.0).children(parts),
        ));
    for x in t.overlay_shadow() {
        e = e.box_shadow(x);
    }
    if t.glass() {
        e = e.backdrop_blur(t.overlay_blur());
    }
    sheen(t, solid(e))
}

pub(super) fn section(s: &State, title: &str, note: &str) -> El {
    let t = &s.t;
    let head = row()
        .mb(8.0)
        .gap(6.0)
        .items_center()
        .child(txt(title, BOLD, t.ink).role("heading"));
    let head = if note.is_empty() {
        head
    } else {
        head.child(txt(note, num(BODY), t.ink3))
    };
    col().mt(24.0).child(head)
}
/// Pressable line that opens another issue.
pub(super) fn line(s: &State, id: &str) -> El {
    let t = &s.t;
    let name =
        s.db.issue(id)
            .map(|i| format!("{} {}", i.number(), i.title))
            .unwrap_or_default();
    let e = row()
        .h(32.0)
        .mx(-8.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .held(t.pressed);
    focusable(
        e.role("button")
            .label(name)
            .on_press(on(Act::Open(id.into()))),
        t,
    )
}

/// A property with its value. Pressing it opens the choices.
pub(super) fn prop_chip(s: &State, key: String, name: String, g: El, l: &str, act: Act) -> El {
    chip_in(s, key, name, g, txt(l, META_M, s.t.ink2), act)
}
/// The same, still empty.
pub(super) fn empty_chip(s: &State, key: String, name: String, g: El, l: &str, act: Act) -> El {
    chip_in(s, key, name, g, txt(l, META_M, s.t.ink3), act)
}
fn chip_in(s: &State, key: String, name: String, g: El, l: El, act: Act) -> El {
    let t = &s.t;
    let e = row()
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line)
        .hover_fill(t.hover)
        .child(g)
        .child(l);
    focusable(e.key(key).role("button").label(name).on_press(on(act)), t)
}

fn props(s: &State, i: &Issue) -> El {
    let t = &s.t;
    let chip = |p: Prop, g: El, l: &str| {
        let act = Act::PropMenu(p, vec![i.id.clone()]);
        prop_chip(s, format!("prop-{p:?}"), format!("{p:?}: {l}"), g, l, act)
    };
    let mut e = row()
        .flex_wrap()
        .gap(6.0)
        .mt(14.0)
        .child(chip(
            Prop::Status,
            issue_ring(t, i),
            if i.canceled() {
                t!("state.canceled")
            } else {
                i.st.name()
            },
        ))
        .child(chip(
            Prop::Priority,
            prio(t, i.prio),
            &worded(PRIORITY[i.prio as usize]),
        ))
        .child(chip(Prop::Who, badge(s, &i.who), s.db.name(&i.who)));
    let late = i.due.as_ref().is_some_and(|d| d.day < s.db.timeline.today) && i.st != St::Done;
    let ink = if late { t.needs.ink } else { t.ink3 };
    let day = i
        .due
        .as_ref()
        .map_or(t!("actions.due_date").into(), |d| worded(&d.label));
    e = e.child(chip(Prop::Due, ic(&icons::CALENDAR, 14.0, ink), &day));
    if let Some(p) = s.db.project(&i.project) {
        e = e.child(chip(Prop::Project, bead(t, p.bead), &p.name));
    }
    e.children(
        i.labels
            .iter()
            .map(|l| tag(t, l).h(26.0).px(9.0).radius(6.0)),
    )
}

/// What is done, what comes next, what is missing. `full` adds goal and place.
pub fn stand(s: &State, x: &Stand, full: bool) -> El {
    let t = &s.t;
    let by = match ago(&x.at).as_str() {
        "" => s.db.name(&x.by).to_string(),
        "now" => t!("inbox.just_now", verb = s.db.name(&x.by)),
        at => t!("inbox.ago", verb = s.db.name(&x.by), at = worded(at)),
    };
    let mut rows = vec![];
    if full && !x.goal.is_empty() {
        rows.push((t!("inspector.goal"), x.goal.clone(), t.ink));
    }
    rows.push((t!("model.done"), x.done.clone(), t.ink));
    rows.push((t!("inbox.next"), x.next.clone(), t.ink));
    if !x.at_place.is_empty() {
        rows.push((t!("agents.where"), x.at_place.clone(), t.ink));
    }
    if !x.needs.is_empty() {
        rows.push((t!("inspector.needs"), x.needs.clone(), t.needs.ink));
    }
    rows.push((t!("inspector.from"), by, t.ink2));
    facts(t, t!("inspector.handoff_stand"), rows)
}
/// What an ended issue rests on: the words, whose they are, and where they stand.
fn proof(s: &State, i: &Issue) -> Option<El> {
    let t = &s.t;
    let (_, looked) = s
        .proof
        .as_ref()
        .filter(|(r, _)| i.remote.as_ref() == Some(r))?;
    let name = if i.canceled() {
        t!("suggestion.reason")
    } else {
        t!("inspector.proof")
    };
    let mut rows = vec![];
    match looked {
        Looked::Asked | Looked::At(None) => return None,
        Looked::Failed => rows.push((
            name,
            t!("inspector.cannot_be_loaded_right_now").into(),
            t.ink2,
        )),
        Looked::At(Some(p)) => {
            rows.push((name, p.note.clone(), t.ink));
            if !p.quote.is_empty() {
                rows.push((t!("wiki.quote"), p.quote.clone(), t.ink));
            }
            rows.push((t!("inspector.word_of"), p.by.clone(), t.ink));
            rows.push((t!("inspector.source"), p.source.clone(), t.ink2));
        }
    }
    Some(facts(t, name, rows))
}
fn facts(t: &Tokens, label: &str, rows: Vec<(&'static str, String, Color)>) -> El {
    col()
        .px(13.0)
        .py(11.0)
        .gap(4.0)
        .radius(8.0)
        .border(1.0, t.line)
        .role("group")
        .label(label)
        .children(rows.into_iter().map(|(k, v, c)| {
            row()
                .gap(8.0)
                .child(low20(txt(k, META.lh(20.0), t.ink3)).w(52.0))
                .child(
                    para(
                        v,
                        if k == t!("inspector.needs") {
                            MEDIUM
                        } else {
                            BODY
                        },
                        c,
                    )
                    .grow(1.0)
                    .w(0.0)
                    .min_w(0.0),
                )
        }))
}

/// What was said and done before, by the person and by each agent that had the issue. Folded, because
/// it is long and seldom needed.
fn conversation(s: &State, talk: &TalkReadOutput) -> El {
    let t = &s.t;
    let mut note = tn!("talk.steps", talk.total);
    if talk.keys > 0 {
        note += &format!(", {}", tn!("talk.keys", talk.keys));
    }
    let arrow = if s.talk_open {
        &icons::DOWN
    } else {
        &icons::RIGHT
    };
    let head = row()
        .h(28.0)
        .mx(-8.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(txt(t!("talk.conversation"), BOLD, t.ink))
        .child(txt(&note, num(BODY), t.ink3))
        .child(gap())
        .child(ic(arrow, 14.0, t.ink3))
        .key("conversation")
        .role("button")
        .label(format!("{}, {note}", t!("talk.conversation")))
        .expanded(s.talk_open)
        .on_press(on(Act::Talk));
    let all = col().mt(20.0).child(focusable(head, t));
    if !s.talk_open {
        return all;
    }
    let mut rows = vec![];
    let mut next = 1;
    let missing = |from: u32, to: u32| {
        let name = tn!("talk.show_more", to - from);
        row().child(button(t, Kind::Quiet, None, &name, "", Act::TalkFrom(from)))
    };
    let mut last = "";
    for step in &talk.steps {
        if step.n > next {
            rows.push(missing(next, step.n));
            last = "";
        }
        next = step.n + 1;
        let spoken = matches!(step.kind, StepKind::Person | StepKind::Agent);
        if spoken && last != step.by {
            let at = step
                .at
                .map(|at| worded(&ago(&at.to_rfc3339())).into_owned())
                .unwrap_or_default();
            let who = row()
                .pt(8.0)
                .items_center()
                .child(txt(&step.by, MEDIUM, t.ink));
            rows.push(who.child(gap()).child(txt(at, num(META), t.ink3)));
            last = &step.by;
        }
        rows.push(said(t, step));
    }
    if next <= talk.total {
        rows.push(missing(next, talk.total + 1));
    }
    all.child(col().mt(4.0).gap(6.0).children(rows))
}
fn said(t: &Tokens, step: &TalkStep) -> El {
    let (first, more) = step.text.split_once('\n').unwrap_or((&step.text, ""));
    match step.kind {
        StepKind::Person | StepKind::Agent => para(&step.text, BODY, t.ink).selectable(true),
        StepKind::Files => row()
            .gap(8.0)
            .items_start()
            .child(txt(t!("talk.changed"), META.lh(18.0), t.ink3))
            .child(para(&step.text, MONO, t.ink2).grow(1.0).w(0.0).min_w(0.0)),
        StepKind::Command => {
            let mut head = row().gap(8.0).child(cut(first, MONO, t.ink2)).child(gap());
            if step.failed == Some(true) {
                head = head.child(txt(t!("talk.failed"), META.lh(18.0), t.needs.ink));
            }
            // How it ended is at the end.
            let more: Vec<&str> = more.trim_end().lines().collect();
            let end = more[more.len().saturating_sub(3)..].join("\n");
            let e = col()
                .px(10.0)
                .py(6.0)
                .radius(6.0)
                .border(1.0, t.line)
                .child(head);
            match end.is_empty() {
                true => e,
                false => e.child(para(end, MONO, t.ink3).selectable(true)),
            }
        }
    }
}

fn activity(s: &State, i: &Issue) -> El {
    let t = &s.t;
    let mut list = i.act.clone();
    if list.is_empty() {
        list.push(Activity {
            who: i.who.clone(),
            text: t!("inspector.was_assigned").into(),
            at: i.up.clone(),
            ..Activity::default()
        });
    }
    section(s, t!("inspector.activity"), "").children(list.into_iter().enumerate().map(|(n, a)| {
        let name = s.db.name(&a.who).to_string();
        let ink = if a.undone { t.ink3 } else { t.ink2 };
        let words = if a.say {
            col()
                .child(txt(&name, MEDIUM, t.ink))
                .child(para(&a.text, BODY, t.ink).selectable(true))
        } else {
            let all = format!("{name} {}", a.text);
            let who = rune::Span::new(0, name.len())
                .weight(500.0)
                .color(if a.undone { t.ink3 } else { t.ink });
            let mut e = rune::rich(all.clone(), vec![who])
                .font(BODY)
                .color(ink)
                .wrap();
            if a.undone {
                e = e.strike(0, all.len(), None);
            }
            e
        };
        let mut e = row()
            .py(6.0)
            .gap(10.0)
            .items_start()
            .child(row().h(20.0).items_center().child(badge(s, &a.who)))
            .child(words.grow(1.0).w(0.0).min_w(0.0));
        if a.undo.is_some() && !a.undone {
            let u = row()
                .h(20.0)
                .gap(4.0)
                .items_center()
                .radius(4.0)
                .hover_group()
                .child(ic(&icons::UNDO, 12.0, t.ink2).group_color(t.ink))
                .child(txt(t!("actions.undo"), MEDIUM, t.ink2).group_color(t.ink));
            let u = u
                .role("button")
                .label(t!("inspector.undo", name = name, text = a.text));
            e = e.child(focusable(
                u.key(format!("undo-{n}"))
                    .on_press(on(Act::UndoActivity(i.id.clone(), n))),
                t,
            ));
        }
        e.child(low20(txt(worded(&ago(&a.at)), num(META).lh(20.0), t.ink3)))
    }))
}
