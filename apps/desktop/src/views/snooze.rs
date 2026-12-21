//! The menu behind H on the Inbox (`crate::snooze`), hanging from the card's "Später" key hint.
use super::{popup, *};
use crate::{
    api::InboxItem,
    snooze::{self, FIELD, Reading},
};
use rune::{Align, Side};

const TRIGGER: &str = "snooze-open";

/// The key hint under the card, which is also the button for it.
pub(super) fn trigger(state: &State, item: &InboxItem) -> Option<El> {
    let open = state.snooze.is_some();
    state.snoozable(item).then(|| {
        row()
            .key(TRIGGER)
            .role("button")
            .label(messages::web_inbox_snooze())
            .expanded(open)
            .focusable(true)
            .press_on_return()
            .h(28.0)
            .px(6.0)
            .radius(8.0)
            .gap(6.0)
            .center_y()
            .fill(if open { fill_2() } else { Color::TRANSPARENT })
            .hover_fill(fill_1())
            .focus_ring(2.0, 1.0, strom().alpha(0.7))
            .on_press_tx(|state: &mut State, tx| {
                state.open_snooze(false, tx);
            })
            .child(keycap(&crate::keys::hint("inbox.snooze")))
            .child(label(messages::web_inbox_snooze(), META, if open { text_2() } else { text_3() }))
    })
}

pub(super) fn menu(state: &State) -> Option<El> {
    let menu = state.snooze.as_ref()?;
    let mut content: Vec<El> = menu
        .presets
        .into_iter()
        .enumerate()
        .map(|(index, (caption, at))| {
            let when = if index == 0 { snooze::clock(at) } else { snooze::day(at) };
            popup::choice(
                &format!("snooze-{}", index + 1),
                caption,
                None,
                None,
                vec![label(when, META, text_2()), keycap(&(index + 1).to_string())],
                move |state, tx| state.snooze_until(at, tx),
            )
        })
        .collect();
    let typed = !menu.text.text.trim().is_empty();
    let (reading, ink) = match menu.reading {
        _ if !typed => (String::new(), text_2()),
        Reading::Asking => (String::new(), text_2()),
        Reading::Unknown => (messages::web_inbox_snooze_unknown().into(), text_2()),
        Reading::Past => (messages::web_inbox_snooze_past().into(), glut_ink()),
        Reading::At(at) => (snooze::moment(at), text_2()),
    };
    content.push(popup::below(
        col()
            .w_full()
            .gap(4.0)
            .child(
                popup::field(&menu.text, FIELD, messages::web_inbox_snooze_typed(), messages::web_inbox_snooze_placeholder())
                    .on_edit(|state: &mut State| &mut state.snooze.as_mut().unwrap().text)
                    .on_submit(State::snooze_enter),
            )
            // Its line is always there, so the menu does not grow while someone types.
            .child(label(reading, META, ink).role("status").h(18.0).px(4.0)),
    ));
    Some(popup::surface("snooze-menu", messages::web_inbox_snooze_title(), 288.0, (TRIGGER, Side::Top, Align::Center), State::close_snooze, content))
}

pub fn scene(state: &mut State) {
    super::inbox_scene(state);
    state.assume_presented();
    state.open_snooze(true, &mut Tx::default());
}
