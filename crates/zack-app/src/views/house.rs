//! "How we work" on top of the wiki: two texts that every agent gets when it starts.
use super::super::widgets::*;
use crate::icons;
use crate::state::house::{Do, EXAMPLES, TITLE, budget};
use crate::state::{Act, State};
use rune::{El, ScrollSpec, col, el, row, text_input};

const SAY: &str = "Every agent reads this when it starts. A change reaches its next session, not one that is already running.";

fn act(a: Do) -> Act {
    Act::House(a)
}

/// The page itself, to stand beside the tree.
pub fn page(s: &State) -> El {
    let t = &s.t;
    let mut e = col()
        .pt(36.0)
        .pb(80.0)
        .child(para(TITLE, PAGE, t.ink))
        .child(para(SAY, BODY, t.ink2).mt(8.0));
    if s.house.handed_on == Some(false) {
        let old =
            "Your server is older and does not hand this to agents yet. Update Zack on the server.";
        e = e.child(para(old, BODY, t.blocked.ink).mt(12.0).role("status"));
    }
    if s.needs_proof() {
        let only = "Only a person changes this. An agent can suggest a change.";
        e = e.child(para(only, BODY, t.ink2).mt(12.0).role("status"));
    }
    // One filled button on the screen: the first box that has something to save.
    let first = [false, true]
        .into_iter()
        .find(|&own| s.house_box(own).changed());
    e = e.child(section(s, false, first == Some(false)));
    e = e.child(examples(s));
    if s.house_slug(true).is_some() {
        e = e.child(section(s, true, first == Some(true)));
    }
    pane("house")
        .role("document")
        .label(TITLE)
        .scroll(ScrollSpec::default())
        .child(
            row().w_full().justify_center().child(
                col()
                    .grow(1.0)
                    .w(0.0)
                    .min_w(0.0)
                    .max_w(680.0)
                    .px(32.0)
                    .child(e),
            ),
        )
}

fn section(s: &State, own: bool, filled: bool) -> El {
    let t = &s.t;
    let rules = s.house_box(own);
    let (name, whom, hint, key) = if own {
        (
            "Only for your agents",
            "Your team can read it. Only you change it.",
            "For example: Only plan, let subagents build.",
            "house-own",
        )
    } else {
        (
            "For the whole team",
            "Every agent of everyone here gets it. Anyone on the team can change it.",
            "For example: Roll out without asking.",
            "house-team",
        )
    };
    // Counted as it is typed, in bytes, which is what the server counts.
    let used = rules.text.text.trim_end().len();
    let most = budget(own);
    let over = used > most;
    let count = format!("{used} of {}", thousands(most));
    let count = txt(count, num(META), if over { t.blocked.ink } else { t.ink3 });
    let head = row()
        .gap(8.0)
        .items_center()
        .child(txt(name, BOLD, t.ink).role("heading"))
        .child(gap())
        .child(count);
    let input = text_input(&rules.text, BODY)
        .key(key)
        .label(name)
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .on_input_change(move |s: &mut State, _| s.house.own_last = own)
        .on_submit(move |s: &mut State, tx| {
            tx.instant();
            s.run(act(Do::Save(own)), tx);
        });
    let input = if own {
        input.on_edit(|s: &mut State| &mut s.house.own.text)
    } else {
        input.on_edit(|s: &mut State| &mut s.house.team.text)
    };
    let box_ = field(t, lines(input, 240.0), rules.text.focused)
        .items_start()
        .min_h(84.0)
        .py(8.0);
    let mut e = col()
        .key(if own {
            "house-own-part"
        } else {
            "house-team-part"
        })
        .mt(28.0)
        .child(head)
        .child(para(whom, META, t.ink3).mt(2.0).mb(8.0))
        .child(box_);
    if s.needs_proof() {
        return e;
    }
    if !rules.changed() {
        return e;
    }
    let kind = if filled {
        Kind::Primary
    } else {
        Kind::Secondary
    };
    let save = button(t, kind, None, "Save", "cmd ret", act(Do::Save(own)));
    let save = save.key(if own {
        "house-own-save"
    } else {
        "house-team-save"
    });
    let back = button(t, Kind::Quiet, None, "Discard", "", act(Do::Revert(own)));
    let why = s.house_refused(own);
    let state = match why {
        Some(why) => format!("Not saved. {}.", why.trim_end_matches('.')),
        None if over => format!("Too long by {}.", used - most),
        None => "Not saved yet".into(),
    };
    let color = if over || why.is_some() {
        t.blocked.ink
    } else {
        t.ink3
    };
    e = e.child(
        row()
            .mt(10.0)
            .gap(8.0)
            .items_center()
            .child(save)
            .child(back)
            .child(cut(state, META, color).role("status")),
    );
    e
}

fn examples(s: &State) -> El {
    let t = &s.t;
    if s.needs_proof() {
        return el();
    }
    let chips = EXAMPLES.iter().enumerate().map(|(n, words)| {
        let a = act(Do::Example(n));
        button(t, Kind::Secondary, Some(&icons::PLUS), words, "", a)
            .key(format!("example-{n}"))
            .preserve_focus_on_press(true)
    });
    row().mt(12.0).flex_wrap().gap(6.0).children(chips)
}

/// 1200 as people write it.
fn thousands(n: usize) -> String {
    match n / 1000 {
        0 => n.to_string(),
        k => format!("{k},{:03}", n % 1000),
    }
}
