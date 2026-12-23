//! The 24-hour pulse on Heute (`crate::pulse`): a fact in the line under the title, which unfolds
//! to the tasks behind it.
use super::*;
use crate::api::pulse::PulseTask;

pub(super) fn fact(state: &State) -> Option<El> {
    let pulse = state.pulse.shown()?;
    let (done, free): (Vec<_>, Vec<_>) = (pulse.done().collect(), pulse.unblocked.iter().collect());
    let summary = [
        (!done.is_empty()).then(|| match pulse.completed_by_people.is_empty() {
            true => messages::web_tasks_pulse_done(done.len()),
            false => messages::web_tasks_pulse_done_all(done.len()),
        }),
        (!free.is_empty()).then(|| messages::web_tasks_pulse_unblocked(free.len())),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let open = state.pulse.open;
    Some(
        bar::link_frame("pulse-toggle", &summary, |state: &mut State, _| state.pulse.open = !state.pulse.open)
            .expanded(open)
            .child(label(&summary, bar::fact_style(), if open { text_1() } else { text_2() }).truncate().min_w(0.0)),
    )
}

/// The tasks behind it, above the day's list, until they are folded or hidden.
pub(super) fn open(state: &State) -> Option<El> {
    let pulse = state.pulse.shown().filter(|_| state.pulse.open)?;
    let (done, free): (Vec<_>, Vec<_>) = (pulse.done().collect(), pulse.unblocked.iter().collect());
    let hide = ghost("pulse-hide", messages::desktop_lists_pulse_hide(), None, |state: &mut State, tx: &mut Tx| {
        state.pulse.hide();
        tx.blur();
    });
    Some(col().w_full().px(16.0).pb(14.0).child(
        tile(col().key("pulse").role("region").label(messages::web_tasks_pulse_label()).w_full().px(4.0).py(12.0).gap(10.0).radius(18.0))
            .children((!done.is_empty()).then(|| group(messages::web_tasks_pulse_done_group(), &done)))
            .children((!free.is_empty()).then(|| group(messages::web_tasks_pulse_unblocked_group(), &free)))
            .child(row().px(12.0).child(hide)),
    ))
}

fn group(title: &str, tasks: &[&PulseTask]) -> El {
    let rows = tasks.iter().map(|task| {
        let num = task.num;
        row()
            .key(format!("pulse-task-{num}"))
            .role("button")
            .label(&task.title)
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(36.0)
            .px(12.0)
            .gap(10.0)
            .center_y()
            .radius(10.0)
            .hover_fill(fill_1())
            .focus_ring(2.0, -1.0, strom().alpha(0.7))
            .on_press_tx(move |state: &mut State, tx| state.open_task(num, tx))
            .child(label(format!("Z-{num}"), MONO, text_3()))
            .child(label(&task.title, META, text_1()).truncate().grow(1.0).min_w(0.0))
            .children(task.by_handle.as_ref().map(|by| label(format!("@{by}"), MONO, text_2())))
    });
    col().w_full().child(label(title, EYEBROW, text_3()).px(12.0).pb(2.0)).children(rows)
}
