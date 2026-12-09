use crate::i18n::messages;
use super::*;
use super::time::{capacity_bar, modal_shell, quiet, task_choice_widget, time_section};
use crate::{
    State, Submitted,
    api::{Edit, time::*},
    time::{AddRowFormState, CalendarDrag, CalendarDragMode, EntrySeed, TimeSubmitted},
};
use rune::{Drag, Phase, ScrollSpec, Tx, col, el, row};

// ---------------------------------------------------------------------------
// WeekView & WeekGrid (`Week.tsx`)
// ---------------------------------------------------------------------------

pub fn week_view(state: &State) -> El {
    col()
        .w_full()
        .gap(14.0)
        .child(match &state.time.day_week {
            None => quiet(messages::desktop_time_week_loading()),
            Some(Err(err)) => label(err.one_line(), META, glut()).wrap().role("status"),
            Some(Ok(sheet)) => week_grid(state, sheet, false),
        })
}

pub fn week_grid(state: &State, sheet: &Timesheet, review: bool) -> El {
    let data = state.model.data.as_ref();
    let today = state.time_today();
    let me = data.map(|d| d.me.handle.as_str()).unwrap_or("");
    let owner = state.time_is_owner();
    let actor = state.time.week_actor.as_deref();
    let may_edit = !review
        && (actor.is_none() || actor == Some(me) || owner)
        && sheet.state != "approved";

    let mut rows = sheet.rows.clone();
    if !review {
        for extra in &state.time.extras {
            if !rows.iter().any(|r| {
                r.project.as_ref().map(|p| p.slug.as_str())
                    == extra.project.as_ref().map(|p| p.slug.as_str())
                    && r.task.as_ref().map(|t| t.num) == extra.task.as_ref().map(|t| t.num)
            }) {
                rows.push(extra.clone());
            }
        }
    }

    let badge_color = match sheet.state.as_str() {
        "approved" => minze(),
        "rejected" => bernstein(),
        _ => text_2(),
    };
    let status_pill = super::lists::capsule(week_state_label(&sheet.state), badge_color);
    let title = if review {
        messages::desktop_time_timesheet_for_week(week_number(&sheet.week))
    } else {
        messages::desktop_time_timesheet().into()
    };

    // Header row: label column + 7 days + Summe
    let mut header_row = row()
        .w_full()
        .pb(6.0)
        .gap(4.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(label(messages::desktop_time_project_task(), META_STRONG, text_2()).grow(1.0).min_w(160.0));
    for (i, day) in sheet.days.iter().enumerate() {
        let is_today = day == &today;
        header_row = header_row.child(
            col()
                .w(62.0)
                .items_center()
                .child(label(
                    short_weekday(i.min(6)),
                    META_STRONG,
                    if is_today { strom() } else { text_2() },
                ))
                .child(label(short_ddmm(day), KEY, text_3())),
        );
    }
    header_row = header_row.child(
        row()
            .w(64.0)
            .justify_end()
            .child(label(messages::desktop_time_total(), META_STRONG, text_2())),
    );

    let mut table = col().key("week-grid").w_full().gap(2.0).child(header_row);

    for (row_idx, row_data) in rows.iter().enumerate() {
        let proj_name = row_data
            .project
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or(messages::desktop_time_no_project());
        let proj_hue = row_data
            .project
            .as_ref()
            .and_then(|rp| data?.projects.iter().find(|p| p.slug == rp.slug))
            .map(|p| project_hue(data, p))
            .unwrap_or_else(silber);
        let mut label_col = col().grow(1.0).min_w(160.0).gap(2.0).child(
            row()
                .gap(6.0)
                .center_y()
                .child(bead(proj_hue, 6.0))
                .child(label(proj_name, META_STRONG, text_1()).truncate().min_w(0.0)),
        );
        if let Some(task) = &row_data.task {
            label_col = label_col.child(
                label(&task.title, KEY, text_3())
                    .pl(12.0)
                    .truncate()
                    .min_w(0.0),
            );
        }

        let mut line_el = row()
            .key(format!("week-row-{}", row_data.row_key()))
            .w_full()
            .py(6.0)
            .gap(4.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], line())
            .child(label_col);

        let rkey = row_data.row_key();
        for (col_idx, day) in sheet.days.iter().enumerate() {
            let secs = row_data.seconds.get(col_idx).copied().unwrap_or(0);
            let editing_this = !review
                && state
                    .time
                    .cell_edit
                    .as_ref()
                    .is_some_and(|c| c.row_key == rkey && c.col == col_idx);
            let locked = state
                .time
                .settings
                .as_ref()
                .and_then(|s| s.locked_until.as_deref())
                .is_some_and(|l| day.as_str() <= l);
            let unavailable = !may_edit || locked || day.as_str() > today.as_str();
            let weekend_bg = if col_idx > 4 { fill_1() } else { Color::TRANSPARENT };

            let cell_el = if editing_this {
                let cell = state.time.cell_edit.as_ref().unwrap();
                col()
                    .w(62.0)
                    .gap(2.0)
                    .child(
                        input(&cell.input, "week-cell-input", messages::desktop_time_duration(), "0:00")
                            .w(62.0)
                            .h(34.0)
                            .px(6.0)
                            .py(6.0)
                            .on_edit(|s: &mut State| &mut s.time.cell_edit.as_mut().unwrap().input)
                            .on_submit(|s: &mut State, tx| s.time_commit_cell(false, tx)),
                    )
                    .children(cell.error.as_ref().map(|e| label(e, KEY, glut()).truncate()))
            } else {
                let text = if secs > 0 {
                    format_duration(secs, false)
                } else {
                    "–".into()
                };
                let mut btn = el()
                    .key(format!("week-cell-{row_idx}-{col_idx}"))
                    .role("button")
                    .label(format!("{proj_name} · {} · {text}", day_label(day, true)))
                    .focusable(!unavailable)
                    .press_on_return()
                    .w(62.0)
                    .h(34.0)
                    .center()
                    .radius(8.0)
                    .fill(weekend_bg)
                    .hover_fill(if unavailable { weekend_bg } else { fill_2() })
                    .focus_ring(2.0, 1.0, strom().alpha(0.7))
                    .child(label(
                        text,
                        MONO,
                        if secs > 0 { text_1() } else { text_3() },
                    ));
                if !unavailable {
                    btn = btn.on_press_tx(move |s: &mut State, tx| {
                        s.time_open_cell(row_idx, col_idx, tx);
                    });
                }
                btn
            };
            line_el = line_el.child(cell_el);
        }

        let row_sum: i64 = row_data.seconds.iter().sum();
        line_el = line_el.child(
            row()
                .w(64.0)
                .justify_end()
                .child(label(format_duration(row_sum, false), MONO, text_1())),
        );
        table = table.child(line_el);
    }

    // Footer totals row
    let mut foot = row()
        .w_full()
        .py(8.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .radius(10.0)
        .fill(fill_1())
        .child(label(messages::desktop_time_grand_total(), META_STRONG, text_1()).grow(1.0).min_w(160.0));
    for total in &sheet.day_totals {
        foot = foot.child(
            el().w(62.0)
                .center()
                .child(label(format_duration(*total, false), MONO, text_1())),
        );
    }
    foot = foot.child(
        row()
            .w(64.0)
            .justify_end()
            .child(label(format_duration(sheet.total_seconds, false), MONO, text_1())),
    );
    table = table.child(foot);

    let mut grid_body = col().w_full().gap(10.0);
    if let Some(note) = sheet.approval.as_ref().and_then(|a| a.note.as_deref()) {
        if !note.is_empty() {
            grid_body = grid_body.child(label(note, META, bernstein()).wrap());
        }
    }
    grid_body = grid_body.child(table);
    if rows.is_empty() {
        grid_body = grid_body.child(quiet(messages::desktop_time_week_empty()));
    }
    if may_edit {
        let mut bar = row().w_full().flex_wrap().gap(8.0).center_y().child(ghost(
            "week-add-row",
            messages::desktop_time_add_row(),
            Some(&icons::PLUS),
            |s: &mut State, _| {
                s.time.add_row = Some(AddRowFormState {
                    project: None,
                    task: Default::default(),
                    error: None,
                });
            },
        ));
        if actor.is_none() || actor == Some(me) {
            bar = bar.child(ghost(
                "week-copy-menu",
                messages::desktop_time_copy_previous_week(),
                Some(&icons::COPY),
                |s: &mut State, _| s.time.copy_menu = !s.time.copy_menu,
            ));
            if state.time.copy_menu {
                bar = bar
                    .child(ghost("week-copy-rows", messages::desktop_time_rows_only(), None, |s: &mut State, tx| {
                        s.time_copy_last_week(false, tx);
                    }))
                    .child(ghost(
                        "week-copy-all",
                        messages::desktop_time_rows_and_time(),
                        None,
                        |s: &mut State, tx| s.time_copy_last_week(true, tx),
                    ));
            }
        }
        grid_body = grid_body.child(bar);
    }

    let capacity: i64 = sheet.target.as_ref().map(|t| t.iter().sum()).unwrap_or_else(|| sheet.capacity_seconds.iter().sum());
    let mut sum_body = col().w_full().gap(10.0);
    if sheet.target.is_some() {
        sum_body = sum_body.child(capacity_bar(sheet.total_seconds, capacity));
    } else {
        sum_body = sum_body.child(label(
            messages::desktop_time_hours_in_week(format_duration(sheet.total_seconds, false), week_number(&sheet.week)),
            STRONG,
            text_1(),
        ));
    }

    if !review
        && (actor.is_none() || actor == Some(me))
        && matches!(sheet.state.as_str(), "open" | "rejected")
    {
        let future = sheet.week.as_str() > monday(&today).as_str();
        sum_body = sum_body.child(
            row()
                .w_full()
                .flex_wrap()
                .gap(10.0)
                .center_y()
                .child(
                    label(
                        messages::desktop_time_submit_optional(),
                        META,
                        text_2(),
                    )
                    .grow(1.0)
                    .wrap(),
                )
                .child(
                    primary(
                        state,
                        "week-submit",
                        messages::desktop_time_submit_week(),
                        166.0,
                        State::time_submit_week,
                    )
                    .disabled(state.pending.is_some() || future),
                ),
        );
    } else if !review && owner && sheet.state == "approved" {
        let reopen_actor = sheet.actor.clone();
        let reopen_week = sheet.week.clone();
        sum_body = sum_body.child(
            row()
                .w_full()
                .justify_end()
                .child(ghost(
                    "week-reopen",
                    messages::desktop_time_reopen_week(),
                    None,
                    move |s: &mut State, tx| {
                        s.time_reopen_week(reopen_actor.clone(), reopen_week.clone(), tx);
                    },
                )),
        );
    }

    col()
        .w_full()
        .gap(14.0)
        .child(time_section(Some(&title), Some(status_pill), grid_body))
        .child(time_section(
            Some(messages::desktop_time_weekly_total()),
            Some(label(
                messages::desktop_time_hours_out_of(format_duration(capacity, false), format_duration(sheet.total_seconds, false)),
                MONO,
                text_2(),
            )),
            sum_body,
        ))
}

pub fn add_row_modal(state: &State, form: &AddRowFormState, look: Look) -> El {
    let data = state.model.data.as_ref();
    let mut proj_row = row().w_full().flex_wrap().gap(5.0);
    if let Some(data) = data {
        for p in &data.projects {
            let slug = p.slug.clone();
            let active = form.project.as_deref() == Some(slug.as_str());
            let mut btn = ghost(
                &format!("addrow-proj-{slug}"),
                &p.name,
                None,
                move |s: &mut State, _| {
                    if let Some(f) = s.time.add_row.as_mut() {
                        f.project = Some(slug.clone());
                        f.task.clear();
                        f.error = None;
                    }
                },
            );
            if active {
                btn = lit(btn);
            }
            proj_row = proj_row.child(btn);
        }
    }
    let body = col()
        .w_full()
        .gap(12.0)
        .child(label(messages::labels_field_project(), META, text_2()))
        .child(proj_row)
        .child(task_choice_widget(
            state,
            &form.task,
            "addrow-task",
            messages::desktop_time_search_task_optional(),
            form.project.as_deref(),
            |s: &mut State| &mut s.time.add_row.as_mut().unwrap().task.query,
            |s: &mut State, chosen, _| {
                if let Some(f) = s.time.add_row.as_mut() {
                    if let Some(c) = chosen {
                        if let Some(p) = c.project.clone() {
                            f.project = Some(p);
                        }
                        f.task.value = Some(c);
                        f.task.query.clear();
                        f.task.hits.clear();
                    } else {
                        f.task.clear();
                    }
                }
            },
        ))
        .children(
            form.error
                .as_ref()
                .map(|err| label(err, META, glut()).wrap().role("status")),
        )
        .child(row().w_full().justify_end().child(primary(
            state,
            "addrow-submit",
            messages::desktop_time_add_row(),
            156.0,
            State::time_add_week_row,
        )));
    modal_shell(
        "add-row-modal",
        messages::desktop_time_add_row(),
        520.0,
        look,
        |s, tx| {
            s.time.add_row = None;
            tx.blur();
        },
        body,
    )
}

// ---------------------------------------------------------------------------
// CalendarView (`Calendar.tsx`) — 7-day timeline with overlap lanes & drag
// ---------------------------------------------------------------------------

const PX_PER_MINUTE: f32 = 0.85;
const HOUR_HEIGHT: f32 = 60.0 * PX_PER_MINUTE;

fn ms_to_px(ms: i64) -> f32 {
    (ms as f32 / 60_000.0) * PX_PER_MINUTE
}

fn px_to_ms(px: f32) -> i64 {
    ((px / PX_PER_MINUTE) * 60_000.0).round() as i64
}

pub fn calendar_view(state: &State) -> El {
    let week = &state.time.week;
    let today = state.time_today();
    let zone = state.time_zone();
    let data = state.model.data.as_ref();

    let entries = state
        .time
        .day_entries
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|p| &p.entries[..])
        .unwrap_or(&[]);
    let dates: Vec<String> = (0..7).map(|i| plus_days(week, i)).collect();
    let now_ms = state
        .time
        .clock
        .map(|c| c.now_ms(state.shell.clock))
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let days = calendar_layout(entries, &dates, zone, now_ms);

    // Column headers (Mon-Sun)
    let mut col_heads = row()
        .w_full()
        .pl(52.0)
        .pb(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], line());
    for (idx, d) in days.iter().enumerate() {
        let is_today = d.date == today;
        let date_click = d.date.clone();
        col_heads = col_heads.child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .py(4.0)
                .items_center()
                .border_sides([0.0, 0.0, 0.0, 1.0], line())
                .role("button")
                .label(messages::desktop_time_log_time_on_day(day_label(&d.date, true)))
                .help(messages::desktop_time_log_time_on_day_help())
                .focusable(true)
                .press_on_return()
                .hover_fill(fill_1())
                .on_press_tx(move |s: &mut State, tx| {
                    s.time_open_log_modal(
                        EntrySeed {
                            date: Some(date_click.clone()),
                            start: Some(format!("{date_click}T09:00")),
                            end: Some(format!("{date_click}T10:00")),
                            ..Default::default()
                        },
                        tx,
                    );
                })
                .child(label(
                    format!("{} {}", short_weekday(idx.min(6)), short_ddmm(&d.date)),
                    META_STRONG,
                    if is_today { strom() } else { text_2() },
                )),
        );
    }

    // Working-day window starting at 07:00 (or earlier if an entry starts before 07:00) through 22:00
    let start_hour: usize = days
        .iter()
        .flat_map(|d| d.blocks.iter().map(move |b| ((b.start_ms - d.start_ms).max(0) / 3_600_000) as usize))
        .min()
        .map(|h| h.min(7))
        .unwrap_or(7);
    let end_hour: usize = 22;
    let span_hours = end_hour.saturating_sub(start_hour).max(1);
    let total_height = span_hours as f32 * HOUR_HEIGHT;
    let mut ruler = el().w(52.0).min_w(52.0).h(total_height);
    for h in start_hour..end_hour {
        let y = (h - start_hour) as f32 * HOUR_HEIGHT + if h == start_hour { 2.0 } else { -7.0 };
        ruler = ruler.child(
            el().absolute(6.0, y)
                .child(label(format!("{h:02}:00"), KEY, text_3())),
        );
    }

    let mut grid_cols = row().grow(1.0).min_w(0.0).h(total_height);
    for (day_idx, day) in days.iter().enumerate() {
        let mut day_col = el()
            .key(format!("cal-day-{}", day.date))
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .h(total_height)
            .border_sides([0.0, 0.0, 0.0, 1.0], line());

        // Hour grid lines (clickable 1-hour slots to add entries at that time)
        for h in start_hour..end_hour {
            let slot_date = day.date.clone();
            let start_str = format!("{slot_date}T{h:02}:00");
            let end_h = (h + 1).min(23);
            let end_m = if h == 23 { 59 } else { 0 };
            let end_str = format!("{slot_date}T{end_h:02}:{end_m:02}");
            day_col = day_col.child(
                el().pin(Some(0.0), Some((h - start_hour) as f32 * HOUR_HEIGHT), Some(0.0), None)
                    .h(HOUR_HEIGHT)
                    .border_sides([1.0, 0.0, 0.0, 0.0], line())
                    .hover_fill(Color::WHITE.alpha(0.03))
                    .on_press_tx(move |s: &mut State, tx| {
                        s.time_open_log_modal(
                            EntrySeed {
                                date: Some(slot_date.clone()),
                                start: Some(start_str.clone()),
                                end: Some(end_str.clone()),
                                ..Default::default()
                            },
                            tx,
                        );
                    }),
            );
        }

        // Render entry blocks positioned by start/end
        for block in &day.blocks {
            let entry = &block.entry;
            let is_dragging = state
                .time
                .calendar_drag
                .as_ref()
                .is_some_and(|d| d.entry.id == entry.id);
            let (disp_start, disp_end) = if is_dragging {
                let d = state.time.calendar_drag.as_ref().unwrap();
                let shift = px_to_ms(d.delta_y);
                match d.mode {
                    CalendarDragMode::Move => (d.start_ms + shift, d.end_ms + shift),
                    CalendarDragMode::Start => {
                        ((d.start_ms + shift).min(d.end_ms - QUARTER_MS), d.end_ms)
                    }
                    CalendarDragMode::End => {
                        (d.start_ms, (d.end_ms + shift).max(d.start_ms + QUARTER_MS))
                    }
                }
            } else {
                (block.start_ms, block.end_ms)
            };

            let origin_ms = day.start_ms + start_hour as i64 * 3_600_000;
            let top = ms_to_px(disp_start - origin_ms).max(0.0);
            let height = ms_to_px(disp_end - disp_start).max(20.0);
            let overlap = block.lanes > 1;
            let hue = entry
                .project
                .as_ref()
                .and_then(|ep| data?.projects.iter().find(|p| p.slug == ep.slug))
                .map(|p| project_hue(data, p))
                .unwrap_or_else(strom);
            let border_color = if overlap { bernstein() } else { strom() };
            let locked = freeze_reason(entry, state.time.settings.as_ref(), zone, &[]).is_some();
            let can_drag = entry.ended_at.is_some() && !locked;

            let click_id = entry.id.clone();
            let drag_entry = entry.clone();
            let b_start = block.start_ms;
            let b_end = block.end_ms;

            let time_text = format!(
                "{}–{}",
                clock_time(&entry.started_at, zone),
                entry
                    .ended_at
                    .as_deref()
                    .map(|e| clock_time(e, zone))
                    .unwrap_or_else(|| messages::desktop_time_running_lower().into()),
            );

            let mut card = col()
                .key(format!("cal-block-{}", entry.id))
                .role("button")
                .label(format!("{} · {time_text}", entry_label(entry)))
                .help(format!(
                    "{}{}",
                    entry_label(entry),
                    if overlap { messages::desktop_time_overlap_suffix() } else { "" }
                ))
                .focusable(true)
                .press_on_return()
                .grow(1.0)
                .min_w(0.0)
                .h(height)
                .px(6.0)
                .py(3.0)
                .radius(8.0)
                .fill(hue.alpha(0.22))
                .border_sides([0.0, 0.0, 0.0, 2.0], border_color)
                .hover_fill(hue.alpha(0.32))
                .on_press_tx(move |s: &mut State, _| {
                    s.time.calendar_entry = Some(click_id.clone());
                })
                .child(label(entry_label(entry), KEY, text_1()).truncate())
                .children((height >= 32.0).then(|| label(time_text, KEY, text_2()).truncate()));

            if can_drag {
                let d_e = drag_entry.clone();
                card = card.on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                    handle_calendar_drag(
                        s,
                        drag,
                        CalendarDragMode::Move,
                        d_e.clone(),
                        day_idx,
                        b_start,
                        b_end,
                        tx,
                    );
                });
                let end_e = drag_entry;
                card = card.child(
                    el().key(format!("cal-resize-end-{}", entry.id))
                        .pin(Some(4.0), None, Some(4.0), Some(0.0))
                        .h(6.0)
                        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                            handle_calendar_drag(
                                s,
                                drag,
                                CalendarDragMode::End,
                                end_e.clone(),
                                day_idx,
                                b_start,
                                b_end,
                                tx,
                            );
                        }),
                );
            }

            let mut lane_row = row()
                .pin(Some(2.0), Some(top), Some(2.0), None)
                .h(height)
                .gap(2.0);
            if block.lane > 0 {
                lane_row = lane_row.child(el().grow(block.lane as f32));
            }
            lane_row = lane_row.child(card);
            let trailing = block.lanes.saturating_sub(block.lane + 1);
            if trailing > 0 {
                lane_row = lane_row.child(el().grow(trailing as f32));
            }
            day_col = day_col.child(lane_row);
        }

        // Empty week: show one dashed ghost block at 10:00 on the first weekday (messages::desktop_time_drag_here())
        if entries.is_empty() && day_idx == 0 {
            let g_date = day.date.clone();
            day_col = day_col.child(
                row()
                    .key("cal-ghost-block")
                    .role("button")
                    .label(messages::desktop_time_drag_here())
                    .focusable(true)
                    .press_on_return()
                    .pin(Some(4.0), Some((10usize.saturating_sub(start_hour)) as f32 * HOUR_HEIGHT), Some(4.0), None)
                    .h(HOUR_HEIGHT)
                    .px(8.0)
                    .center_y()
                    .radius(8.0)
                    .border(1.0, strom().alpha(0.45))
                    .fill(strom().alpha(0.06))
                    .hover_fill(strom().alpha(0.14))
                    .on_press_tx(move |s: &mut State, tx| {
                        s.time_open_log_modal(
                            EntrySeed {
                                date: Some(g_date.clone()),
                                start: Some(format!("{g_date}T10:00")),
                                end: Some(format!("{g_date}T11:00")),
                                ..Default::default()
                            },
                            tx,
                        );
                    })
                    .child(label(messages::desktop_time_drag_here(), KEY, text_2())),
            );
        }

        grid_cols = grid_cols.child(day_col);
    }

    let scroll_area = col()
        .key("calendar-scroll")
        .w_full()
        .h(540.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(row().w_full().child(ruler).child(grid_cols));

    let mut page = col().w_full().gap(10.0);
    if !state.time.calendar_hint_dismissed {
        page = page.child(
            row()
                .key("calendar-hint")
                .w_full()
                .px(12.0)
                .py(7.0)
                .gap(8.0)
                .center_y()
                .radius(10.0)
                .fill(fill_1())
                .border(1.0, line())
                .child(
                    label(
                        messages::desktop_time_calendar_help(),
                        KEY,
                        text_2(),
                    )
                    .grow(1.0)
                    .wrap(),
                )
                .child(ghost("cal-hint-close", messages::desktop_time_dismiss_help(), None, |s: &mut State, _| {
                    s.time.calendar_hint_dismissed = true;
                })),
        );
    }
    if let Some(Err(err)) = &state.time.day_entries {
        page = page.child(label(err.one_line(), META, glut()).wrap().role("status"));
    }
    page.child(
        tile(col().w_full().radius(18.0))
            .child(col_heads)
            .child(scroll_area),
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_calendar_drag(
    state: &mut State,
    drag: &mut Drag,
    mode: CalendarDragMode,
    entry: TimeEntry,
    day_idx: usize,
    start_ms: i64,
    end_ms: i64,
    tx: &mut Tx,
) {
    match drag.phase {
        Phase::Down => {
            state.time.calendar_drag = Some(CalendarDrag {
                mode,
                entry,
                origin_day_idx: day_idx,
                start_ms,
                end_ms,
                delta_x: 0.0,
                delta_y: 0.0,
            });
        }
        Phase::Move => {
            if let Some(d) = state.time.calendar_drag.as_mut() {
                d.delta_x = drag.dx;
                d.delta_y = drag.dy;
            }
        }
        Phase::Up => {
            let Some(d) = state.time.calendar_drag.take() else {
                return;
            };
            if d.delta_x.hypot(d.delta_y) < 4.0 {
                return;
            }
            let shift_ms = px_to_ms(d.delta_y);
            let col_shift = if d.mode == CalendarDragMode::Move {
                (d.delta_x / 130.0).round() as i64
            } else {
                0
            };
            let day_shift_ms = col_shift * 86_400_000;
            let orig_s = crate::api::parse_time(&d.entry.started_at)
                .map(|t| t.timestamp_millis())
                .unwrap_or(d.start_ms);
            let orig_e = d
                .entry
                .ended_at
                .as_deref()
                .and_then(crate::api::parse_time)
                .map(|t| t.timestamp_millis())
                .unwrap_or(d.end_ms);
            let length = (orig_e - orig_s).max(QUARTER_MS);
            let (new_s, new_e) = match d.mode {
                CalendarDragMode::Move => {
                    let s = snap_calendar(orig_s + shift_ms + day_shift_ms);
                    (s, s + length)
                }
                CalendarDragMode::Start => {
                    let s = snap_calendar(orig_s + shift_ms).min(orig_e - QUARTER_MS);
                    (s, orig_e)
                }
                CalendarDragMode::End => {
                    let e = snap_calendar(orig_e + shift_ms).max(orig_s + QUARTER_MS);
                    (orig_s, e)
                }
            };
            if new_s != orig_s || new_e != orig_e {
                state.submit(
                    Edit::Time(TimeEdit::Update {
                        id: d.entry.id,
                        project: None,
                        task: None,
                        description: None,
                        billable: None,
                        start: Some(ms_to_iso(new_s)),
                        end: Some(ms_to_iso(new_e)),
                    }),
                    Submitted::Time(TimeSubmitted::UpdateEntry),
                    tx,
                );
            }
        }
    }
}
