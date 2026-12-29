//! The sheet to draw on.
use super::overlays::{close, layer};
use super::widgets::*;
use crate::state::pad::{Do, HIGH, WIDE};
use crate::state::*;
use rune::{El, SurfaceFit, col, el, row};

pub fn view(s: &State, room: (f32, f32)) -> El {
    let t = &s.t;
    let (wide, high) = (WIDE as f32, HIGH as f32);
    let share = ((room.0 - 48.0) / wide).min((room.1 - 160.0) / high);
    let share = share.min(0.7);
    let mut paper = el()
        .key("pad")
        .size((wide * share).round(), (high * share).round())
        .cursor(rune::Cursor::Crosshair)
        .role("image")
        .label(t!("linear-edit.drawing"))
        .on_drag(|s: &mut State, d, tx| {
            tx.instant();
            s.pad.draw(d);
        });
    if let Some(p) = &s.pad.shown {
        paper = paper.pixels_fit(p, SurfaceFit::Fill);
    }
    let none = s.pad.is_empty();
    let off = |e: El| {
        if none {
            e.opacity(0.4).disabled(true)
        } else {
            e
        }
    };
    let word =
        |name: &str, keys: &str, act: Do| off(button(t, Kind::Quiet, None, name, keys, act.into()));
    let add = button(
        t,
        Kind::Primary,
        None,
        t!("linear-edit.add_to_issue"),
        "cmd ret",
        Do::Add.into(),
    );
    let bar = row()
        .h(52.0)
        .px(12.0)
        .gap(4.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
        .child(word(t!("actions.undo"), "Z", Do::Back).key("pad-back"))
        .child(word(t!("linear-edit.clear"), "", Do::Clear).key("pad-clear"))
        .child(gap())
        .child(button(
            t,
            Kind::Quiet,
            None,
            t!("overlays.close"),
            "",
            Act::CloseOverlay,
        ))
        .child(off(add).key("pad-add"));
    let body = col()
        .key("dialog")
        .role("dialog")
        .label(t!("linear-edit.draw"))
        .child(col().clip_rounded(12.0).child(paper).child(bar))
        .modal_tx(true, close);
    let scrim = col()
        .absolute(0.0, 0.0)
        .size(room.0, room.1)
        .items_center()
        .justify_center()
        .fill(t.scrim)
        .child(overlay(t, body));
    layer(room, scrim)
}
