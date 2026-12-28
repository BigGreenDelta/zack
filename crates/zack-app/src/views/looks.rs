//! The theme popover: choose a look, turn it, take it back, hand it on.
use super::overlays::{close, grow};
use super::widgets::*;
use crate::icons;
use crate::look::color::{hues, shades};
use crate::look::{Choice, NORMAL, Source};
use crate::state::*;
use crate::theme::{Accent, Tokens};
use rune::{El, col, el, row, text_input};
use rune_headless::{ColorPicker, Hsv, Slider};
use std::f32::consts::FRAC_PI_2;

/// Room inside the popover, which is as wide as the sidebar.
const WIDE: f32 = 190.0;
const TILE: (f32, f32) = (42.0, 30.0);
/// Between two tiles.
const NEXT: f32 = 6.0;

/// The Tab key stops here. Of the looks and of the accents only at the chosen one.
fn stop(e: El, here: bool, t: &Tokens) -> El {
    focusable(e.focusable(here), t)
}
fn act(a: LookAct) -> Act {
    Act::Look(a)
}

/// A look in small: its window, its panel, two lines of text and its button.
fn small(p: &Tokens) -> El {
    let line = |w: f32, c| el().h(2.0).w(w).radius(1.0).fill(c);
    let bg = match p.ground {
        Some([a, b]) => row().gradient(a, b),
        None => row().fill(p.canvas),
    };
    let pane = col()
        .grow(1.0)
        .px(4.0)
        .py(4.0)
        .gap(3.0)
        .radius(p.r(3.0))
        .fill(p.panel)
        .border(1.0, p.line2)
        .child(line(16.0, p.ink))
        .child(line(10.0, p.ink3))
        .child(el().size(10.0, 4.0).radius(1.5).fill(p.accent.solid));
    bg.size(TILE.0, TILE.1)
        .radius(5.0)
        .clip_rounded(5.0)
        .py(3.0)
        .pr(3.0)
        .child(el().w(7.0))
        .child(pane)
}
fn tile(s: &State, c: &Choice) -> El {
    let t = &s.t;
    let on_ = t.choice.id == c.id;
    // The chosen one shows itself as it is turned right now.
    let look = match &c.from {
        _ if on_ => **t,
        Source::Table(theme) => Tokens::new(*theme, t.family()),
        Source::Sheet(_) => s.looks.tokens(&c.id).unwrap_or(**t),
    };
    let solid = Tokens {
        real: false,
        ..look
    };
    let edge = if on_ { t.accent.mark } else { t.line2 };
    let id = c.id.clone();
    let e = el()
        .size(TILE.0, TILE.1)
        .radius(5.0)
        .child(small(&solid))
        // Its own edge, or a black look vanishes in a black popover.
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(5.0)
                .border(if on_ { 2.0 } else { 1.0 }, edge)
                .inert(),
        )
        .key(format!("theme-{}", c.id.replace('/', "-")))
        .role("radio")
        .checked(on_)
        .label(&*c.name)
        .on_hover_change(move |s: &mut State, over, _| {
            let now = &mut s.looks.desk.over;
            if over {
                *now = Some(id.clone());
            } else if now.as_ref() == Some(&id) {
                *now = None;
            }
        });
    // With it focused from the start, Enter changes nothing by accident.
    let e = if on_ { e.autofocus() } else { e };
    stop(e.on_press(on(act(LookAct::Choose(c.id.clone())))), on_, t)
}
/// Name on the left, what it is now on the right.
fn head(t: &Tokens, name: &str, now: &str) -> El {
    row()
        .px(4.0)
        .gap(8.0)
        .child(txt(name, META, t.ink3))
        .child(gap())
        .child(cut(now, num(META_M), t.ink))
}

pub(super) fn popover(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let all: Vec<&Choice> = s.looks.all().collect();
    let over = s.looks.desk.over.as_ref();
    let named = over.and_then(|id| all.iter().find(|c| c.id == *id));
    let named = named.map_or(&t.choice.name, |c| &c.name);
    let rows = all.chunks(4).map(|four| {
        let tiles = four.iter().map(|c| tile(s, c));
        row().gap(NEXT).children(tiles)
    });
    let rows: Vec<El> = rows.collect();
    // The rest of the popover stays in view on a small window, the looks scroll.
    let rest = if s.looks.desk.picker { 536.0 } else { 382.0 };
    let line = TILE.1 + NEXT;
    let fits = ((size.1 - rest) / line).floor().clamp(1.0, 6.0);
    let tall = (rows.len() as f32).min(fits) * line - NEXT;
    let looks = col().gap(NEXT).children(rows);
    let looks = pane("looks")
        .h(tall + 4.0)
        .child(looks.px(NEXT / 3.0).py(2.0))
        .role("radiogroup")
        .label("Theme");
    let broken = s.looks.broken.iter().next().map(|(file, why)| {
        para(format!("{file}.toml, {why}"), META, t.needs.ink)
            .px(4.0)
            .mt(6.0)
    });
    let e = col()
        .key("theme-popover")
        .w(204.0)
        .padding(7.0)
        .role("dialog")
        .label("Theme")
        .child(head(t, "Theme", named).mb(4.0))
        .child(looks)
        .children(broken)
        .child(hair(t.line).my(7.0))
        .children(color(s))
        .child(hair(t.line).my(7.0))
        .child(glass(s))
        .child(picture(s))
        .child(contrast(s))
        .child(hair(t.line).my(5.0))
        .child(more(s));
    let e = sheen(t, overlay(t, e)).raise().modal_tx(true, close);
    grow(s, e.pin(Some(8.0), None, None, Some(90.0)))
}

/// Five accents, and any other colour.
fn color(s: &State) -> Vec<El> {
    let t = &s.t;
    let now = t.accent_name;
    let swatch = |c: El, on_: bool| {
        let e = row()
            .h(28.0)
            .w(0.0)
            .grow(1.0)
            .items_center()
            .justify_center()
            .radius(t.r(6.0))
            .child(c);
        if on_ {
            e.fill(t.selected)
        } else {
            e.hover_fill(t.hover)
        }
    };
    let ball = || {
        el().size(16.0, 16.0)
            .radius(8.0)
            .items_center()
            .justify_center()
    };
    let tick = |c: El, on_: bool| {
        if on_ {
            c.child(ic(&icons::TICK, 10.0, t.on))
        } else {
            c
        }
    };
    let named = |a: Accent| {
        let on_ = now == a;
        let e = swatch(tick(ball().fill(a.reference()), on_), on_)
            .key(format!("accent-{}", a.name().to_lowercase()))
            .role("radio")
            .checked(on_)
            .label(a.name())
            .on_hover_change(move |s: &mut State, over, _| {
                if over {
                    s.accent_over = Some(a);
                } else if s.accent_over == Some(a) {
                    s.accent_over = None;
                }
            });
        stop(e.on_press(on(act(LookAct::Accent(a)))), on_, t)
    };
    let own = matches!(now, Accent::Own(_));
    let any = if own {
        tick(ball().fill(now.reference()), true)
    } else {
        ball()
            .border(1.5, t.idle)
            .child(ic(&icons::PLUS, 10.0, t.ink2))
    };
    let any = swatch(any, own || s.looks.desk.picker)
        .key("accent-any")
        .role("button")
        .label("Any color")
        .on_press(on(act(LookAct::Picker)));
    let name = match s.accent_over.unwrap_or(now) {
        a @ Accent::Own(_) => a.text(),
        a => a.name().into(),
    };
    let mut out = vec![
        head(t, "Color", &name).mb(4.0),
        row()
            .role("radiogroup")
            .label("Color")
            .children(Accent::ALL.map(named))
            .child(stop(any, true, t)),
    ];
    if s.looks.desk.picker {
        out.push(picker(s).mt(6.0));
    }
    out
}

fn picker(s: &State) -> El {
    const TALL: f32 = 84.0;
    const KNOB: f32 = 12.0;
    let t = &s.t;
    let hsv = match (s.looks.desk.hsv, t.accent_name.reference()) {
        (Some((h, s, v)), _) => Hsv { h, s, v },
        (None, c) => Hsv::from_color(c),
    };
    let turn = |done: bool| {
        move |s: &mut State, c: Hsv, tx: &mut rune::Tx| {
            s.pointer = true;
            s.looks.desk.hsv = Some((c.h, c.s, c.v));
            let to = c.to_srgb8();
            s.run(act(LookAct::Color { to, done }), tx);
        }
    };
    let p = ColorPicker::new(hsv)
        .on_change(turn(false))
        .on_commit(turn(true))
        .on_cancel(turn(true));
    let knob = |x: f32, y: f32| {
        el().absolute(x - KNOB / 2.0, y - KNOB / 2.0)
            .size(KNOB, KNOB)
            .radius(KNOB / 2.0)
            .border(2.0, t.on)
            .inert()
    };
    let cover = || el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert();
    let [white, black] = shades();
    let field_ = el()
        .key("color-field")
        .size(WIDE, TALL)
        .radius(t.r(6.0))
        .clip_rounded(t.r(6.0))
        .fill(Hsv::new(hsv.h, 1.0, 1.0).to_color())
        .child(cover().linear_gradient(FRAC_PI_2, white))
        .child(cover().linear_gradient(0.0, black))
        .child(knob(hsv.s * WIDE, (1.0 - hsv.v) * TALL));
    let strip = el()
        .key("color-hue")
        .size(WIDE, KNOB)
        .radius(KNOB / 2.0)
        .linear_gradient(FRAC_PI_2, hues())
        .child(knob(KNOB / 2.0 + hsv.h / 360.0 * (WIDE - KNOB), KNOB / 2.0));
    let hex = text_input(&s.looks.desk.hex, META_M)
        .key("color-hex")
        .label("Color as #rrggbb")
        .placeholder("#6b84a8", t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.looks.desk.hex)
        .on_submit(on(act(LookAct::Typed)));
    col()
        .gap(8.0)
        .child(focusable(p.wire_plane(field_), t))
        .child(focusable(p.wire_hue(strip), t))
        .child(field(t, hex, s.looks.desk.hex.focused))
}

/// One line with a slider. `why` says what keeps it from working here.
fn dial(
    s: &State,
    (key, name): (&'static str, &'static str),
    now: u8,
    value: String,
    why: Option<&'static str>,
    turned: fn(u8, bool) -> LookAct,
) -> El {
    const KNOB: f32 = 14.0;
    let t = &s.t;
    let share = f32::from(now) / 100.0;
    let bar = |c| el().h(3.0).radius(1.5).fill(c);
    let track = row()
        .h(20.0)
        .items_center()
        .child(bar(t.accent.solid).w(0.0).grow(share))
        .child(
            el().size(KNOB, KNOB)
                .radius(KNOB / 2.0)
                .fill(t.accent.solid)
                .border(3.0, t.on),
        )
        .child(bar(t.line2).w(0.0).grow(1.0 - share));
    let slider = Slider::new(key, f32::from(now))
        .range(0.0..=100.0)
        .step(5.0)
        .knob_size(KNOB)
        .label(name)
        .value_text(&*value)
        .disabled(why.is_some())
        .on_change_tx(move |s: &mut State, v, done, tx| {
            s.pointer = true;
            s.run(act(turned(v.round() as u8, done)), tx);
        })
        .content(if why.is_some() {
            track.opacity(0.4)
        } else {
            track
        })
        .build();
    col()
        .child(head(t, name, if why.is_none() { &value } else { "" }))
        .children(why.map(|w| txt(w, META, t.ink3).px(4.0).mt(2.0)))
        .child(focusable(slider.mx(4.0), t))
}
/// How much of the desktop shines through. Where the system cannot do it, the line says why.
fn glass(s: &State) -> El {
    let why = s.shell.glass.why();
    let now = if why.is_some() { 0 } else { s.t.seeds.glass };
    let value = match now {
        0 => "Solid".into(),
        n => format!("{n} %"),
    };
    let turned = |to, done| LookAct::Glass { to, done };
    dial(s, ("glass", "Glass"), now, value, why, turned)
}
/// A picture of one's own instead of the desktop. It stays on this device.
fn picture(s: &State) -> El {
    let t = &s.t;
    let word = match s.looks.picture {
        Some(_) => "Remove",
        None => "Choose",
    };
    let press = row()
        .h(22.0)
        .px(6.0)
        .items_center()
        .radius(t.r(6.0))
        .hover_fill(t.hover)
        .child(txt(word, META_M, t.ink2))
        .key("look-picture")
        .role("button")
        .label(format!("{word} background picture"))
        .on_press(on(act(LookAct::Picture)));
    row()
        .pl(4.0)
        .mb(4.0)
        .items_center()
        .child(txt("Background picture", META, t.ink3))
        .child(gap())
        .child(stop(press, true, t))
}
fn contrast(s: &State) -> El {
    let now = s.t.seeds.contrast;
    let value = match now {
        NORMAL => "Normal".into(),
        n => format!("{n} %"),
    };
    let turned = |to, done| LookAct::Contrast { to, done };
    dial(s, ("contrast", "Contrast"), now, value, None, turned)
}

/// What is done with a look as a whole.
fn more(s: &State) -> El {
    let t = &s.t;
    let button = |name: &'static str, key: &'static str, a: LookAct, works: bool| {
        let e = row()
            .h(26.0)
            .w(0.0)
            .grow(1.0)
            .px(4.0)
            .items_center()
            .radius(t.r(6.0))
            .child(txt(name, META_M, if works { t.ink2 } else { t.idle }))
            .key(key)
            .role("button")
            .label(name)
            .disabled(!works);
        if works {
            stop(e.hover_fill(t.hover).on_press(on(act(a))), true, t)
        } else {
            e
        }
    };
    let pair = |a: El, b: El| row().gap(4.0).child(a).child(b);
    col()
        .child(pair(
            button("Undo", "look-back", LookAct::Back, s.can_go_back()),
            button("Open file", "look-open", LookAct::Open, true),
        ))
        .child(pair(
            button("Copy look", "look-copy", LookAct::Copy, true),
            button("Paste look", "look-paste", LookAct::Paste, true),
        ))
}
