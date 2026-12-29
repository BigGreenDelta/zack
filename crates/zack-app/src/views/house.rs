//! "How we work" on top of the wiki: two texts that every agent gets when it starts.
use super::super::widgets::*;
use crate::icons;
use crate::state::house::{Do, EXAMPLES, budget};
use crate::state::{Act, State};
use rune::{El, ScrollSpec, col, row, text_input};
use zack_i18n::{t, worded};
use zack_proto::{House, Id};

fn act(a: Do) -> Act {
    Act::House(a)
}

/// The page itself, to stand beside the tree.
pub fn page(s: &State) -> El {
    let t = &s.t;
    // A person's own rules are a field for that person alone.
    if let Some(House::Own(id)) = House::of(&s.page)
        && s.house_slug(true).as_ref() != Some(&s.page)
    {
        return theirs(s, id);
    }
    let title = t!("house.how_we_work");
    let mut e = col().pt(36.0).pb(80.0).child(para(title, PAGE, t.ink));
    e = e.child(if s.house.handed_on == Some(false) {
        para(t!("house.old_server"), BODY, t.blocked.ink)
            .mt(8.0)
            .role("status")
    } else {
        para(t!("house.say"), BODY, t.ink2).mt(8.0)
    });
    if s.needs_proof() {
        let only = t!("house.only_a_person");
        e = e.child(para(only, BODY, t.ink2).mt(12.0).role("status"));
    }
    // One filled button on the screen: the first box that has something to save.
    let first = [false, true]
        .into_iter()
        .find(|&own| s.house_box(own).changed() && s.house_theirs(own).is_none());
    e = e.child(section(s, false, first == Some(false)));
    e = e.children(examples(s));
    if s.house_slug(true).is_some() {
        e = e.child(section(s, true, first == Some(true)));
    }
    sheet(e)
}

/// A teammate's own rules, to read.
fn theirs(s: &State, id: Id) -> El {
    let t = &s.t;
    let who = s.db.person(&id.to_string());
    let name = who.map_or_else(|| t!("house.a_teammate").to_string(), |w| w.name.clone());
    let say = t!("house.their_say");
    let saved = s.db.page(&s.page).map_or("", |p| p.md.trim_end());
    let saved = if saved.is_empty() {
        para(t!("house.nothing_yet"), BODY, t.ink3)
    } else {
        super::flow(saved, BODY, t.ink)
    };
    let e = col().pt(36.0).pb(80.0);
    let e = e.child(para(name, PAGE, t.ink));
    sheet(
        e.child(para(say, BODY, t.ink2).mt(8.0))
            .child(saved.mt(28.0)),
    )
}

fn sheet(e: El) -> El {
    pane("house")
        .role("document")
        .label(t!("house.how_we_work"))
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
            t!("house.own_name"),
            t!("house.own_whom"),
            t!("house.own_hint"),
            "house-own",
        )
    } else {
        (
            t!("house.team_name"),
            t!("house.team_whom"),
            t!("house.team_hint"),
            "house-team",
        )
    };
    // The count speaks up only near the limit. It counts what the server counts.
    let used = rules.text.text.trim_end().len();
    let most = budget(own);
    let over = used > most;
    let count = if over {
        Some(t!("house.too_long", n = used - most))
    } else {
        ((most - used) * 10 <= most).then(|| t!("house.left", n = most - used))
    };
    let color = if over { t.blocked.ink } else { t.ink3 };
    let count = count.map(|c| txt(c, num(META), color));
    let head = row()
        .gap(8.0)
        .items_center()
        .child(txt(name, BOLD, t.ink).role("heading"))
        .child(gap())
        .children(count);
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
    let their = s.house_theirs(own);
    if let Some((md, rev)) = their {
        let md = md.trim_end();
        let md = if md.is_empty() {
            para(t!("wiki_block.deleted_there"), BODY, t.ink3)
        } else {
            super::flow(md, BODY, t.ink)
        };
        let who = t!("house.their_version");
        let pick = move |p| act(Do::Choose(own, p, rev));
        e = e.child(super::block::choice(s, who, md, pick, true));
    }
    let kind = if filled {
        Kind::Primary
    } else {
        Kind::Secondary
    };
    let save = button(
        t,
        kind,
        None,
        t!("phone.save"),
        "cmd ret",
        act(Do::Save(own)),
    );
    let save = save.key(if own {
        "house-own-save"
    } else {
        "house-team-save"
    });
    let discard = t!("inspector.discard");
    let back = button(t, Kind::Quiet, None, discard, "", act(Do::Revert(own)));
    let why = s.house_refused(own);
    let state = match why {
        _ if their.is_some() => t!("wiki.two_versions_choose_one").into(),
        Some(why) => t!("house.not_saved", why = worded(why.trim_end_matches('.'))),
        None if over => t!("house.cut_some").into(),
        None => t!("house.not_saved_yet").to_string(),
    };
    let color = if over || why.is_some() || their.is_some() {
        t.blocked.ink
    } else {
        t.ink3
    };
    let mut buttons = row().mt(10.0).gap(8.0).items_center();
    if their.is_none() {
        buttons = buttons.child(save);
    }
    e.child(
        buttons
            .child(back)
            .child(cut(state, META, color).role("status")),
    )
}

/// What no box says yet, to press.
fn examples(s: &State) -> Option<El> {
    let t = &s.t;
    let written = |words: &str| {
        [false, true]
            .into_iter()
            .any(|own| s.house_box(own).text.text.contains(&*worded(words)))
    };
    let chips = sentences()
        .into_iter()
        .enumerate()
        .filter(|(_, w)| !written(w));
    let chips: Vec<El> = chips
        .map(|(n, words)| {
            let a = act(Do::Example(n));
            let words = worded(words);
            button(t, Kind::Secondary, Some(&icons::PLUS), &words, "", a)
                .key(format!("example-{n}"))
                .preserve_focus_on_press(true)
        })
        .collect();
    let some = !s.needs_proof() && !chips.is_empty();
    some.then(|| row().mt(12.0).flex_wrap().gap(6.0).children(chips))
}
