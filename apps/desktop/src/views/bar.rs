//! What stands between a page's title and its content, the same on every page (the web's
//! `MetaLine`, `Toolbar`, `ViewSwitcher` and `Menu`): one quiet line of facts, then at most one
//! row of controls, all of one height.
use super::context::{self, Item};
use super::*;
use std::rc::Rc;

/// The height of everything in a row of controls.
pub(super) const CONTROL: f32 = 34.0;

/// A page's left edge inside its pane: rows keep 16 points of their own beside it.
/// Classic's stands in the middle of the window's side of the rail, and what is wider starts at
/// the same place and grows to the right.
pub(super) fn edge(look: Look) -> f32 {
    if theme::is_classic() { ((look.width - 760.0 - 32.0) / 2.0).max(classic_margin(look)) } else { 8.0 }
}

fn classic_margin(look: Look) -> f32 {
    if look.width < 560.0 { 10.0 } else { 28.0 }
}

/// What a page of `max` points really gets, the 16 pt beside its text included.
pub(super) fn room(look: Look, max: f32) -> f32 {
    let right = if theme::is_classic() { classic_margin(look) } else { edge(look) };
    max.min(look.width - edge(look) - right).max(0.0)
}

/// Classic says its facts in the size of a lede.
pub(super) fn fact_style() -> TextStyle {
    if theme::is_classic() { LEDE } else { META }
}

/// Facts in one line with a middot between them. Each carries its dot in front, and the dot of
/// whatever starts a line falls outside the visible box, so a wrapped line never begins with one.
pub(super) fn meta(facts: Vec<El>) -> El {
    const DOT: f32 = 20.0;
    let facts = facts.into_iter().map(|fact| {
        row().min_w(0.0).center_y().child(row().w(DOT).min_w(DOT).justify_center().child(label("·", fact_style(), text_3()))).child(fact)
    });
    col().w_full().clip_rounded(0.0).child(row().ml(-DOT).w_full().min_h(26.0).center_y().flex_wrap().children(facts))
}

pub(super) fn fact(text: impl AsRef<str>) -> El {
    label(text, fact_style(), text_2()).truncate().min_w(0.0)
}

/// A fact that answers a press: plain text, underlined by a tint on hover.
pub(super) fn meta_link(key: &str, caption: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    link_frame(key, caption, press).child(label(caption, fact_style(), text_2()).truncate().min_w(0.0))
}

pub(super) fn link_frame(key: &str, caption: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .min_w(0.0)
        .h(26.0)
        .px(6.0)
        // The text, not the tint, stands on the line's rhythm.
        .mx(-6.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 0.0, strom().alpha(0.7))
        .on_press_tx(press)
}

/// A quiet way on, in the size of the text beside it: "Roadmap ›".
pub(super) fn text_link(key: &str, caption: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    link_frame(key, caption, press)
        .gap(4.0)
        .child(label(caption, META_STRONG, text_2()).truncate().min_w(0.0))
        .child(icon(&icons::CHEVRON, 11.0, text_3()))
}

/// The same, for what unfolds under the line it stands in.
pub(super) fn fold_link(key: &str, caption: &str, open: bool, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    link_frame(key, caption, press)
        .gap(5.0)
        .expanded(open)
        .child(label(caption, META_STRONG, if open { text_1() } else { text_2() }))
        .child(icon(&icons::CHEVRON, 11.0, text_3()).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }))
}

/// The row of controls above a list.
pub(super) fn toolbar(key: &str) -> El {
    row().key(key).w_full().gap(8.0).center_y().pb(14.0)
}

/// One switch: the segments of a page's tabs or of a choice.
pub(super) fn segments(children: Vec<El>) -> El {
    row()
        .h(CONTROL)
        .px(2.0)
        .gap(2.0)
        .center_y()
        .radius(999.0)
        .fill(theme::groove())
        .border(1.0, line())
        .children(children)
}

pub(super) fn segment(key: &str, caption: &str, help: &str, active: bool, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    segment_frame(key, caption, help, active)
        .on_press_tx(press)
        .child(label(caption, META_STRONG, if active { text_1() } else { text_2() }))
}

fn segment_frame(key: &str, caption: &str, help: &str, active: bool) -> El {
    let button = row()
        .key(key)
        .role("button")
        .label(caption)
        .apply(|e| if help == caption { e } else { e.help(help) })
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .h(28.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(999.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 0.0, strom().alpha(0.7));
    if active { button.fill(contrast().alpha(theme::pick(0.14, 0.1))) } else { button }
}

/// A page's tabs, with the rare views behind "…" at the end. When one of those is open the last
/// segment carries its name.
pub(super) struct More<'a> {
    pub key: &'a str,
    pub hint: &'a str,
    pub open: Option<&'a str>,
}

pub(super) fn tabs(key: &str, tabs: Vec<El>, more: Option<(More, Box<dyn Fn(&State) -> Vec<Item>>)>) -> El {
    let mut switch = segments(tabs.into_iter().map(|tab| tab.role("tab")).collect()).key(key).role("tablist");
    if let Some((more, items)) = more {
        let caption = more.open.unwrap_or(more.hint);
        let button = segment_frame(more.key, caption, more.hint, more.open.is_some());
        let button = match more.open {
            Some(open) => button.child(label(open, META_STRONG, text_1())).child(down()),
            None => button.child(icon(&icons::MORE, 14.0, text_2())),
        };
        switch = switch.child(opens(button, more.key, items));
    }
    row().w_full().pb(16.0).child(switch)
}

fn down() -> El {
    icon(&icons::CHEVRON, 11.0, text_3()).rotate(std::f32::consts::FRAC_PI_2)
}

/// One press opens the same menu a right-click does, under the control.
pub(super) fn opens(control: El, key: &str, items: impl Fn(&State) -> Vec<Item> + 'static) -> El {
    let (key, items) = (key.to_owned(), Rc::new(items));
    control.expanded(false).on_press_tx(move |_: &mut State, tx| {
        let (key, items) = (key.clone(), items.clone());
        tx.read_layout(key.clone(), move |state: &mut State, place, tx| {
            if let Some([x, y, _, h]) = place {
                let rows = items(state);
                context::show_under(state, [x, y + h + 6.0], rows, key, tx);
            }
        });
    })
}

/// A control of a toolbar: quiet, or in Strom while it narrows what is shown.
pub(super) fn control(key: &str, caption: &str, on: bool) -> El {
    row()
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .h(CONTROL)
        .px(13.0)
        .gap(7.0)
        .center_y()
        .radius(999.0)
        .fill(if on { strom().alpha(0.18) } else { fill_1() })
        .border(1.0, if on { strom().alpha(0.5) } else { line() })
        .hover_fill(if on { strom().alpha(0.24) } else { fill_2() })
        .press_scale(0.975)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
}

/// The same without its own ground, for a line that already has one: only what is on is lit.
pub(super) fn quiet(control: El, on: bool) -> El {
    if on || theme::is_classic() { control } else { control.px(10.0).fill(Color::TRANSPARENT).border(0.0, Color::TRANSPARENT).hover_fill(fill_1()) }
}

/// A control that opens a menu: what is chosen, then a chevron.
pub(super) fn menu(key: &str, caption: &str, on: bool, lead: Option<El>, items: impl Fn(&State) -> Vec<Item> + 'static) -> El {
    let button = control(key, caption, on)
        .children(lead)
        .child(label(caption, META_STRONG, if on { text_1() } else { text_2() }).truncate().min_w(0.0).max_w(220.0))
        .child(down());
    opens(button, key, items)
}

/// A search field in a toolbar.
pub(super) fn search(value: &TextEdit, key: &str, caption: &str, width: f32) -> El {
    well(
        text_input(value, META)
            .key(key)
            .label(caption)
            .single_line()
            .w(width)
            .min_w(width.min(140.0))
            .shrink()
            .h(CONTROL)
            .px(14.0)
            .py(8.0)
            .radius(999.0)
            .color(text_1()),
    )
    .placeholder(caption, text_2())
}
