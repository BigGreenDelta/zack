//! The 24-hour pulse above Heute's list (`crate::pulse`): one line, open to the tasks behind it.
use super::*;
use crate::api::pulse::PulseTask;

pub(super) fn strip(state: &State) -> Option<El> {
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
    .join(" · ");
    let open = state.pulse.open;
    let line_row = row()
        .w_full()
        .h(40.0)
        .pr(4.0)
        .center_y()
        .radius(14.0)
        .fill(fill_1())
        .border(1.0, line())
        .child(
            row()
                .key("pulse-toggle")
                .role("button")
                .label(&summary)
                .expanded(open)
                .focusable(true)
                .press_on_return()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .pl(16.0)
                .pr(10.0)
                .gap(10.0)
                .center_y()
                .radius(14.0)
                .hover_fill(fill_1())
                .focus_ring(2.0, -1.0, strom().alpha(0.7))
                .on_press_tx(|state: &mut State, _| state.pulse.open = !state.pulse.open)
                // The mark a row carries when an agent made it.
                .child(icon(&icons::SPARK, 11.0, agent_ink()))
                .child(label(&summary, META_STRONG, text_1()).truncate().grow(1.0).min_w(0.0))
                .child(icon(&icons::CHEVRON, 12.0, text_3()).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 })),
        )
        .child(round("pulse-hide", messages::desktop_lists_pulse_hide(), &icons::CLOSE, |state, tx| {
            state.pulse.hide();
            tx.blur();
        }));
    let mut strip = col().key("pulse").role("region").label(messages::web_tasks_pulse_label()).w_full().gap(8.0).pb(12.0).child(line_row);
    if open {
        strip = strip
            .children((!done.is_empty()).then(|| group(messages::web_tasks_pulse_done_group(), &done)))
            .children((!free.is_empty()).then(|| group(messages::web_tasks_pulse_unblocked_group(), &free)));
    }
    Some(strip)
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
            .px(16.0)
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
    col().w_full().child(label(title, EYEBROW, text_3()).px(16.0).pb(2.0)).children(rows)
}
