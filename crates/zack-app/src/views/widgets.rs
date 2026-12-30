//! Building blocks shared by every screen. Sizes come from DESIGN_SYSTEM §2, §6 and §7.
pub use super::motion::{self, Held};
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::now::AtWork;
use crate::now::Line;
use crate::platform::anywhere;
use crate::state::{Act, Glyph, State};
pub use crate::sync::ago;
use crate::theme::{Bead, Status, Tokens};
use rune::{Color, El, Icon, ScrollSpec, Shape, TextStyle, col, el, icon, row, text};
use zack_i18n::worded;
use zack_proto::now::Standing;

const TNUM: &str = "'tnum' 1";

// ── Type scale: size / line, weight, tracking in points ────────────────────
pub const PAGE: TextStyle = TextStyle::new(24.0, 600.0).lh(32.0).tracking(-0.48);
pub const TITLE: TextStyle = TextStyle::new(20.0, 600.0).lh(28.0).tracking(-0.30);
pub const QUESTION: TextStyle = TextStyle::new(18.0, 600.0).lh(26.0).tracking(-0.22);
pub const SECTION: TextStyle = TextStyle::new(16.0, 600.0).lh(24.0).tracking(-0.16);
pub const LEAD: TextStyle = TextStyle::new(15.0, 600.0).lh(24.0).tracking(-0.09);
pub const READ: TextStyle = TextStyle::new(15.0, 400.0).lh(25.0).tracking(-0.09);
pub const CONTEXT: TextStyle = TextStyle::new(14.0, 400.0).lh(22.0).tracking(-0.08);
pub const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0).tracking(-0.08);
pub const MEDIUM: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0).tracking(-0.08);
pub const BOLD: TextStyle = TextStyle::new(13.0, 600.0).lh(20.0).tracking(-0.08);
pub const META: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0).tracking(-0.07);
pub const META_M: TextStyle = TextStyle::new(12.0, 500.0).lh(18.0).tracking(-0.07);
pub const KEY: TextStyle = TextStyle::new(11.0, 500.0).lh(16.0);
pub const COUNT: TextStyle = TextStyle::new(11.0, 600.0).lh(16.0).features(TNUM);
pub const MONO: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0).mono();

/// Tabular numbers.
pub const fn num(s: TextStyle) -> TextStyle {
    s.features(TNUM)
}
pub fn txt(s: impl Into<String>, style: TextStyle, c: Color) -> El {
    text(s.into()).font(style).color(c)
}
/// One line, cut with an ellipsis when it has to shrink.
pub fn cut(s: impl Into<String>, style: TextStyle, c: Color) -> El {
    txt(s, style, c).min_w(0.0).shrink().truncate()
}
/// 12 pt text in a centered row beside 13 pt text: half a point lower, so both stand on one line.
pub fn low(e: El) -> El {
    e.pt(1.0)
}
/// The same where both have a line of 20.
pub fn low20(e: El) -> El {
    e.pt(0.5)
}
pub fn para(s: impl Into<String>, style: TextStyle, c: Color) -> El {
    txt(s, style, c).wrap()
}
pub fn gap() -> El {
    el().grow(1.0).min_w(0.0)
}
pub fn hair(c: Color) -> El {
    el().h(1.0).w_full().fill(c)
}
pub fn on(act: Act) -> impl Fn(&mut State, &mut rune::Tx) + 'static {
    move |s, tx| {
        // Enter and Space on a focused control count as keyboard, so nothing moves at all.
        s.pointer = !tx.by_keys();
        tx.instant();
        s.run(act.clone(), tx);
    }
}
pub fn ic(i: &'static Icon, size: f32, c: Color) -> El {
    icon(i, size).color(c)
}
/// A scrolling column that takes the remaining space.
pub fn scroll(key: &str) -> El {
    pane(key).grow(1.0)
}
/// Goes with several virtual lists in one window, a board for one. Rune (fe9b5cf) skips what did not
/// change between two frames, and looks up virtual lists there as if their nodes stood in the order
/// they were made. After a list, a board and a list again they do not. A debug build then stops with
/// "clean span own mismatch" (keep_scan.rs:526), a release build may keep an old picture. While
/// anything in the window asks for its place on the screen, Rune looks at every node instead.
pub fn several_lists() -> El {
    el().absolute(0.0, 0.0)
        .size(0.0, 0.0)
        .inert()
        .screen_box(true)
}
/// A scrolling column that keeps its own size. `grow(0.0)` would also zero its basis.
pub fn pane(key: &str) -> El {
    col()
        .key(key)
        .min_h(0.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
}

// ── Glyphs ─────────────────────────────────────────────────────────────────
pub fn status(t: &Tokens, s: St) -> Option<Status> {
    match s {
        St::Needs => Some(t.needs),
        St::Working => Some(t.working),
        St::Blocked => Some(t.blocked),
        St::Done => Some(t.done),
        St::Todo | St::Backlog => None,
    }
}
/// Status ring, 14 × 14. The shape carries the state without color.
pub fn ring(t: &Tokens, s: St) -> El {
    let c = status(t, s).map_or(t.idle, |s| s.glyph);
    let g = match s {
        St::Needs => &icons::RING_NEEDS,
        St::Working => &icons::RING_WORKING,
        St::Blocked => &icons::RING_BLOCKED,
        St::Todo => &icons::RING_TODO,
        St::Backlog => &icons::RING_BACKLOG,
        St::Done => {
            return disc(t, c, &icons::DISC_CHECK)
                .role("image")
                .label(t!("model.done"));
        }
    };
    ic(g, 14.0, c).role("image").label(s.name())
}
fn disc(t: &Tokens, c: Color, mark: &'static Icon) -> El {
    el().size(14.0, 14.0)
        .child(ic(&icons::DISC, 14.0, c))
        .child(ic(mark, 14.0, t.check).absolute(0.0, 0.0))
}
/// The ring of an issue. Canceled work sits in Done as a gray disc with a cross.
pub fn issue_ring(t: &Tokens, i: &Issue) -> El {
    if i.canceled() {
        disc(t, t.idle, &icons::DISC_CROSS)
            .role("image")
            .label(t!("state.canceled"))
    } else {
        ring(t, i.st)
    }
}
pub fn prio(t: &Tokens, p: u8) -> El {
    let bars = |on: &'static Icon, off: Option<&'static Icon>| {
        let mut e = el().size(16.0, 16.0).child(ic(on, 16.0, t.ink2));
        if let Some(o) = off {
            e = e.child(ic(o, 16.0, t.line2).absolute(0.0, 0.0));
        }
        e
    };
    let e = match p {
        4 => el()
            .size(16.0, 16.0)
            .child(
                el().absolute(1.5, 1.5)
                    .size(13.0, 13.0)
                    .radius(3.5)
                    .fill(t.needs.solid),
            )
            .child(ic(&icons::PRIO_MARK, 16.0, t.on).absolute(0.0, 0.0)),
        3 => bars(&icons::PRIO_ON_3, None),
        2 => bars(&icons::PRIO_ON_2, Some(&icons::PRIO_OFF_2)),
        1 => bars(&icons::PRIO_ON_1, Some(&icons::PRIO_OFF_1)),
        _ => ic(&icons::PRIO_NONE, 16.0, t.idle),
    };
    e.role("image").label(worded(PRIORITY[p.min(4) as usize]))
}
/// Project identity: a square, never a round dot.
pub fn bead(t: &Tokens, b: Bead) -> El {
    el().size(8.0, 8.0).radius(2.5).fill(t.bead(b))
}
pub fn bead16(t: &Tokens, b: Bead) -> El {
    el().size(16.0, 16.0)
        .items_center()
        .justify_center()
        .child(bead(t, b))
}
pub fn project_bead(s: &State, id: &str) -> El {
    s.db.project(id).map_or_else(el, |p| bead(&s.t, p.bead))
}
pub fn dot(size: f32, c: Color) -> El {
    el().size(size, size).radius(size / 2.0).fill(c)
}
pub fn health_dot(t: &Tokens, h: Health) -> El {
    let e = match h {
        Health::On => dot(6.0, t.done.glyph),
        Health::Risk => dot(6.0, t.blocked.glyph),
        Health::Off => dot(6.0, t.needs.glyph),
        Health::Unknown => el().size(6.0, 6.0).radius(3.0).border(1.5, t.idle),
    };
    e.role("image").label(h.name())
}
/// How a session stands. Next to it stand the words, a dot is never alone.
pub fn life_dot(t: &Tokens, standing: Standing, size: f32) -> El {
    match standing {
        Standing::Needs => dot(size, t.needs.glyph),
        Standing::Working => dot(size, t.working.glyph),
        Standing::Quiet | Standing::Idle => el()
            .size(size, size)
            .radius(size / 2.0)
            .border((size / 5.0).max(1.5), t.idle),
    }
}
/// What a session does, in one quiet line.
pub fn life(t: &Tokens, line: &Line) -> El {
    row()
        .gap(6.0)
        .min_w(0.0)
        .items_center()
        .child(life_dot(t, line.standing, 6.0))
        .child(said(line, num(META), t.ink2))
}
/// The words of a line, and behind them the age. A narrow place cuts the words and keeps the age.
pub fn said(line: &Line, style: TextStyle, ink: Color) -> El {
    let age = line
        .age
        .as_ref()
        .map(|age| txt(format!("· {age}"), style, ink));
    row()
        .min_w(0.0)
        .shrink()
        .gap((style.size * 0.3).round())
        .child(cut(&line.words, style, ink))
        .children(age)
}
/// How many sessions wait for this person and how many are at work.
pub fn tally(at: AtWork) -> String {
    let own = [
        (at.waiting > 0).then(|| tn!("mod.waiting", at.waiting)),
        (at.working > 0).then(|| tn!("mod.working", at.working)),
    ];
    let mut all: Vec<String> = own.into_iter().flatten().collect();
    if at.others > 0 {
        all.push(match all.is_empty() {
            true => tn!("mod.others_work", at.others),
            false => tn!("mod.of_others", at.others),
        });
    }
    match all.is_empty() {
        true => t!("mod.all_quiet").into(),
        false => all.join(" · "),
    }
}
/// What a session does with an issue, as a list says it. One that waits for an answer is said by its
/// question, and one that does nothing is not worth a word there.
pub fn life_of(s: &State, i: &Issue) -> Option<Line> {
    let line = s.lives.issue(i)?;
    let asked = s.sel.is_empty() && s.db.questions(&i.id).is_some();
    match line.standing {
        Standing::Idle => None,
        Standing::Needs if asked => None,
        _ => Some(line),
    }
}
/// The questions about an issue that wait for this person. A press opens the first of them.
pub fn questions(s: &State, i: &Issue) -> Option<El> {
    // While issues are picked a press picks.
    let (first, n) = s.db.questions(&i.id).filter(|_| s.sel.is_empty())?;
    let words = asked(n);
    let label = t!("now.asked_about", words = words, number = i.number());
    let act = Act::Question(first.into());
    let t = &s.t;
    let e = row()
        .h(24.0)
        .px(6.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(dot(6.0, t.needs.glyph))
        .child(low(txt(words, META, t.ink2)))
        .key(format!("questions-{}", i.id))
        .role("button")
        .label(label);
    Some(focusable(e.on_press(on(act)), t))
}
/// The people that a question about an issue waits for when it is not this person's to answer. It is
/// no button, because only they can answer it.
pub fn elsewhere(s: &State, i: &Issue) -> Option<String> {
    let who = s.db.waits_for(&i.id);
    (!who.is_empty()).then(|| t!("asks.waits_for", who = who.join(", ")))
}
/// The one place that turns the number into words.
pub fn asked(n: usize) -> String {
    tn!("now.asked", n)
}
/// Marks the row the keyboard is on. The parent row is at least 36 high.
pub fn tick(t: &Tokens) -> El {
    el().pin(Some(0.0), Some(8.0), None, Some(8.0))
        .w(2.0)
        .radius(1.0)
        .fill(t.accent.mark)
        .inert()
}
pub fn health_ink(t: &Tokens, h: Health) -> Color {
    match h {
        Health::On => t.done.ink,
        Health::Risk => t.blocked.ink,
        Health::Off => t.needs.ink,
        Health::Unknown => t.ink3,
    }
}
pub fn diamond(t: &Tokens, reached: bool, size: f32) -> El {
    if reached {
        return ic(&icons::DIAMOND_FULL, size, t.ink);
    }
    // Filled inside, so a bar's edge never runs through a mark that sits on it.
    el().size(size, size)
        .child(ic(&icons::DIAMOND_FULL, size, t.plate))
        .child(ic(&icons::DIAMOND, size, t.ink).absolute(0.0, 0.0))
}
/// Share of issues done, always beside the words.
pub fn progress_ring(t: &Tokens, done: usize, total: usize) -> El {
    let (track, ink) = (t.line2, t.ink2);
    let v = if total == 0 {
        0.0
    } else {
        done as f32 / total as f32
    };
    let arc = |from: f32, to: f32| {
        // Polyline fine enough for a 12 pt circle at any scale.
        let n = 48;
        (0..=n)
            .map(|k| {
                let a = (from + (to - from) * k as f32 / n as f32) * std::f32::consts::TAU
                    - std::f32::consts::FRAC_PI_2;
                format!(
                    "{}{:.3} {:.3}",
                    if k == 0 { "M" } else { "L" },
                    8.0 + 6.0 * a.cos(),
                    8.0 + 6.0 * a.sin()
                )
            })
            .collect::<String>()
    };
    let mut shape = Shape::new().stroke_svg(&arc(0.0, 1.0), 2.0, rune::LineCap::Butt, track);
    if v > 0.0 {
        shape = shape.stroke_svg(&arc(0.0, v), 2.0, rune::LineCap::Round, ink);
    }
    rune::canvas(shape).size(16.0, 16.0)
}
/// The two ways a deal ends.
fn ended(t: &Tokens, won: bool) -> El {
    let (e, name) = match won {
        true => (ring(t, St::Done), t!("model.won")),
        false => (disc(t, t.idle, &icons::DISC_CROSS), t!("model.lost")),
    };
    row()
        .size(16.0, 16.0)
        .items_center()
        .justify_center()
        .child(e.role("image").label(name))
}
pub fn glyph(s: &State, g: &Glyph) -> Option<El> {
    let t = &s.t;
    Some(match g {
        Glyph::None => return None,
        Glyph::Icon(i) => ic(i, 16.0, t.ink3),
        Glyph::Ring(st) => ring(t, *st),
        Glyph::Ended(how) => ended(t, *how == StageKind::Won),
        Glyph::Far(n) => progress_ring(t, (*n).into(), 100),
        Glyph::Prio(p) => prio(t, *p),
        Glyph::Badge(w) => badge(s, w),
        Glyph::Bead(b) => bead16(t, *b),
    })
}

/// A due date, and in another colour once it is over.
pub(super) fn due_text(s: &State, d: &Due, style: TextStyle) -> El {
    let late = d.day < s.db.timeline.today;
    let ink = if late { s.t.needs.ink } else { s.t.ink3 };
    txt(worded(&d.label), num(style), ink)
}

/// The logo a name brings, else the plain icon of what it names. One box for all of them, in every
/// list, so the words behind them start on one line.
pub fn logo(t: &Tokens, name: &str, plain: &'static Icon) -> El {
    let plain = || ic(plain, 14.0, t.ink3);
    let mark = crate::marks::known(name, 16.0, t.ink2).unwrap_or_else(plain);
    row()
        .size(16.0, 16.0)
        .items_center()
        .justify_center()
        .child(mark)
}

// ── Badges ─────────────────────────────────────────────────────────────────
/// Person: circle, one letter. Agent: the logo of its tool.
pub fn badge(s: &State, who: &str) -> El {
    badge_sized(s, who, 18.0)
}
pub fn badge_sized(s: &State, who: &str, size: f32) -> El {
    let t = &s.t;
    let (human, short, name, client) = match s.db.person(who) {
        Some(w) => (
            w.human,
            w.short.as_str(),
            w.name.as_str(),
            w.client.as_str(),
        ),
        None => (true, "–", t!("lists.nobody"), ""),
    };
    let large = size > 20.0;
    let font =
        TextStyle::new(if large { 12.0 } else { 9.5 }, 600.0).lh(if large { 14.0 } else { 11.0 });
    let mut face = el().size(size, size).items_center().justify_center();
    // In a row a logo stands bare: a plate around it would leave it too small to read.
    if human || large {
        face = face
            .radius(if human { size / 2.0 } else { 7.0 })
            .fill(t.plate)
            .border(1.0, t.line2);
    }
    face.child(if human {
        txt(short, font, t.ink2)
    } else {
        let names = [client, name, who];
        if large {
            crate::marks::agent_colored(t, &names, size - 8.0)
        } else {
            crate::marks::agent(&names, 16.0, t.ink2)
        }
    })
    .role("image")
    .label(if human {
        name.to_string()
    } else {
        t!("widgets.agent", name = name)
    })
}
/// "Draft" stands where the number will be.
pub fn draft_badge(t: &Tokens) -> El {
    row()
        .h(18.0)
        .items_center()
        .px(5.0)
        .radius(4.0)
        .border(1.0, t.line2)
        .child(txt(t!("widgets.draft"), KEY, t.ink2))
}
pub fn number(t: &Tokens, i: &Issue, style: TextStyle, c: Color) -> El {
    if i.draft {
        draft_badge(t)
    } else {
        let e = txt(i.number(), num(style), c);
        if style.size < BODY.size { low(e) } else { e }
    }
}

// ── Controls ───────────────────────────────────────────────────────────────
pub enum Cap<'a> {
    T(&'a str),
    I(&'static Icon),
}
pub fn cap<'a>(t: &Tokens, c: impl IntoIterator<Item = Cap<'a>>, on_solid: bool) -> El {
    let (ink, line) = if on_solid {
        (t.on, t.on_line)
    } else {
        (t.ink3, t.line)
    };
    let e = row()
        .h(18.0)
        .min_w(18.0)
        .px(5.0)
        .gap(3.0)
        .items_center()
        .justify_center()
        .radius(4.0)
        .border(1.0, line);
    e.children(c.into_iter().map(|c| match c {
        Cap::T(s) => txt(s, KEY, ink),
        Cap::I(i) => ic(i, 10.0, ink),
    }))
}
/// Keys that are pressed at the same time, such as "cmd ret".
fn chord(keys: &str) -> bool {
    ["cmd ", "Ctrl ", "Shift ", "Alt "]
        .iter()
        .any(|k| keys.starts_with(k))
}
/// The keys of a control, always after its words: "ret", "J K", "cmd ret". What is pressed at the same
/// time is one pill.
pub fn caps(t: &Tokens, keys: &str, on_solid: bool) -> Vec<El> {
    let mac = cfg!(target_os = "macos");
    let key = |k| match k {
        "ret" => Cap::I(&icons::REPLY),
        "cmd" if mac => Cap::I(&icons::CMD),
        "cmd" => Cap::T(t!("widgets.ctrl")),
        "Shift" if mac => Cap::I(&icons::SHIFT),
        "anywhere" => Cap::T(anywhere::keys()),
        k => Cap::T(k),
    };
    let each = keys.split_whitespace().map(key);
    if chord(keys) {
        vec![cap(t, each, on_solid)]
    } else {
        each.map(|k| cap(t, [k], on_solid)).collect()
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Secondary,
    Quiet,
    Primary,
}
pub fn focusable(e: El, t: &Tokens) -> El {
    e.focus_ring(2.0, 1.0, t.accent.mark)
}
/// 28 high button with optional icon and key cap.
pub fn button(
    t: &Tokens,
    kind: Kind,
    icon_: Option<&'static Icon>,
    label: &str,
    keys: &str,
    act: Act,
) -> El {
    let press = on(act);
    button_press(t, kind, icon_, label, keys, move |s, tx| {
        if kind == Kind::Quiet {
            return press(s, tx);
        }
        s.press(|s| press(s, tx));
    })
}

pub(super) fn button_press(
    t: &Tokens,
    kind: Kind,
    icon_: Option<&'static Icon>,
    label: &str,
    keys: &str,
    press: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    let (ink, glyph) = match kind {
        Kind::Primary => (t.on, t.on),
        Kind::Secondary => (t.ink, t.ink2),
        Kind::Quiet => (t.ink2, t.ink2),
    };
    let mut e = motion::press(row())
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(6.0);
    e = match kind {
        Kind::Primary => e.fill(t.accent.solid).hover_fill(t.accent.hover),
        Kind::Secondary => e.fill(t.control).border(1.0, t.line2).hover_fill(t.hover),
        Kind::Quiet => e.hover_fill(t.hover),
    };
    if let Some(i) = icon_ {
        e = e.child(ic(i, 14.0, glyph));
    }
    e = e
        .child(txt(label, MEDIUM, ink))
        .children(caps(t, keys, kind == Kind::Primary));
    focusable(e.role("button").label(label).on_press(press), t)
}
/// The switch that keeps something from everybody else. It says who sees it now.
pub fn private(t: &Tokens, on_: bool, act: Act) -> El {
    let (icon, who) = match on_ {
        true => (&icons::LOCK, t!("widgets.private")),
        false => (&icons::USERS, t!("overlays.team")),
    };
    let e = row()
        .key("private")
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .child(ic(icon, 14.0, t.ink2))
        .child(txt(who, META_M, t.ink))
        .role("switch")
        .label(t!("widgets.private"))
        .checked(on_);
    let e = if on_ { e.fill(t.selected) } else { e };
    // Whoever writes the title goes on writing it.
    focusable(e.on_press(on(act)).preserve_focus_on_press(true), t)
}
pub fn lock(t: &Tokens, on_: bool) -> Option<El> {
    on_.then(|| {
        ic(&icons::LOCK, 12.0, t.ink3)
            .key("lock")
            .role("image")
            .label(t!("widgets.private"))
    })
}
/// 22 high, inside a row or card: "Approve" on drafts, and what takes access away.
pub fn micro(t: &Tokens, label: &str, name: String, act: Act) -> El {
    edged(t, label, t.ink, act).label(name)
}
pub fn edged(t: &Tokens, label: &str, c: Color, act: Act) -> El {
    let e = motion::press(row())
        .h(22.0)
        .px(8.0)
        .items_center()
        .radius(6.0)
        .fill(t.control)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .child(txt(label, META_M, c));
    focusable(e.role("button").label(label).on_press(on(act)), t)
}
/// Quiet action in a table row or header. No edge at all, a fill under the pointer.
pub fn ghost(t: &Tokens, label: &str, c: Color, act: Act) -> El {
    let e = motion::press(row())
        .h(24.0)
        .px(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(txt(label, META_M, c));
    focusable(e.role("button").label(label).on_press(on(act)), t)
}
/// What a menu of an open issue hangs below. The "+" stands at the end of its line, and a menu below
/// it would lie over the list beside the panel, so it takes the whole line.
pub fn below(anchor: &str) -> String {
    match anchor {
        "prop-more" => "props".into(),
        key => key.into(),
    }
}
pub fn icon_button(t: &Tokens, i: &'static Icon, name: &str, act: Act) -> El {
    icon_press(t, i, name, on(act))
}
pub(super) fn icon_press(
    t: &Tokens,
    i: &'static Icon,
    name: &str,
    press: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    let e = motion::press(el())
        .size(28.0, 28.0)
        .radius(6.0)
        .items_center()
        .justify_center()
        .hover_fill(t.hover)
        .hover_group()
        .child(ic(i, 16.0, t.ink3).group_color(t.ink));
    let e = e.role("button").label(name);
    focusable(tip(e, name).on_press(press), t)
}
/// The tooltip of "New issue, C": the words, then the keys as caps.
pub fn tip(e: El, name: &str) -> El {
    let (words, keys) = name.rsplit_once(", ").unwrap_or((name, ""));
    let at = if chord(keys) { '\n' } else { ' ' };
    e.help(words)
        .help_keys(keys.split(at).filter(|k| !k.is_empty()))
}
/// A text action in tables and headers.
pub fn link(t: &Tokens, label: &str, c: Color, act: Act) -> El {
    link_of(t, label, txt(label, MEDIUM, c), act)
}
/// The same where the label may have less room than it needs.
pub fn link_cut(t: &Tokens, label: &str, c: Color, act: Act) -> El {
    link_of(t, label, cut(label, MEDIUM, c), act)
        .min_w(0.0)
        .shrink()
}
fn link_of(t: &Tokens, label: &str, words: El, act: Act) -> El {
    let e = row()
        .radius(4.0)
        .hover_group()
        .child(words.group_color(t.ink));
    focusable(e.role("button").label(label).on_press(on(act)), t)
}
/// 28 high segmented control: one edge around all parts, a fill behind the active one, never accent.
pub fn segment(t: &Tokens, name: &str, parts: Vec<(Option<El>, String, bool, Act)>) -> El {
    parts_of(t, name, parts, true, false).h(28.0)
}
/// The same with icons only. Their names are read out and shown under the pointer.
pub fn segment_icons(t: &Tokens, name: &str, parts: Vec<(Option<El>, String, bool, Act)>) -> El {
    parts_of(t, name, parts, false, false).h(28.0)
}
/// The same where it may have less room than its parts need. They go on in a second line.
pub fn segments(t: &Tokens, name: &str, parts: Vec<(Option<El>, String, bool, Act)>) -> El {
    parts_of(t, name, parts, true, false)
        .py(2.0)
        .max_w_full()
        .flex_wrap()
}
/// The same in a dialog where no key of its own chooses a part, so Tab goes there.
pub fn segments_by_tab(t: &Tokens, name: &str, parts: Vec<(Option<El>, String, bool, Act)>) -> El {
    parts_of(t, name, parts, true, true)
        .py(2.0)
        .max_w_full()
        .flex_wrap()
}
fn parts_of(
    t: &Tokens,
    name: &str,
    parts: Vec<(Option<El>, String, bool, Act)>,
    words: bool,
    tab: bool,
) -> El {
    row()
        .px(2.0)
        .gap(2.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .role("radiogroup")
        .label(name)
        .children(parts.into_iter().map(|(g, label, active, act)| {
            let mut e = row().h(22.0).px(9.0).gap(6.0).items_center().radius(3.0);
            e = if active {
                e.fill(t.selected).border(1.0, t.accent.mark)
            } else {
                e.hover_fill(t.hover).held(t.pressed)
            };
            if let Some(g) = g {
                e = e.child(g);
            }
            let c = if active { t.ink } else { t.ink3 };
            e = if words {
                e.child(txt(&label, num(MEDIUM), c))
            } else {
                e.help(&*label)
            };
            let e = e.role("radio").checked(active).label(label);
            let e = e.on_press(on(act));
            let e = if tab {
                e.focusable(true).press_on_return()
            } else {
                e
            };
            focusable(e, t)
        }))
}
pub fn checkbox(t: &Tokens, checked: bool) -> El {
    let e = el()
        .size(14.0, 14.0)
        .radius(4.0)
        .items_center()
        .justify_center();
    if checked {
        e.fill(t.accent.solid).child(ic(&icons::TICK, 10.0, t.on))
    } else {
        e.border(1.5, t.idle)
    }
}
/// Issue label, gray and without a dot.
pub fn tag(t: &Tokens, s: &str) -> El {
    row()
        .h(18.0)
        .px(5.0)
        .items_center()
        .radius(4.0)
        .fill(t.plate)
        .child(low(cut(s, META, t.ink3)))
}
pub fn pr_chip(t: &Tokens, n: u32, st: PrState, words: bool) -> El {
    let i = if st == PrState::Merged {
        &icons::MERGED
    } else {
        &icons::PR
    };
    let mut e = row()
        .h(22.0)
        .px(7.0)
        .gap(5.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .child(ic(i, 12.0, t.ink2))
        .child(low(txt(format!("#{n}"), num(META), t.ink2)));
    if words {
        e = e.child(low(txt(st.name(), META, t.ink2)));
    }
    e
}
/// Ring, ID, title. Shows the live status wherever it stands.
pub fn issue_chip(s: &State, id: &str, title: bool) -> El {
    let t = &s.t;
    let Some(i) = s.db.issue(id) else { return el() };
    let mut e = row()
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .max_w_full()
        .child(issue_ring(t, i))
        .child(number(t, i, MEDIUM, t.ink));
    if title {
        e = e.child(cut(&i.title, MEDIUM, t.ink)).min_w(0.0).shrink();
    }
    focusable(
        e.role("button")
            .label(format!("{} {}", i.number(), i.title))
            .on_press(on(Act::Open(id.into()))),
        t,
    )
}
/// A field for text of several lines. Enter begins a new one, and Ctrl/Cmd+Enter sends. Its key is one
/// of `keys::LINES`. Text higher than `most` scrolls.
pub fn lines(input: El, most: f32) -> El {
    col()
        .max_h(most)
        .scroll(ScrollSpec::default())
        .child(input.wrap().return_inserts_newline(true))
}
/// Border, focus halo and padding around a text input.
pub fn field(t: &Tokens, input: El, focused: bool) -> El {
    field_after(t, None, input, focused)
}
/// The same with something in front of the text.
pub fn field_after(t: &Tokens, front: Option<El>, input: El, focused: bool) -> El {
    let e = row()
        // A click beside the text goes into the text too.
        .role("textbox")
        .min_h(36.0)
        .pl(12.0)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .fill(t.field);
    let e = if focused {
        e.border(1.0, t.accent.mark)
            .outline(3.0, 0.0, t.accent.tint)
    } else {
        e.border(1.0, t.line2)
    };
    motion::still(e.children(front).child(input.grow(1.0).min_w(0.0)))
}

// ── Surfaces ───────────────────────────────────────────────────────────────
/// The 1 pt specular line along the top edge of a glass pane. Draws nothing in other themes.
pub fn sheen(t: &Tokens, e: El) -> El {
    if !t.glass() {
        return e;
    }
    e.child(
        el().pin(Some(10.0), Some(0.0), Some(10.0), None)
            .h(1.0)
            .linear_gradient(std::f32::consts::FRAC_PI_2, t.specular())
            .inert(),
    )
}
/// Fill, edge, blur, top light and shadow of everything that floats.
pub fn overlay(t: &Tokens, e: El) -> El {
    let mut e = e.fill(t.overlay).border(1.0, t.line2).radius(12.0);
    if t.glass() {
        e = e.backdrop_blur(t.overlay_blur());
    }
    for s in t.overlay_shadow() {
        e = e.box_shadow(s);
    }
    e
}
/// A surface that floats above others without being a dialog: a press, a wheel turn or the pointer
/// on it reaches nothing below. Only its own buttons act.
pub fn solid(e: El) -> El {
    // With `hit` alone Rune still lets a press through.
    e.hit().on_hover(|_: &mut State| {})
}
/// 44 high header: title, divider and tabs, tools on the right.
pub fn header(t: &Tokens, title: &str, tabs: Vec<(String, bool, Act)>, tools: Vec<El>) -> El {
    header_in(t, title, tabs, tools, f32::MAX)
}
/// The same where people name the tabs. `room` is what is left for them, about.
pub fn header_in(
    t: &Tokens,
    title: &str,
    tabs: Vec<(String, bool, Act)>,
    tools: Vec<El>,
    room: f32,
) -> El {
    let mut e = head(t)
        .pr(16.0)
        .child(txt(title, BOLD, t.ink).role("heading"));
    if !tabs.is_empty() {
        e = e.children(tab_strip(t, tabs, room));
    }
    e.child(gap()).children(tools)
}
/// What a tab takes with the space after it.
fn tab_width(name: &str) -> f32 {
    rune::text::measure(name, &[], MEDIUM, None).0.ceil() + 20.0
}
/// Whether all of these stand side by side in `room`.
pub fn tabs_fit(tabs: &[(String, bool, Act)], room: f32) -> bool {
    tabs.iter().map(|x| tab_width(&x.0)).sum::<f32>() <= room
}
/// The divider and the tabs of a header. No name is cut: tabs that do not fit in `room` stand on the
/// next page of the strip, which moves by whole pages. Only a name wider than all of `room` ends
/// with an ellipsis.
pub fn tab_strip(t: &Tokens, tabs: Vec<(String, bool, Act)>, room: f32) -> [El; 2] {
    let mut pages: Vec<(f32, Vec<El>)> = vec![];
    for (l, active, act) in tabs {
        let w = tab_width(&l).min(room.max(0.0));
        let x = row().h(26.0).max_w(w - 2.0).px(9.0).mr(2.0);
        let x = x.items_center().radius(6.0);
        let (x, c) = if active {
            (x.key("tab-on").fill(t.selected), t.ink)
        } else {
            (x.hover_fill(t.hover).held(t.pressed), t.ink3)
        };
        let x = x.child(cut(&l, MEDIUM, c)).role("tab").checked(active);
        let view = match &act {
            Act::View(id) => Some(id.clone()),
            _ => None,
        };
        let x = focusable(x.label(l).on_press(on(act)), t);
        // All and Active are no views somebody saved, so theirs has no entries and does not open.
        let x = match view {
            Some(id) => actions::menu(x, On::View(id)),
            None => x,
        };
        match pages.last_mut() {
            Some((all, page)) if *all + w <= room => {
                *all += w;
                page.push(x);
            }
            _ => pages.push((w, vec![x])),
        }
    }
    let wide = pages.iter().fold(0.0, |w: f32, p| w.max(p.0));
    let page = |(_, page): (f32, Vec<El>)| {
        let page = row().w(wide).children(page);
        page.scroll_snap_align(rune::ScrollSnapAlign::Start)
    };
    let strip = row().key("tabs").w(wide).py(4.0).scroll_x();
    [
        el().size(1.0, 16.0).ml(6.0).mr(2.0).fill(t.line2),
        strip
            .scroll_snap_type(rune::ScrollSnapType::x_mandatory())
            .children(pages.into_iter().map(page)),
    ]
}
pub fn head(t: &Tokens) -> El {
    row()
        .h(44.0)
        .window_drag()
        .pl(16.0)
        .pr(10.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
}
/// Handles stay in one piece when a line wraps: their hyphens become non-breaking ones.
pub fn whole(s: &State, text: &str) -> String {
    s.db.who
        .iter()
        .filter(|w| !w.human && w.name.contains('-') && text.contains(&w.name))
        .fold(text.to_string(), |t, w| {
            t.replace(&w.name, &w.name.replace('-', "\u{2011}"))
        })
}
/// Agents write Markdown. A row in a list has room for a few words, so the signs around bold words and
/// before a heading go. Only for a glance: whoever agrees to a text sees it as it is.
pub fn glance(text: &str) -> String {
    let marks = text.len() - text.trim_start_matches('#').len();
    let heading = text[marks..].strip_prefix(' ');
    let mut rest = heading.filter(|_| (1..=6).contains(&marks)).unwrap_or(text);
    let mut out = String::new();
    while let Some(at) = rest.find("**") {
        let before = rest[..at].chars().next_back();
        let before = before.or_else(|| out.chars().next_back());
        let after = &rest[at + 2..];
        // "2**10**2" is no bold word, and neither is a part of "src/**/*.rs and dist/**/*.js".
        let end = after.find("**").filter(|end| {
            let (word, next) = (&after[..*end], after[end + 2..].chars().next());
            !word.is_empty()
                && word.trim() == word
                && before.is_none_or(|c| c.is_whitespace() || "(\"'„“‚‘".contains(c))
                && next.is_none_or(|c| c.is_whitespace() || ".,:;!?)\"'“”‘’".contains(c))
        });
        out.push_str(&rest[..at]);
        match end {
            Some(end) => {
                out.push_str(&after[..end]);
                rest = &after[end + 2..];
            }
            None => {
                out.push_str("**");
                rest = after;
            }
        }
    }
    let all = out + rest;
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// Table screens: flush with the header's title, 8 beside the rows, which pad 8 themselves.
pub fn tables(key: &str) -> (El, El) {
    (
        scroll(key),
        col().w_full().max_w(1400.0).px(8.0).pt(12.0).pb(64.0),
    )
}
/// Title line above a table, on the same left edge as its cells.
pub fn table_title(t: &Tokens, title: &str) -> El {
    row()
        .min_h(40.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(txt(title, BOLD, t.ink).role("heading"))
}
pub fn empty(t: &Tokens, title: &str, body: &str, more: Option<El>) -> El {
    col()
        .w_full()
        .py(96.0)
        .items_center()
        .child(txt(title, LEAD, t.ink))
        .child(
            para(body, BODY, t.ink3)
                .align(rune::Align::Center)
                .max_w(320.0),
        )
        .children(more.map(|m| m.mt(6.0)))
}
/// Table head cells and rows share these widths. Zero means "take the rest", below 1 is a share of
/// what the fixed columns leave.
pub fn table_head(t: &Tokens, cells: &[(&str, f32)]) -> El {
    row()
        .h(27.0)
        .px(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .children(cells.iter().enumerate().map(|(n, (c, w))| {
            let e = cell(*w, row().child(cut(*c, META, t.ink3)));
            // The last column is right-aligned, like its values.
            if n + 1 == cells.len() {
                e.pr(0.0).justify_end()
            } else {
                e
            }
        }))
}
pub fn cell(w: f32, e: El) -> El {
    let e = e.items_center().gap(8.0).pr(12.0);
    if w == 0.0 {
        e.grow(1.0).min_w(0.0)
    } else if w < 1.0 {
        e.grow(w * 10.0).w(0.0).min_w(0.0)
    } else {
        e.w(w)
    }
}
pub fn table_row(t: &Tokens) -> El {
    row()
        .h(45.0)
        .px(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
}
