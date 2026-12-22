//! The small surface that hangs from the control that opened it (snooze, a project's health):
//! a press beside it or Esc closes it, and the page behind rests while it is open.
use super::*;
use rune::{Align, Side};

pub(super) fn surface(key: &str, title: &str, width: f32, at: (&str, Side, Align), close: fn(&mut State, &mut Tx), content: Vec<El>) -> El {
    let (anchor, side, align) = at;
    el().key(format!("{key}-layer"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .modal_trap()
        .on_escape(close)
        .child(layer().on_press_tx(close))
        .child(
            floating_overlay(
                col().key(key).role("dialog").label(title).w(width).padding(6.0).gap(1.0).radius(14.0).anchored(anchor, side, align, 6.0),
            )
            .child(label(title, EYEBROW, text_2()).px(10.0).pt(6.0).pb(4.0))
            .children(content),
        )
}

/// One choice: what leads, its name with a quieter line under it, and what stands at its end.
pub(super) fn choice(key: &str, caption: &str, hint: Option<&str>, lead: Option<El>, tail: Vec<El>, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .w_full()
        .min_h(36.0)
        .px(10.0)
        .py(if hint.is_some() { 6.0 } else { 0.0 })
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .hover_fill(fill_2())
        .press_fill(fill_1())
        .focus_ring(2.0, -1.0, strom().alpha(0.7))
        .on_press_tx(press)
        .children(lead)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(label(caption, STRONG, text_1()).truncate())
                .children(hint.map(|hint| label(hint, META, text_2()).truncate())),
        )
        .children(tail)
}

/// The text field under the choices, set apart by a hairline. On a menu's lighter ground the
/// tertiary ink falls under 4.5:1, so its hint takes the secondary one.
pub(super) fn field(value: &TextEdit, key: &str, caption: &str, hint: &str) -> El {
    well(text_input(value, META).key(key).label(caption).single_line().w_full().h(36.0).px(10.0).py(9.0).radius(10.0).color(text_1()))
        .placeholder(hint, text_2())
}

pub(super) fn below(content: El) -> El {
    col().w_full().px(4.0).pb(4.0).gap(6.0).child(el().w_full().h(1.0).mt(5.0).fill(line())).child(content)
}
