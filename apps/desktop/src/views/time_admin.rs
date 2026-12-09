use super::*;
use super::time::{
    capacity_bar, checkbox, entry_line, modal_shell, quiet, range_picker, task_choice_widget,
    time_section,
};
use crate::{
    State,
    api::time::*,
    time::{
        ClientFormState, FindingDetailState, InvoiceConfirm, PersonRateForm, ProjectTimeForm,
        ReportDrillState, TimeSettingsDialog, WeekReviewState,
    },
};
use rune::{Color, col, el, row};
use std::collections::{BTreeMap, HashMap};

const DAY_NAMES: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

fn series_color(index: usize) -> Color {
    match index % 5 {
        0 => strom(),
        1 => minze(),
        2 => bernstein(),
        3 => silber(),
        _ => text_3(),
    }
}

// ---------------------------------------------------------------------------
// ReportView (`Report.tsx`)
// ---------------------------------------------------------------------------

pub fn report_view(state: &State) -> El {
    let today = state.time_today();
    let r = &state.time.report;
    let (from, to, valid) = state.time_report_range();
    let filter_count = [
        r.person.is_some(),
        r.project.is_some(),
        r.client.is_some(),
        r.task.value.is_some(),
        r.billable.is_some(),
        r.invoiced.is_some(),
    ]
    .into_iter()
    .filter(|&b| b)
    .count();

    let filter_label = if filter_count > 0 {
        format!("Filter ({filter_count})")
    } else {
        "Filter".into()
    };

    let picker = range_picker(
        "report",
        r.preset,
        &r.custom_from,
        &r.custom_to,
        &today,
        |s, preset| {
            if preset == RangePreset::Custom {
                let (f, t) = s.time.report.preset.bounds(&s.time_today());
                s.time.report.custom_from.text = f;
                s.time.report.custom_to.text = t;
            }
            s.time.report.preset = preset;
            s.time_load_report();
        },
        |s| &mut s.time.report.custom_from,
        |s| &mut s.time.report.custom_to,
        |s, _| s.time_load_report(),
    );

    let mut export_row = row().gap(6.0).center_y().child(ghost(
        "report-filter-toggle",
        &filter_label,
        None,
        |s: &mut State, _| s.time.report.show_filters = !s.time.report.show_filters,
    ));
    export_row = export_row.child(
        primary(
            state,
            "report-export-btn",
            "Export",
            106.0,
            |s: &mut State, _| s.time.report.export_menu = !s.time.report.export_menu,
        )
        .disabled(!valid || state.pending.is_some() || state.time.export_busy),
    );
    if r.export_menu {
        export_row = export_row
            .child(ghost("report-export-csv", "CSV", Some(&icons::DOWNLOAD), |s, tx| {
                s.time_export_report("csv", tx);
            }))
            .child(ghost("report-export-xlsx", "Excel", Some(&icons::DOWNLOAD), |s, tx| {
                s.time_export_report("xlsx", tx);
            }))
            .child(ghost("report-export-pdf", "PDF", Some(&icons::DOWNLOAD), |s, tx| {
                s.time_export_report("pdf", tx);
            }));
    }

    let mut page = col().w_full().gap(14.0).child(
        row()
            .w_full()
            .flex_wrap()
            .gap(10.0)
            .center_y()
            .child(picker)
            .child(el().grow(1.0))
            .child(export_row),
    );

    if r.show_filters {
        page = page.child(report_filters(state));
    }
    if !valid {
        page = page.child(
            label("Wähle ein Enddatum nach dem Startdatum.", META, glut())
                .wrap()
                .role("status"),
        );
    }

    if let Some(Ok(chart)) = &r.chart {
        page = page.child(time_section(
            Some("Stunden pro Tag"),
            None,
            stacked_chart(&chart.rows, &from, &to),
        ));
    }

    // Grouping controls (Ebene 1..3)
    let mut group_bar = row().flex_wrap().gap(8.0).center_y();
    for level in 0..3 {
        let current = r.groups.get(level).map(String::as_str).unwrap_or("");
        let display = if current.is_empty() {
            "Keine"
        } else {
            dimension_label(current)
        };
        let next_choice = move |s: &mut State| {
            let mut choices: Vec<String> = Vec::new();
            if level > 0 {
                choices.push(String::new());
            }
            let existing = s.time.report.groups.clone();
            for (k, _) in REPORT_DIMENSIONS {
                if existing.get(level).map(String::as_str) == Some(k)
                    || !existing.iter().any(|g| g == k)
                {
                    choices.push(k.into());
                }
            }
            let cur = existing.get(level).map(String::as_str).unwrap_or("");
            let pos = choices.iter().position(|c| c == cur).unwrap_or(0);
            let picked = choices[(pos + 1) % choices.len()].clone();
            if picked.is_empty() {
                s.time.report.groups.truncate(level);
            } else if level < s.time.report.groups.len() {
                s.time.report.groups[level] = picked;
            } else {
                s.time.report.groups.push(picked);
            }
            s.time_load_report();
        };
        group_bar = group_bar.child(ghost(
            &format!("report-group-{level}"),
            &format!("Ebene {}: {display}", level + 1),
            None,
            move |s: &mut State, _| next_choice(s),
        ));
    }

    let table_body = match &r.report {
        Some(Ok(report)) => report_table(state, report),
        Some(Err(err)) => label(err.one_line(), META, glut()).wrap().role("status"),
        None if valid => quiet("Auswertung wird geladen …"),
        None => el(),
    };

    page.child(time_section(Some("Auswertung"), Some(group_bar), table_body))
}

fn report_filters(state: &State) -> El {
    let data = state.model.data.as_ref();
    let r = &state.time.report;

    let mut person_pills = row().flex_wrap().gap(4.0).child(selected_pill(
        "rf-person-all",
        "Alle Personen",
        r.person.is_none(),
        |s| {
            s.time.report.person = None;
            s.time_load_report();
        },
    ));
    if let Some(data) = data {
        for a in data.actors.iter().filter(|a| !a.agent()) {
            let h = a.handle.clone();
            let active = r.person.as_deref() == Some(h.as_str());
            let title = if a.signed_in {
                a.name.clone()
            } else {
                format!("{} · noch nicht angemeldet", a.name)
            };
            person_pills = person_pills.child(selected_pill(
                &format!("rf-person-{h}"),
                &title,
                active,
                move |s| {
                    s.time.report.person = Some(h.clone());
                    s.time_load_report();
                },
            ));
        }
    }

    let mut proj_pills = row().flex_wrap().gap(4.0).child(selected_pill(
        "rf-proj-all",
        "Alle Projekte",
        r.project.is_none(),
        |s| {
            s.time.report.project = None;
            s.time_load_report();
        },
    ));
    if let Some(data) = data {
        for p in &data.projects {
            let slug = p.slug.clone();
            let active = r.project.as_deref() == Some(slug.as_str());
            proj_pills = proj_pills.child(selected_pill(
                &format!("rf-proj-{slug}"),
                &p.name,
                active,
                move |s| {
                    s.time.report.project = Some(slug.clone());
                    s.time_load_report();
                },
            ));
        }
    }

    let mut client_pills = row().flex_wrap().gap(4.0).child(selected_pill(
        "rf-client-all",
        "Alle Kunden",
        r.client.is_none(),
        |s| {
            s.time.report.client = None;
            s.time_load_report();
        },
    ));
    for c in &state.time.clients {
        let id = c.id.clone();
        let active = r.client.as_deref() == Some(id.as_str());
        client_pills = client_pills.child(selected_pill(
            &format!("rf-client-{id}"),
            &c.name,
            active,
            move |s| {
                s.time.report.client = Some(id.clone());
                s.time_load_report();
            },
        ));
    }

    let billable_pills = row()
        .gap(4.0)
        .child(selected_pill("rf-bill-all", "Alle", r.billable.is_none(), |s| {
            s.time.report.billable = None;
            s.time_load_report();
        }))
        .child(selected_pill("rf-bill-yes", "Abrechenbar", r.billable == Some(true), |s| {
            s.time.report.billable = Some(true);
            s.time_load_report();
        }))
        .child(selected_pill(
            "rf-bill-no",
            "Nicht abrechenbar",
            r.billable == Some(false),
            |s| {
                s.time.report.billable = Some(false);
                s.time_load_report();
            },
        ));

    let invoiced_pills = row()
        .gap(4.0)
        .child(selected_pill("rf-inv-all", "Alle", r.invoiced.is_none(), |s| {
            s.time.report.invoiced = None;
            s.time_load_report();
        }))
        .child(selected_pill("rf-inv-yes", "Abgerechnet", r.invoiced == Some(true), |s| {
            s.time.report.invoiced = Some(true);
            s.time_load_report();
        }))
        .child(selected_pill("rf-inv-no", "Offen", r.invoiced == Some(false), |s| {
            s.time.report.invoiced = Some(false);
            s.time_load_report();
        }));

    time_section(
        Some("Filter"),
        None,
        col()
            .w_full()
            .gap(10.0)
            .child(col().gap(4.0).child(label("Person", META, text_2())).child(person_pills))
            .child(col().gap(4.0).child(label("Projekt", META, text_2())).child(proj_pills))
            .child(col().gap(4.0).child(label("Kunde", META, text_2())).child(client_pills))
            .child(
                col().gap(4.0).child(label("Aufgabe", META, text_2())).child(task_choice_widget(
                    state,
                    &r.task,
                    "rf-task",
                    "Alle Aufgaben",
                    None,
                    |s| &mut s.time.report.task.query,
                    |s, chosen, _| {
                        s.time.report.task.value = chosen;
                        s.time.report.task.query.clear();
                        s.time.report.task.hits.clear();
                        s.time_load_report();
                    },
                )),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(16.0)
                    .child(col().gap(4.0).child(label("Abrechenbar", META, text_2())).child(billable_pills))
                    .child(col().gap(4.0).child(label("Rechnungsstatus", META, text_2())).child(invoiced_pills)),
            ),
    )
}

fn selected_pill(
    key: &str,
    caption: &str,
    active: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut btn = ghost(key, caption, None, move |s: &mut State, _| on_press(s));
    if active {
        btn = lit(btn);
    }
    btn
}

fn stacked_chart(rows: &[ReportRow], from: &str, to: &str) -> El {
    if rows.is_empty() {
        return quiet("Für diesen Zeitraum ist keine Zeit erfasst.");
    }
    let by_day: HashMap<&str, &ReportRow> = rows
        .iter()
        .filter_map(|r| r.key.as_deref().map(|k| (k, r)))
        .collect();
    let mut labels: Vec<String> = Vec::new();
    for r in rows {
        if r.rows.is_empty() {
            if !labels.iter().any(|l| l == "Zeit") {
                labels.push("Zeit".into());
            }
        } else {
            for child in &r.rows {
                if !labels.iter().any(|l| l == &child.label) {
                    labels.push(child.label.clone());
                }
            }
        }
    }
    let color_of = |name: &str| {
        let idx = labels.iter().position(|l| l == name).unwrap_or(0);
        series_color(idx)
    };
    let mut days = Vec::new();
    let mut cur = from.to_string();
    while cur.as_str() <= to && days.len() < 62 {
        days.push(cur.clone());
        cur = plus_days(&cur, 1);
    }
    let chart_days: Vec<String> = if rows.len() > 62 || days.last().map(String::as_str) != Some(to) {
        rows.iter().filter_map(|r| r.key.clone()).collect()
    } else {
        days
    };
    let max_secs = rows.iter().map(|r| r.seconds).max().unwrap_or(0).max(3600);
    let chart_h = 114.0f32;

    let mut bars = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .items_end()
        .border_sides([0.0, 0.0, 1.0, 0.0], line());

    for (idx, day) in chart_days.iter().enumerate() {
        let row_opt = by_day.get(day.as_str()).copied();
        let mut stack = col()
            .w(24.0)
            .h(chart_h)
            .justify_end()
            .radius(5.0);
        if let Some(r) = row_opt {
            if r.rows.is_empty() {
                let h = ((r.seconds as f32 / max_secs as f32) * chart_h).max(2.0);
                stack = stack.child(
                    el().w_full()
                        .h(h)
                        .fill(color_of("Zeit"))
                        .help(format!("{} · {} Std.", day_label(day, false), format_duration(r.seconds, false))),
                );
            } else {
                for seg in &r.rows {
                    let h = ((seg.seconds as f32 / max_secs as f32) * chart_h).max(2.0);
                    stack = stack.child(
                        el().w_full()
                            .h(h)
                            .fill(color_of(&seg.label))
                            .help(format!("{} · {} Std.", seg.label, format_duration(seg.seconds, false))),
                    );
                }
            }
        }
        let tick = if chart_days.len() <= 14 || idx % 4 == 0 {
            day.get(8..10).unwrap_or("")
        } else {
            ""
        };
        bars = bars.child(
            col()
                .grow(1.0)
                .min_w(20.0)
                .items_center()
                .gap(4.0)
                .child(stack)
                .child(label(tick, KEY, text_3()).h(16.0)),
        );
    }

    let y_axis = col()
        .h(chart_h)
        .justify_between()
        .child(label(format_duration(max_secs, false), KEY, text_3()))
        .child(label("0:00", KEY, text_3()));

    let mut legend = row().w_full().flex_wrap().gap(12.0);
    for l in &labels {
        legend = legend.child(
            row()
                .gap(6.0)
                .center_y()
                .child(bead(color_of(l), 7.0))
                .child(label(l, KEY, text_2())),
        );
    }

    col()
        .w_full()
        .gap(10.0)
        .child(row().w_full().gap(10.0).items_start().child(y_axis).child(bars))
        .child(legend)
}

fn report_table(state: &State, report: &ReportResult) -> El {
    let show_money = report.totals.amount_cents.is_some();
    let billed = report.totals.rounded_seconds != report.totals.seconds;
    let fmt_hours = |secs: i64| {
        if show_money {
            format_decimal_hours(secs)
        } else {
            format_duration(secs, false)
        }
    };

    let mut head = row()
        .w_full()
        .py(8.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(label("Gruppe", META_STRONG, text_2()).grow(1.0).min_w(140.0))
        .child(row().w(84.0).justify_end().child(label("Zeit", META_STRONG, text_2())))
        .child(row().w(96.0).justify_end().child(label("Abrechenbar", META_STRONG, text_2())));
    if billed {
        head = head.child(row().w(84.0).justify_end().child(label("Gerundet", META_STRONG, text_2())));
    }
    if show_money {
        head = head
            .child(row().w(104.0).justify_end().child(label("Betrag", META_STRONG, text_2())))
            .child(row().w(104.0).justify_end().child(label("Kosten", META_STRONG, text_2())));
    }

    let mut rows_out = Vec::new();
    render_report_rows(
        state,
        &report.rows,
        &[],
        billed,
        show_money,
        &fmt_hours,
        &mut rows_out,
    );
    let table = col().key("report-table").w_full().child(head).children(rows_out);

    let mut foot = row()
        .w_full()
        .py(10.0)
        .px(4.0)
        .gap(8.0)
        .radius(10.0)
        .fill(fill_1())
        .child(label("Gesamt", META_STRONG, text_1()).grow(1.0).min_w(140.0))
        .child(row().w(84.0).justify_end().child(label(fmt_hours(report.totals.seconds), MONO, text_1())))
        .child(
            row()
                .w(96.0)
                .justify_end()
                .child(label(fmt_hours(report.totals.billable_seconds), MONO, text_1())),
        );
    if billed {
        foot = foot.child(
            row()
                .w(84.0)
                .justify_end()
                .child(label(fmt_hours(report.totals.rounded_seconds), MONO, text_1())),
        );
    }
    if show_money {
        let curr = report.totals.currency.as_deref();
        foot = foot
            .child(
                row()
                    .w(104.0)
                    .justify_end()
                    .child(label(format_money(report.totals.amount_cents.unwrap_or(0), curr), MONO, text_1())),
            )
            .child(
                row()
                    .w(104.0)
                    .justify_end()
                    .child(label(format_money(report.totals.cost_cents.unwrap_or(0), curr), MONO, text_1())),
            );
    }
    table.child(foot)
}

fn render_report_rows(
    state: &State,
    rows: &[ReportRow],
    path: &[ReportRow],
    billed: bool,
    show_money: bool,
    fmt_hours: &impl Fn(i64) -> String,
    out: &mut Vec<El>,
) {
    for r in rows {
        let mut next_path = path.to_vec();
        next_path.push(r.clone());
        let path_key: String = next_path
            .iter()
            .map(|item| item.key.as_deref().unwrap_or("_"))
            .collect::<Vec<_>>()
            .join("/");
        let folded = state.time.report.collapsed.contains(&path_key);
        let indent = (path.len() as f32) * 14.0;
        let toggle_key = path_key.clone();
        let drill_row = r.clone();
        let drill_path = next_path.clone();

        let toggle = if !r.rows.is_empty() {
            ghost(
                &format!("rep-fold-{path_key}"),
                if folded { "+" } else { "−" },
                None,
                move |s: &mut State, _| {
                    if !s.time.report.collapsed.remove(&toggle_key) {
                        s.time.report.collapsed.insert(toggle_key.clone());
                    }
                },
            )
            .px(8.0)
            .h(24.0)
        } else {
            el().w(24.0)
        };

        let mut line = row()
            .key(format!("rep-row-{path_key}"))
            .w_full()
            .py(7.0)
            .gap(8.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], line())
            .child(
                row()
                    .grow(1.0)
                    .min_w(140.0)
                    .pl(indent)
                    .gap(6.0)
                    .center_y()
                    .child(toggle)
                    .child(
                        row()
                            .key(format!("rep-drill-{path_key}"))
                            .role("button")
                            .label(&r.label)
                            .focusable(true)
                            .press_on_return()
                            .min_w(0.0)
                            .grow(1.0)
                            .hover_fill(fill_1())
                            .radius(6.0)
                            .px(4.0)
                            .py(2.0)
                            .on_press_tx(move |s: &mut State, _| {
                                s.time_open_drill(drill_row.clone(), drill_path.clone());
                            })
                            .child(label(&r.label, META_STRONG, text_1()).truncate().min_w(0.0)),
                    ),
            )
            .child(row().w(84.0).justify_end().child(label(fmt_hours(r.seconds), MONO, text_1())))
            .child(
                row()
                    .w(96.0)
                    .justify_end()
                    .child(label(fmt_hours(r.billable_seconds), MONO, text_2())),
            );
        if billed {
            line = line.child(
                row()
                    .w(84.0)
                    .justify_end()
                    .child(label(fmt_hours(r.rounded_seconds), MONO, text_2())),
            );
        }
        if show_money {
            let curr = r.currency.as_deref();
            line = line
                .child(
                    row()
                        .w(104.0)
                        .justify_end()
                        .child(label(format_money(r.amount_cents.unwrap_or(0), curr), MONO, text_1())),
                )
                .child(
                    row()
                        .w(104.0)
                        .justify_end()
                        .child(label(format_money(r.cost_cents.unwrap_or(0), curr), MONO, text_2())),
                );
        }
        out.push(line);
        if !folded && !r.rows.is_empty() {
            render_report_rows(state, &r.rows, &next_path, billed, show_money, fmt_hours, out);
        }
    }
}

pub fn report_drill_modal(state: &State, drill: &ReportDrillState, look: Look) -> El {
    let me = state
        .model
        .data
        .as_ref()
        .map(|d| d.me.handle.as_str())
        .unwrap_or("");
    let owner = state.time_is_owner();
    let zone = state.time_zone();
    let mut body = col()
        .w_full()
        .gap(8.0)
        .child(label(format!("{} Std.", format_decimal_hours(drill.seconds)), META, text_3()));
    match &drill.entries {
        None => body = body.child(quiet("Einträge werden geladen …")),
        Some(Err(err)) => body = body.child(label(err.one_line(), META, glut()).wrap()),
        Some(Ok(entries)) if entries.is_empty() => {
            body = body.child(quiet("Keine Einträge gefunden."));
        }
        Some(Ok(entries)) => {
            for e in entries {
                let lock = freeze_reason(e, state.time.settings.as_ref(), zone, &[]);
                let can_edit = owner || e.person.handle == me;
                body = body.child(entry_line(state, e, &[], lock, can_edit, false));
            }
        }
    }
    modal_shell(
        "report-drill",
        &format!("Einträge · {}", drill.label),
        620.0,
        look,
        |s, tx| {
            s.time.report.drill = None;
            tx.blur();
        },
        body,
    )
}

// ---------------------------------------------------------------------------
// TeamTime (`TeamTime.tsx`, owner-only)
// ---------------------------------------------------------------------------

pub fn team_view(state: &State) -> El {
    let today = state.time_today();
    let t = &state.time.team;
    let (_, _, valid) = state.time_team_range();
    let data = state.model.data.as_ref();
    let zone = state.time_zone();

    let mut page = col().w_full().gap(14.0);
    if let Some(Err(err)) = &t.overview {
        page = page.child(label(err.one_line(), META, glut()).wrap());
    }

    let all_findings: Vec<Finding> = t
        .audit
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|a| a.findings.clone())
        .unwrap_or_default();

    // 1. Freigaben: submitted weeks one card at a time, like the Inbox (`Sweep.tsx`)
    let _ = &all_findings;
    page = page.child(freigaben(state));

    // 2. People this week (with quiet period selector)
    let picker = range_picker(
        "teamtime",
        t.preset,
        &t.custom_from,
        &t.custom_to,
        &today,
        |s, preset| {
            if preset == RangePreset::Custom {
                let (f, to) = s.time.team.preset.bounds(&s.time_today());
                s.time.team.custom_from.text = f;
                s.time.team.custom_to.text = to;
            }
            s.time.team.preset = preset;
            s.time_load_team();
        },
        |s| &mut s.time.team.custom_from,
        |s| &mut s.time.team.custom_to,
        |s, _| s.time_load_team(),
    );

    let mut people_col = col().w_full().gap(10.0).child(picker);
    if !valid {
        people_col = people_col.child(label("Wähle ein Enddatum nach dem Startdatum.", META, glut()).wrap());
    }
    if let Some(Ok(ov)) = &t.overview {
        for person in &ov.people {
            let profile = data.and_then(|d| d.actor(None, Some(&person.handle)));
            // Saldo and the bar only for a person who set target hours.
            let target = state.time_team_target(&person.handle);
            let has_target = target.is_some_and(|(t, _)| t > 0);
            let saldo = target.map(|(_, b)| b).unwrap_or(0);
            let saldo_str = if saldo >= 0 {
                format!("Saldo +{}", format_duration(saldo, false))
            } else {
                format!("Saldo −{}", format_duration(-saldo, false))
            };
            let mut top_row = row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(avatar(profile, 32.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(label(&person.name, STRONG, text_1()).truncate())
                        .children(
                            profile
                                .filter(|p| !p.signed_in)
                                .map(|_| label("Noch nicht angemeldet", KEY, text_3())),
                        ),
                );
            if has_target {
                top_row = top_row
                    .child(label(
                        format!(
                            "{} / {}",
                            format_duration(person.seconds, false),
                            format_duration(person.capacity_seconds, false)
                        ),
                        MONO,
                        text_1(),
                    ))
                    .child(label(
                        saldo_str,
                        MONO,
                        if saldo >= 0 { strom() } else { text_3() },
                    ));
            } else {
                top_row = top_row.child(label(
                    format!("{} Std.", format_duration(person.seconds, false)),
                    MONO,
                    text_1(),
                ));
            }
            let mut card = col()
                .w_full()
                .py(8.0)
                .gap(6.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], line())
                .child(top_row)
                .children(target.filter(|(t, _)| *t > 0).map(|(t, _)| capacity_bar(person.seconds, t)));
            if let Some(timer) = &person.current_timer {
                let title = timer
                    .task
                    .as_ref()
                    .map(|tk| tk.title.clone())
                    .or_else(|| timer.project.as_ref().map(|p| p.name.clone()))
                    .unwrap_or_else(|| "Timer läuft".into());
                let since = format!("seit {}", clock_time(&timer.started_at, zone));
                let task_num = timer.task.as_ref().map(|tk| tk.num);
                let mut t_row = row()
                    .gap(6.0)
                    .center_y()
                    .child(bead(strom(), 6.0))
                    .child(label(&title, META, strom()).grow(1.0).truncate())
                    .child(label(since, KEY, text_3()));
                if let Some(num) = task_num {
                    t_row = t_row
                        .role("button")
                        .label(&title)
                        .focusable(true)
                        .on_press_tx(move |s: &mut State, tx| s.open_task(num, tx));
                }
                card = card.child(t_row);
            }
            let gap_count = person.days_without_time.len();
            let gap_word = if gap_count == 1 { "Tag" } else { "Tage" };
            let mut stats = row()
                .flex_wrap()
                .gap(12.0)
                .child(label(
                    format!("{} % abrechenbar", (person.billable_share * 100.0).round() as i64),
                    KEY,
                    text_3(),
                ))
                .child(label(format!("{gap_count} {gap_word} ohne Zeit"), KEY, text_3()));
            if let Some(last) = &person.last_activity {
                stats = stats.child(label(
                    format!("Zuletzt {}", day_label(&local_date(last, zone), false)),
                    KEY,
                    text_3(),
                ));
            }
            card = card.child(stats);
            people_col = people_col.child(card);
        }
    } else if valid && t.overview.is_none() {
        people_col = people_col.child(quiet("Teamzeit wird geladen …"));
    }

    page = page.child(time_section(Some("Team diese Woche"), None, people_col));

    // 3. Findings folded into one line until opened (zeit-design.md)
    let mut findings = all_findings;
    findings.sort_by_key(|f| severity_rank(&f.severity));
    let finding_total = findings.len();
    let fold_label = if t.findings_open {
        format!("Auffälligkeiten ({finding_total}) · Einklappen")
    } else {
        format!("Auffälligkeiten ({finding_total}) · Aufklappen")
    };
    let fold_btn = ghost("team-findings-toggle", &fold_label, None, |s: &mut State, _| {
        s.time.team.findings_open = !s.time.team.findings_open;
    });

    if t.findings_open {
        let mut grouped: BTreeMap<String, Vec<Finding>> = BTreeMap::new();
        for f in findings {
            let handle = f.people.first().cloned().unwrap_or_default();
            grouped.entry(handle).or_default().push(f);
        }
        let mut audit_body = col().w_full().gap(10.0);
        if let Some(Err(err)) = &t.audit {
            audit_body = audit_body.child(label(err.one_line(), META, glut()).wrap());
        } else if grouped.is_empty() {
            audit_body = audit_body.child(quiet("Keine Auffälligkeiten im Zeitraum."));
        } else {
            let mut cards = row().w_full().flex_wrap().gap(12.0).items_start();
            for (handle, items) in grouped {
                let name = data
                    .and_then(|d| d.actor(None, Some(&handle)).map(|a| a.name.clone()))
                    .unwrap_or_else(|| handle.clone());
                let mut list = col().w_full().gap(4.0).child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(label(name, META_STRONG, text_1()))
                        .child(label(items.len().to_string(), MONO, text_3())),
                );
                for (idx, item) in items.into_iter().enumerate() {
                    let dot_color = match item.severity.as_str() {
                        "error" => glut(),
                        "warning" => bernstein(),
                        _ => strom(),
                    };
                    let text = finding_text(&item);
                    let clicked = item.clone();
                    list = list.child(
                        row()
                            .key(format!("finding-{handle}-{idx}"))
                            .role("button")
                            .label(&text)
                            .focusable(true)
                            .press_on_return()
                            .w_full()
                            .py(6.0)
                            .px(6.0)
                            .gap(8.0)
                            .center_y()
                            .radius(8.0)
                            .hover_fill(fill_1())
                            .on_press_tx(move |s: &mut State, _| s.time_open_finding(clicked.clone()))
                            .child(bead(dot_color, 6.0))
                            .child(label(text, META, text_2()).wrap().grow(1.0).min_w(0.0)),
                    );
                }
                cards = cards.child(
                    col()
                        .grow(1.0)
                        .min_w(300.0)
                        .padding(12.0)
                        .radius(14.0)
                        .border(1.0, line())
                        .child(list),
                );
            }
            audit_body = audit_body.child(cards);
        }
        page = page.child(time_section(Some("Auffälligkeiten"), Some(fold_btn), audit_body));
    } else {
        page = page.child(
            tile(
                row()
                    .key("team-findings-folded")
                    .w_full()
                    .px(16.0)
                    .py(12.0)
                    .gap(10.0)
                    .center_y()
                    .radius(16.0),
            )
            .child(bead(
                if finding_total > 0 { bernstein() } else { strom() },
                6.0,
            ))
            .child(
                label(
                    if finding_total == 0 {
                        "Keine Auffälligkeiten".into()
                    } else if finding_total == 1 {
                        "1 Auffälligkeit".into()
                    } else {
                        format!("{finding_total} Auffälligkeiten")
                    },
                    META,
                    text_2(),
                )
                .grow(1.0),
            )
            .child(fold_btn),
        );
    }

    page
}

/// Freigaben (`Sweep.tsx`): → approves, ← gives back with one line, ↓ is later.
/// Clean weeks go in one sweep.
fn freigaben(state: &State) -> El {
    let t = &state.time.team;
    let data = state.model.data.as_ref();
    let stack: Vec<PendingWeek> = state.time_pending_stack().into_iter().filter(|w| w.person.is_some()).collect();
    let clean = state.time_clean_weeks().len();
    let mut head = row()
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .px(4.0)
        .center_y()
        .child(
            row()
                .gap(8.0)
                .center_y()
                .grow(1.0)
                .child(label("Freigaben", TITLE, text_1()))
                .child(label(stack.len().to_string(), MONO, text_2())),
        );
    if clean > 1 {
        head = head.child(
            ghost(
                "team-approve-all-clean",
                &format!("Alle ohne Auffälligkeiten freigeben ({clean})"),
                None,
                State::time_approve_clean,
            )
            .disabled(state.pending.is_some()),
        );
    }
    let section = col().key("team-freigaben").w_full().gap(12.0).child(head);
    let Some(top) = stack.first() else {
        return section.child(quiet("Keine Woche wartet auf Freigabe."));
    };
    let handle = top.person.clone().unwrap_or_default();
    let profile = data.and_then(|d| d.actor(None, Some(&handle)));
    let name = profile.map(|a| a.name.clone()).unwrap_or_else(|| handle.clone());
    let sheet = state.time_card_sheet(&handle, &top.week);
    let findings = state.time_stack_findings(&handle, &top.week);
    let rest = stack.len() - 1;
    // Target hours show only for people who set them.
    let targets = sheet.and_then(|s| s.target.clone());
    let target: Option<i64> = targets.as_ref().map(|t| t.iter().sum());
    let max = targets
        .iter()
        .flatten()
        .chain(sheet.map(|s| &s.day_totals[..]).unwrap_or(&[]))
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let mut totals = col().items_end().child(label(
        sheet.map(|s| format_duration(s.total_seconds, false)).unwrap_or_else(|| "–".into()),
        CARD,
        text_1(),
    ));
    if let Some(target) = target {
        totals = totals.child(label(format!("von {}", format_duration(target, false)), MONO, text_2()));
    }
    const SHORT: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
    let mut bars = row().w_full().h(64.0).gap(8.0).items_end();
    for (i, short) in SHORT.iter().enumerate() {
        let seconds = sheet.and_then(|s| s.day_totals.get(i).copied()).unwrap_or(0);
        let day_target = targets.as_ref().and_then(|t| t.get(i).copied()).unwrap_or(0);
        let empty_target = day_target > 0 && seconds == 0;
        let value = if seconds > 0 { seconds as f32 } else if day_target > 0 { max * 0.22 } else { 0.0 };
        let height = (44.0 * value / max).max(if empty_target { 10.0 } else { 2.0 });
        let bar = el().w_full().max_w(28.0).h(height).radius(4.0);
        let bar = if empty_target { bar.border(1.0, text_3().alpha(0.6)) } else { bar.fill(strom().alpha(0.45)) };
        bars = bars.child(
            col()
                .grow(1.0)
                .h_full()
                .gap(4.0)
                .items_center()
                .justify_end()
                .child(bar)
                .child(label(*short, KEY, text_3())),
        );
    }
    let mut card = tile(
        col()
            .key(format!("approval-card-{}", top.id))
            .w_full()
            .padding(20.0)
            .gap(16.0)
            .radius(22.0),
    )
    .border(1.0, Color::WHITE.alpha(0.09))
    .child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(avatar(profile, 36.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(label(&name, TITLE, text_1()).truncate())
                    .child(label(
                        if rest > 0 {
                            format!("KW {} · noch {rest} danach", iso_week_number(&top.week))
                        } else {
                            format!("KW {}", iso_week_number(&top.week))
                        },
                        META,
                        text_2(),
                    )),
            )
            .child(totals),
    )
    .child(bars);
    card = card.child(match &findings {
        None => label("Wird geprüft …", META, text_3()),
        Some(list) if list.is_empty() => label("Keine Auffälligkeiten.", META, minze()),
        Some(list) => {
            let mut items = col().w_full().gap(4.0);
            for f in list.iter().take(3) {
                items = items.child(label(finding_text(f), META, bernstein()).wrap());
            }
            if list.len() > 3 {
                items = items.child(label(format!("und {} weitere", list.len() - 3), META, text_2()));
            }
            items
        }
    });
    if let Some(note) = &t.reject_card {
        card = card.child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    input(note, "team-reject-card-input", "Was soll geprüft werden?", "Was soll geprüft werden?")
                        .grow(1.0)
                        .on_edit(|s: &mut State| s.time.team.reject_card.get_or_insert_with(TextEdit::default))
                        .on_submit(|s: &mut State, tx| s.time_reject_card(tx)),
                )
                .child(
                    ghost("team-reject-card-send", "Zurückgeben", None, |s: &mut State, tx| s.time_reject_card(tx))
                        .disabled(state.pending.is_some() || note.text.trim().is_empty()),
                ),
        );
    }
    let (review_actor, review_week) = (handle.clone(), top.week.clone());
    let busy = state.pending.is_some();
    let mut decide = row().gap(6.0).flex_wrap().center_y();
    if t.reject_card.is_none() {
        decide = decide.child(
            ghost("approval-card-reject", "Zurückgeben", None, |s: &mut State, tx| {
                s.time.team.reject_card = Some(TextEdit::default());
                tx.focus("team-reject-card-input", true);
            })
            .disabled(busy)
            .child(keycap("←")),
        );
    }
    decide = decide
        .child(ghost("approval-card-later", "Später", None, |s: &mut State, _| s.time_later_card()).disabled(busy).child(keycap("↓")))
        .child(
            primary(state, "approval-card-approve", "Freigeben →", 132.0, State::time_approve_card)
                .disabled(busy || sheet.is_none()),
        );
    card = card.child(
        row()
            .w_full()
            .flex_wrap()
            .gap(8.0)
            .center_y()
            .child(
                ghost("approval-card-details", "Alle Einträge", None, move |s: &mut State, _| {
                    s.time_open_review(review_actor.clone(), review_week.clone());
                })
                .grow(0.0),
            )
            .child(el().grow(1.0))
            .child(decide),
    );
    section.child(card)
}

pub fn week_review_modal(state: &State, review: &WeekReviewState, look: Look) -> El {
    let person_name = state
        .model
        .data
        .as_ref()
        .and_then(|d| d.actor(None, Some(&review.actor)).map(|a| a.name.clone()))
        .unwrap_or_else(|| review.actor.clone());
    let mut body = col().w_full().gap(14.0);
    match &review.timesheet {
        None => body = body.child(quiet("Woche wird geladen …")),
        Some(Err(err)) => body = body.child(label(err.one_line(), META, glut()).wrap()),
        Some(Ok(sheet)) => {
            body = body.child(super::time_grid::week_grid(state, sheet, true));
        }
    }
    let audit_content = match &review.audit {
        Some(Ok(a)) if !a.findings.is_empty() => {
            let mut list = col().w_full().gap(4.0);
            for f in &a.findings {
                list = list.child(label(finding_text(f), META, text_2()).wrap());
            }
            list
        }
        Some(Err(err)) => label(err.one_line(), META, glut()).wrap(),
        _ => quiet("Keine Auffälligkeiten."),
    };
    body = body.child(time_section(Some("Auffälligkeiten"), None, audit_content));

    let is_submitted = review
        .timesheet
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .is_some_and(|s| s.state == "submitted");
    if is_submitted {
        if review.returning {
            body = body.child(
                col()
                    .w_full()
                    .gap(4.0)
                    .child(label("Was soll geprüft werden?", META, text_2()))
                    .child(
                        input(
                            &review.note,
                            "review-reject-note",
                            "Begründung",
                            "Grund für die Rückgabe",
                        )
                        .max_len(crate::text_limits::TIME_REJECT_NOTE)
                        .on_edit(|s: &mut State| &mut s.time.team.review.as_mut().unwrap().note),
                    ),
            );
        }
        body = body.child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(
                    ghost(
                        "review-reject-btn",
                        "Zurückgeben",
                        None,
                        State::time_reject_review,
                    )
                    .disabled(
                        state.pending.is_some()
                            || (review.returning && review.note.text.trim().is_empty()),
                    ),
                )
                .child(
                    primary(
                        state,
                        "review-approve-btn",
                        "Woche freigeben",
                        160.0,
                        State::time_approve_review,
                    )
                    .disabled(state.pending.is_some()),
                ),
        );
    }

    modal_shell(
        "week-review",
        &format!("Woche prüfen · {person_name}"),
        820.0,
        look,
        |s, tx| {
            s.time.team.review = None;
            tx.blur();
        },
        body,
    )
}

pub fn finding_detail_modal(state: &State, detail: &FindingDetailState, look: Look) -> El {
    let zone = state.time_zone();
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(label(finding_text(&detail.finding), BODY, bernstein()).wrap());
    match &detail.entries {
        None => body = body.child(quiet("Einträge werden geladen …")),
        Some(Err(err)) => body = body.child(label(err.one_line(), META, glut()).wrap()),
        Some(Ok(rows)) => {
            if !detail.finding.entries.is_empty() && rows.is_empty() {
                body = body.child(quiet("Die Einträge sind nicht mehr verfügbar."));
            } else {
                for e in rows {
                    let lock = freeze_reason(e, state.time.settings.as_ref(), zone, &[]);
                    body = body.child(entry_line(state, e, &[], lock, true, false));
                }
            }
        }
    }
    if let Some(&task_num) = detail.finding.tasks.first() {
        body = body.child(
            col()
                .w_full()
                .gap(6.0)
                .child(label(format!("Kommentar zu Z-{task_num}"), META, text_2()))
                .child(
                    input(
                        &detail.comment,
                        "finding-comment-input",
                        "Kommentar",
                        "Kommentar schreiben …",
                    )
                    .on_edit(|s: &mut State| &mut s.time.team.finding.as_mut().unwrap().comment)
                    .on_submit(State::time_comment_finding),
                )
                .child(
                    row().child(
                        ghost(
                            "finding-comment-btn",
                            "Kommentieren",
                            None,
                            State::time_comment_finding,
                        )
                        .disabled(detail.comment.text.trim().is_empty() || state.pending.is_some()),
                    ),
                ),
        );
    }
    if let Some(person) = detail.finding.people.first() {
        body = body.child(
            row().child(
                primary(
                    state,
                    "finding-followup-btn",
                    &format!("Bei @{person} nachfragen"),
                    210.0,
                    State::time_followup_finding,
                )
                .disabled(state.pending.is_some()),
            ),
        );
    }
    modal_shell(
        "finding-detail",
        "Auffälligkeit prüfen",
        580.0,
        look,
        |s, tx| {
            s.time.team.finding = None;
            tx.blur();
        },
        body,
    )
}

// ---------------------------------------------------------------------------
// BillingView (`Billing.tsx`, owner-only)
// ---------------------------------------------------------------------------

/// Abrechnung as the web's `Billing.tsx`: the number first, the picked client
/// opens in place with its invoice and the single entries, then budgets and
/// what was billed.
pub fn billing_view(state: &State) -> El {
    let b = &state.time.billing;
    let currency = billing_currency(state);
    let rows = state.time_open_clients();
    let mut money = col()
        .key("billing-hero")
        .w_full()
        .px(4.0)
        .gap(2.0)
        .child(label("Offen zur Abrechnung", META, text_2()));
    match &b.open_by_client {
        Some(Ok(open)) => {
            money = money
                .child(label(format_money(open.totals.amount_cents.unwrap_or(0), Some(currency)), PAGE, text_1()))
                .child(label(
                    format!(
                        "{} Std. bei {} {}",
                        format_decimal_hours(open.totals.rounded_seconds),
                        rows.len(),
                        if rows.len() == 1 { "Kunde" } else { "Kunden" }
                    ),
                    META,
                    text_2(),
                ));
        }
        Some(Err(err)) => money = money.child(label(err.one_line(), META, glut()).wrap()),
        None => money = money.child(label("…", PAGE, text_2())),
    }
    let mut list = col().key("billing-clients").w_full().gap(4.0);
    for client in &rows {
        let Some(id) = client.key.clone() else { continue };
        let picked = b.customer.as_deref() == Some(id.as_str());
        let pick = id.clone();
        list = list.child(
            tile(
                el().key(format!("billing-client-{id}"))
                    .role("button")
                    .label(&client.label)
                    .focusable(true)
                    .press_on_return()
                    .w_full()
                    .min_h(56.0)
                    .px(16.0)
                    .py(10.0)
                    .radius(14.0)
                    .on_press_tx(move |s: &mut State, _| s.time_pick_client(pick.clone())),
            )
            .border(1.0, if picked { strom().alpha(0.45) } else { Color::WHITE.alpha(0.07) })
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(label(&client.label, STRONG, text_1()).truncate())
                            .child(label(format!("{} Std.", format_decimal_hours(client.rounded_seconds)), META, text_2())),
                    )
                    .child(label(format_money(client.amount_cents.unwrap_or(0), Some(currency)), CARD, text_1())),
            ),
        );
        if picked {
            list = list.child(
                col()
                    .w_full()
                    .gap(12.0)
                    .pt(4.0)
                    .pb(12.0)
                    .child(invoice_block(state, &id))
                    .child(entries_fold(state)),
            );
        }
    }
    if matches!(b.open_by_client, Some(Ok(_))) && rows.is_empty() {
        list = list.child(quiet("Alles abgerechnet."));
    }
    col()
        .w_full()
        .gap(24.0)
        .child(col().key("billing-open").w_full().gap(12.0).child(money).child(list))
        .children(budgets_section(state))
        .child(past_invoices(state))
}

fn billing_currency(state: &State) -> &str {
    state.time.settings.as_ref().map(|s| s.currency.as_str()).unwrap_or("EUR")
}

/// Hours as an invoice shows them, from the draft's decimal hours.
fn draft_hours(hours: f64) -> String {
    format_decimal_hours((hours * 3600.0).round() as i64)
}

/// One client's invoice, ready (`Invoice.tsx`): the positions as the invoice shows them,
/// what is missing (asked here, once), and the ways out.
fn invoice_block(state: &State, client: &str) -> El {
    let b = &state.time.billing;
    let draft = b.draft.as_ref().filter(|(c, _)| c == client).map(|(_, d)| d);
    let d = match draft {
        None => return quiet("…"),
        Some(Err(err)) => return label(err.one_line(), META, glut()).wrap(),
        Some(Ok(d)) if d.entry_ids.is_empty() => {
            return quiet(&format!("Für {} ist alles abgerechnet.", d.client.name));
        }
        Some(Ok(d)) => d,
    };
    let cur = if d.currency.is_empty() { billing_currency(state) } else { d.currency.as_str() };
    let data = state.model.data.as_ref();
    let mut section = tile(col().key(format!("billing-draft-{}", d.client.id)).w_full().padding(18.0).gap(14.0).radius(18.0))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(label(format!("Rechnung für {}", d.client.name), TITLE, text_1()).grow(1.0))
                .child(label(format!("{} – {}", day_label(&d.from, false), day_label(&d.to, false)), META, text_2())),
        );
    let mut positions = col().w_full().gap(4.0);
    for p in &d.positions {
        let hue = p
            .project
            .as_ref()
            .and_then(|pp| data.and_then(|dd| dd.projects.iter().find(|x| x.slug == pp.slug)))
            .map(|pp| crate::theme::project_hue(data, pp))
            .unwrap_or_else(text_3);
        positions = positions.child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(8.0)
                        .center_y()
                        .child(bead(hue, 7.0))
                        .child(label(p.project.as_ref().map_or("Ohne Projekt", |p| p.name.as_str()), BODY, text_1()).truncate()),
                )
                .child(label(
                    format!(
                        "{} Std. × {}",
                        draft_hours(p.hours),
                        p.rate_cents.map(|r| format_money(r, Some(cur))).unwrap_or_else(|| "Satz fehlt".into())
                    ),
                    MONO,
                    if p.rate_cents.is_some() { text_2() } else { bernstein() },
                ))
                .child(col().w(112.0).items_end().child(label(format_money(p.amount_cents, Some(cur)), MONO, text_1()))),
        );
    }
    positions = positions.child(
        row()
            .w_full()
            .gap(12.0)
            .pt(8.0)
            .center_y()
            .border_sides([1.0, 0.0, 0.0, 0.0], line())
            .child(label("Summe netto", STRONG, text_1()).grow(1.0))
            .child(label(format!("{} Std.", draft_hours(d.totals.hours)), MONO, text_2()))
            .child(col().w(112.0).items_end().child(label(format_money(d.totals.amount_cents, Some(cur)), MONO, text_1()))),
    );
    section = section.child(positions);
    if let Some(held) = &d.claim {
        section = section.child(
            label(
                match &held.task {
                    Some(t) => format!(
                        "Bei Z-{} in Arbeit: diese Einträge bleiben, wie sie sind, bis die Rechnungsnummer eingetragen ist.",
                        t.num
                    ),
                    None => "Für eine Rechnung reserviert, bis die Rechnungsnummer eingetragen ist.".into(),
                },
                META,
                text_2(),
            )
            .wrap(),
        );
    }
    if d.remaining > 0 {
        section = section.child(
            label(format!("Noch {} weitere Einträge kommen in die nächste Rechnung.", d.remaining), META, text_2()).wrap(),
        );
    }
    if d.missing.iter().any(|m| m == "address") {
        let id_save = d.client.id.clone();
        section = section.child(
            col()
                .key(format!("billing-missing-addr-{}", d.client.id))
                .w_full()
                .gap(8.0)
                .padding(12.0)
                .radius(12.0)
                .border(1.0, bernstein().alpha(0.6))
                .child(label(format!("Rechnungsadresse für {} fehlt", d.client.name), META, bernstein()))
                .child(
                    input(&b.address_input, "billing-addr-input", "Rechnungsadresse", "Straße und Nummer, PLZ Ort")
                        .w_full()
                        .on_edit(|s: &mut State| &mut s.time.billing.address_input),
                )
                .child(row().w_full().justify_end().child(ghost("billing-addr-save", "Speichern", None, move |s: &mut State, tx| {
                    s.time_billing_save_address(id_save.clone(), tx);
                }))),
        );
    }
    let missing_rates: Vec<&str> = d.missing.iter().filter_map(|m| m.strip_prefix("rate:")).collect();
    for slug in &missing_rates {
        let name = data
            .and_then(|dd| dd.projects.iter().find(|p| p.slug == *slug))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| slug.to_string());
        let slug = slug.to_string();
        let existing = b.rate_inputs.get(&slug).cloned().unwrap_or_default();
        let (slug_edit, slug_save, from, to) = (slug.clone(), slug.clone(), d.from.clone(), d.to.clone());
        section = section.child(
            row()
                .key(format!("billing-missing-rate-{slug}"))
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .padding(12.0)
                .radius(12.0)
                .center_y()
                .border(1.0, bernstein().alpha(0.6))
                .child(label(format!("Stundensatz für {name} fehlt"), META, bernstein()).grow(1.0))
                .child(
                    input(&existing, &format!("billing-rate-{slug}"), "Stundensatz", "95,00")
                        .w(120.0)
                        .on_edit(move |s: &mut State| s.time.billing.rate_inputs.entry(slug_edit.clone()).or_default()),
                )
                .child(ghost(&format!("billing-rate-save-{slug}"), "Speichern", None, move |s: &mut State, tx| {
                    s.time_billing_save_project_rate(slug_save.clone(), from.clone(), to.clone(), tx);
                })),
        );
    }
    let busy = state.pending.is_some();
    let mut actions = row()
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .justify_end()
        .center_y()
        .child(
            ghost("billing-draft-proof", "Leistungsnachweis", None, |s: &mut State, tx| s.time_draft_proof(tx))
                .disabled(busy || state.time.export_busy),
        );
    let agents = state.time_owner_agents();
    if d.claim.is_some() {
        actions = actions.child(
            ghost("billing-release", "Zurückholen", None, |s: &mut State, tx| s.time_release_claim(tx)).disabled(busy),
        );
    } else {
        let blocked = busy || agents.is_empty() || !d.missing.is_empty();
        let only = (agents.len() == 1).then(|| agents[0].0.clone());
        actions = actions.child(
            el().key("billing-send-agent")
                .role("button")
                .label("Rechnung an Agent geben")
                .help(if agents.is_empty() {
                    "Verbinde zuerst einen Agenten unter Einstellungen"
                } else if !d.missing.is_empty() {
                    "Erst Adresse und Stundensatz ergänzen"
                } else {
                    "Rechnung an Agent geben"
                })
                .focusable(!blocked)
                .press_on_return()
                .h(36.0)
                .px(14.0)
                .radius(10.0)
                .center()
                .fill(if blocked { fill_2() } else { strom() })
                .hover_fill(strom().alpha(0.88))
                .on_press_tx(move |s: &mut State, tx| match &only {
                    Some(agent) => s.time_hand_off(agent.clone(), tx),
                    None => s.time.billing.agent_menu = !s.time.billing.agent_menu,
                })
                .child(label("Rechnung an Agent geben", META_STRONG, if blocked { text_3() } else { text_1() }))
                .disabled(blocked),
        );
    }
    section = section.child(actions);
    if b.agent_menu && d.claim.is_none() && agents.len() > 1 {
        let mut menu = row().key("billing-agent-menu").w_full().flex_wrap().gap(6.0).justify_end();
        for (handle, name) in agents {
            menu = menu.child(ghost(&format!("billing-agent-{handle}"), &name, None, move |s: &mut State, tx| {
                s.time_hand_off(handle.clone(), tx)
            }));
        }
        section = section.child(menu);
    }
    section
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .pt(12.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], line())
                .child(label("Rechnung geschrieben?", META, text_2()))
                .child(
                    input(&b.draft_ref, "billing-draft-ref", "Rechnungsnummer", "Rechnungsnummer")
                        .w(200.0)
                        .max_len(crate::text_limits::INVOICE_REF)
                        .on_edit(|s: &mut State| &mut s.time.billing.draft_ref)
                        .on_submit(|s: &mut State, tx| s.time_mark_draft(tx)),
                )
                .child(
                    ghost("billing-draft-mark", "Als abgerechnet markieren", None, |s: &mut State, tx| s.time_mark_draft(tx))
                        .disabled(busy || !missing_rates.is_empty()),
                ),
        )
        .children(b.draft_error.as_ref().map(|e| label(e, META, glut()).wrap().role("status")))
}

/// "Einzelne Leistungen auswählen": the picked client's open entries, page by page.
fn entries_fold(state: &State) -> El {
    let b = &state.time.billing;
    let currency = billing_currency(state);
    let zone = state.time_zone();
    let today = state.time_today();
    let open = b.entries_open;
    let mut fold = tile(col().key("billing-entries-fold").w_full().padding(14.0).gap(12.0).radius(16.0)).child(
        row()
            .key("billing-entries-toggle")
            .role("button")
            .label("Einzelne Leistungen auswählen")
            .focusable(true)
            .press_on_return()
            .w_full()
            .gap(8.0)
            .center_y()
            .on_press_tx(|s: &mut State, _| s.time.billing.entries_open = !s.time.billing.entries_open)
            .child(icon(&icons::CHEVRON, 12.0, text_3()).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }))
            .child(label("Einzelne Leistungen auswählen", META_STRONG, text_2())),
    );
    if !open {
        return fold;
    }
    let (_, _, valid) = state.time_billing_range();
    let mut range = row().w_full().flex_wrap().gap(8.0).center_y().child(ghost(
        "billing-range-toggle",
        if b.show_range { "Alle offenen" } else { "Zeitraum filtern" },
        None,
        |s: &mut State, _| {
            s.time.billing.show_range = !s.time.billing.show_range;
            if s.time.billing.show_range {
                s.time.billing.preset = RangePreset::Month;
            }
            s.time.billing.cursors = vec![None];
            s.time.billing.selection.clear();
            s.time_load_billing();
        },
    ));
    if b.show_range {
        range = range.child(range_picker(
            "billing",
            b.preset,
            &b.custom_from,
            &b.custom_to,
            &today,
            |s, preset| {
                if preset == RangePreset::Custom {
                    let (f, to) = s.time.billing.preset.bounds(&s.time_today());
                    s.time.billing.custom_from.text = f;
                    s.time.billing.custom_to.text = to;
                }
                s.time.billing.preset = preset;
                s.time.billing.cursors = vec![None];
                s.time.billing.selection.clear();
                s.time.billing.confirmation = None;
                s.time_load_billing();
            },
            |s| &mut s.time.billing.custom_from,
            |s| &mut s.time.billing.custom_to,
            |s, _| {
                s.time.billing.cursors = vec![None];
                s.time.billing.selection.clear();
                s.time_load_billing();
            },
        ));
    }
    fold = fold.child(range);
    if !valid {
        fold = fold.child(label("Wähle ein Enddatum nach dem Startdatum.", META, glut()).wrap());
    }
    if let Some(Err(err)) = &b.open_page {
        fold = fold.child(label(err.one_line(), META, glut()).wrap());
    }
    let page = b.open_page.as_ref().and_then(|r| r.as_ref().ok());
    let pending: &[TimeEntry] = page.map(|p| &p.entries[..]).unwrap_or(&[]);
    let selected: Vec<&TimeEntry> = pending.iter().filter(|e| b.selection.contains(&e.id)).collect();
    // Hours only: money for a selection would be a sum made here, not the server's figure.
    let selected_secs: i64 = selected.iter().map(|e| e.rounded_seconds).sum();

    // Offene Leistungen, by client and project
    let mut groups: Vec<((String, String), Vec<&TimeEntry>)> = Vec::new();
    for e in pending {
        let key = (
            e.client.as_ref().map(|c| c.name.clone()).unwrap_or_else(|| "Ohne Kunde".into()),
            e.project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Ohne Projekt".into()),
        );
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(e),
            None => groups.push((key, vec![e])),
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    let mut entries = col().w_full().gap(10.0);
    if pending.is_empty() && !matches!(b.open_page, Some(Err(_))) {
        entries = entries.child(quiet(if b.open_page.is_none() {
            "Leistungen werden geladen …"
        } else {
            "Keine offenen Leistungen im Zeitraum."
        }));
    }
    let settings = state.time.settings.as_ref();
    for ((customer, project), list) in groups {
        let secs: i64 = list.iter().map(|e| e.rounded_seconds).sum();
        let rounding = list[0]
            .client
            .as_ref()
            .and_then(|c| state.time.clients.iter().find(|x| x.id == c.id))
            .and_then(|c| c.rounding_minutes)
            .or(settings.map(|s| s.rounding_minutes))
            .unwrap_or(0);
        let rounding_text = if rounding > 0 {
            format!(
                "{rounding} Min. · {}",
                if settings.is_some_and(|s| s.rounding_mode == "nearest") { "Nächster Schritt" } else { "Aufrunden" }
            )
        } else {
            "Ohne Rundung".into()
        };
        let ids: Vec<String> = list.iter().map(|e| e.id.clone()).collect();
        let all = ids.iter().all(|id| b.selection.contains(id));
        let mut group = col()
            .w_full()
            .padding(12.0)
            .gap(6.0)
            .radius(14.0)
            .border(1.0, line())
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(label(&project, STRONG, text_1()))
                    .child(label(&customer, META, text_3())),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(8.0)
                    .child(label(format!("{} Std.", format_decimal_hours(secs)), MONO, text_2()).grow(1.0))
                    .child(label(rounding_text, META, text_2())),
            )
            .child(checkbox(
                &format!("bill-group-{project}-{customer}"),
                "Projekt auf dieser Seite auswählen",
                all,
                move |s: &mut State, _| {
                    if all {
                        for id in &ids {
                            s.time.billing.selection.remove(id);
                        }
                    } else {
                        s.time.billing.selection.extend(ids.iter().cloned());
                    }
                },
            ));
        for e in list {
            let checked = b.selection.contains(&e.id);
            let toggle_id = e.id.clone();
            let inspect_id = e.id.clone();
            let title = if !e.description.is_empty() {
                e.description.as_str()
            } else if let Some(tk) = &e.task {
                tk.title.as_str()
            } else {
                e.person.name.as_str()
            };
            group = group.child(
                row()
                    .key(format!("bill-entry-{}", e.id))
                    .w_full()
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .border_sides([1.0, 0.0, 0.0, 0.0], line())
                    .child(checkbox(&format!("bill-chk-{}", e.id), "", checked, move |s: &mut State, _| {
                        if !s.time.billing.selection.remove(&toggle_id) {
                            s.time.billing.selection.insert(toggle_id.clone());
                        }
                    }))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .role("button")
                            .label(title)
                            .focusable(true)
                            .on_press_tx(move |s: &mut State, _| s.time.billing.checked_entry = Some(inspect_id.clone()))
                            .child(label(title, META_STRONG, text_1()).truncate())
                            .child(label(
                                format!("{} · {}", day_label(&local_date(&e.started_at, zone), false), e.person.name),
                                KEY,
                                text_3(),
                            )),
                    )
                    .child(
                        col()
                            .items_end()
                            .child(label(format_decimal_hours(e.rounded_seconds), MONO, text_1()))
                            .child(label(format_money(e.amount_cents.unwrap_or(0), Some(currency)), KEY, text_3())),
                    ),
            );
        }
        entries = entries.child(group);
    }
    let pages = b.cursors.len();
    let more = page.and_then(|p| p.before.clone());
    if pages > 1 || more.is_some() {
        let n = pending.len();
        entries = entries.child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(label(format!("Seite {pages} · {n} {}", if n == 1 { "Leistung" } else { "Leistungen" }), META, text_2()).grow(1.0))
                .child(
                    ghost("billing-page-back", "Zurück", None, |s: &mut State, _| {
                        s.time.billing.cursors.pop();
                        s.time.billing.selection.clear();
                        s.time_load_billing();
                    })
                    .disabled(pages == 1),
                )
                .child(
                    ghost("billing-page-more", "Weitere Leistungen", None, move |s: &mut State, _| {
                        if let Some(before) = more.clone() {
                            s.time.billing.cursors.push(Some(before));
                            s.time.billing.selection.clear();
                            s.time_load_billing();
                        }
                    })
                    .disabled(page.and_then(|p| p.before.as_ref()).is_none()),
                ),
        );
    }
    let page_ids: Vec<String> = pending.iter().map(|e| e.id.clone()).collect();
    let whole_page = !pending.is_empty() && selected.len() == pending.len();
    let page_action = (!pending.is_empty()).then(|| {
        checkbox("billing-select-page", "Diese Seite auswählen", whole_page, move |s: &mut State, _| {
            if whole_page {
                s.time.billing.selection.clear();
            } else {
                s.time.billing.selection.extend(page_ids.iter().cloned());
            }
        })
    });
    let busy = state.pending.is_some();
    let proof = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .pb(10.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], line())
                .child(label(format!("{} ausgewählt", selected.len()), META, text_2()).grow(1.0))
                .child(label(format!("{} Std.", format_decimal_hours(selected_secs)), MONO, text_1())),
        )
        .child(
            input(&b.invoice_ref, "billing-ref-input", "Rechnungsnummer", "z. B. RE-2026-042")
                .w_full()
                .max_len(crate::text_limits::INVOICE_REF)
                .on_edit(|s: &mut State| {
                    s.time.billing.error = None;
                    &mut s.time.billing.invoice_ref
                }),
        )
        .child(checkbox("billing-amounts", "Beträge im Nachweis zeigen", b.amounts, |s: &mut State, _| {
            s.time.billing.amounts = !s.time.billing.amounts
        }))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(label("Leistungsnachweis", META_STRONG, text_1()))
                .child(
                    ghost("billing-export-pdf", "PDF", Some(&icons::DOWNLOAD), |s, tx| s.time_export_billing("pdf", None, tx))
                        .disabled(selected.is_empty() || state.time.export_busy),
                )
                .child(
                    ghost("billing-export-xlsx", "Excel", Some(&icons::DOWNLOAD), |s, tx| s.time_export_billing("xlsx", None, tx))
                        .disabled(selected.is_empty() || state.time.export_busy),
                ),
        )
        .child(
            row().w_full().pt(10.0).border_sides([1.0, 0.0, 0.0, 0.0], line()).child(
                ghost("billing-mark-btn", "Als abgerechnet markieren", None, |s: &mut State, _| s.time_billing_request_mark())
                    .disabled(selected.is_empty() || busy),
            ),
        )
        .children(
            b.confirmation
                .is_none()
                .then(|| b.error.as_ref())
                .flatten()
                .map(|err| label(err, META, glut()).wrap().role("status")),
        );
    fold.child(time_section(Some("Offene Leistungen"), page_action, entries))
        .child(time_section(Some("Leistungsnachweis"), None, proof))
}

/// Every budget, fullest first: hours and money, total or this month.
fn budgets_section(state: &State) -> Option<El> {
    let budgets = state.time.budgets.as_ref()?;
    if budgets.projects.is_empty() {
        return None;
    }
    let data = state.model.data.as_ref();
    let currency = billing_currency(state);
    let mut rows: Vec<(&crate::api::time::ProjectBudget, f64)> = budgets
        .projects
        .iter()
        .map(|p| (p, p.hours_percent.unwrap_or(0.0).max(p.money_percent.unwrap_or(0.0)) / 100.0))
        .collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut list = col().w_full().gap(4.0);
    for (pb, ratio) in rows {
        let over = ratio >= 1.0;
        let hue = data
            .and_then(|d| d.projects.iter().find(|p| p.slug == pb.slug))
            .map(|p| crate::theme::project_hue(data, p))
            .unwrap_or_else(text_3);
        let mut detail = Vec::new();
        if let Some(minutes) = pb.budget_minutes {
            detail.push(format!("{} von {} Std.", format_decimal_hours(pb.used_seconds), format_decimal_hours(minutes * 60)));
        }
        if let (Some(budget), Some(used)) = (pb.budget_cents, pb.used_cents) {
            let cur = pb.currency.as_deref().unwrap_or(currency);
            detail.push(format!("{} von {}", format_money(used, Some(cur)), format_money(budget, Some(cur))));
        }
        let mut detail = detail.join(" · ");
        if pb.monthly {
            detail.push_str(&format!(" im {}", month_name(&pb.period)));
        }
        let slug = pb.slug.clone();
        let mut head = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(bead(hue, 7.0))
            .child(
                row()
                    .role("button")
                    .label(&pb.name)
                    .focusable(true)
                    .on_press_tx(move |s: &mut State, tx| s.show_project(&slug, tx))
                    .child(label(&pb.name, BODY, text_1()).truncate()),
            );
        if let Some(client) = pb.client_name.as_ref().filter(|c| !pb.name.contains(c.as_str())) {
            head = head.child(label(client, META, text_3()).truncate());
        }
        head = head
            .child(el().grow(1.0))
            .child(label(format!("{} %", (ratio * 100.0).round() as i64), STRONG, if over { glut() } else { text_1() }));
        list = list.child(
            tile(col().key(format!("billing-budget-{}", pb.slug)).w_full().px(16.0).py(12.0).gap(8.0).radius(14.0))
                .border(1.0, if over { glut().alpha(0.5) } else { Color::WHITE.alpha(0.07) })
                .child(head)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(col().grow(1.0).child(capacity_bar((ratio.min(1.0) * 1000.0) as i64, 1000)))
                        .child(label(detail, MONO, text_2())),
                ),
        );
    }
    Some(col().key("billing-budgets").w_full().gap(8.0).child(label("Budgets", TITLE, text_1()).px(4.0)).child(list))
}

fn month_name(period: &str) -> &'static str {
    match period.get(5..7) {
        Some("01") => "Januar",
        Some("02") => "Februar",
        Some("03") => "März",
        Some("04") => "April",
        Some("05") => "Mai",
        Some("06") => "Juni",
        Some("07") => "Juli",
        Some("08") => "August",
        Some("09") => "September",
        Some("10") => "Oktober",
        Some("11") => "November",
        _ => "Dezember",
    }
}

/// "Abgerechnete Zeiten": each invoice with its proof and the way to undo it.
fn past_invoices(state: &State) -> El {
    let b = &state.time.billing;
    let zone = state.time_zone();
    let currency = billing_currency(state);
    let mut body = col().w_full();
    match &b.invoices {
        None => body = body.child(quiet("…")),
        Some(Err(err)) => body = body.child(label(err.one_line(), META, glut()).wrap()),
        Some(Ok(list)) if list.is_empty() => body = body.child(quiet("Noch keine Zeiten abgerechnet.")),
        Some(Ok(list)) => {
            for inv in list {
                let open = b.invoice_menu.as_deref() == Some(inv.r#ref.as_str());
                let (toggle, r_pdf, r_xlsx, r_undo) = (inv.r#ref.clone(), inv.r#ref.clone(), inv.r#ref.clone(), inv.r#ref.clone());
                let mut item = col()
                    .key(format!("invoice-{}", inv.r#ref))
                    .w_full()
                    .py(10.0)
                    .gap(8.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], line())
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(label(&inv.r#ref, STRONG, text_1()))
                                    .child(label(
                                        format!(
                                            "{} · {}",
                                            day_label(&local_date(&inv.invoiced_at, zone), false),
                                            format_money(inv.amount_cents, Some(currency))
                                        ),
                                        META,
                                        text_3(),
                                    )),
                            )
                            .child(ghost(&format!("inv-actions-{}", inv.r#ref), "Aktionen", None, move |s: &mut State, _| {
                                let b = &mut s.time.billing;
                                b.invoice_menu = if b.invoice_menu.as_deref() == Some(toggle.as_str()) { None } else { Some(toggle.clone()) };
                            })),
                    );
                if open {
                    item = item.child(
                        row()
                            .w_full()
                            .flex_wrap()
                            .gap(6.0)
                            .justify_end()
                            .child(ghost(&format!("inv-pdf-{}", inv.r#ref), "Leistungsnachweis als PDF", None, move |s: &mut State, tx| {
                                s.time_export_billing("pdf", Some(r_pdf.clone()), tx)
                            }))
                            .child(ghost(&format!("inv-xlsx-{}", inv.r#ref), "Leistungsnachweis als Excel", None, move |s: &mut State, tx| {
                                s.time_export_billing("xlsx", Some(r_xlsx.clone()), tx)
                            }))
                            .child(ghost(&format!("inv-undo-{}", inv.r#ref), "Abrechnung aufheben", None, move |s: &mut State, _| {
                                s.time.billing.uninvoice_ref = Some(r_undo.clone());
                            })),
                    );
                }
                body = body.child(item);
            }
        }
    }
    time_section(Some("Abgerechnete Zeiten"), None, body).key("billing-invoices")
}

pub fn invoice_confirm_modal(state: &State, conf: &InvoiceConfirm, look: Look) -> El {
    let word = if conf.ids.len() == 1 { "Leistung" } else { "Leistungen" };
    // Hours and amount as Zack figures exactly these entries; nothing is added up here.
    let (summary, note) = match &conf.draft {
        Some(Ok(draft)) => (
            format!(
                "{}: {} {word} · {} Std. · {} · Rechnung {}",
                conf.client,
                conf.ids.len(),
                format_decimal_hours(draft.totals.rounded_seconds),
                format_money(draft.totals.amount_cents, Some(&draft.currency).filter(|c| !c.is_empty()).map(String::as_str)),
                conf.r#ref
            ),
            "Betrag netto, wie Zack ihn für genau diese Einträge rechnet.".to_string(),
        ),
        Some(Err(e)) => (
            format!("{}: {} {word} · Rechnung {}", conf.client, conf.ids.len(), conf.r#ref),
            e.message.clone(),
        ),
        None => (
            format!(
                "{}: {} {word} · {} Std. · Rechnung {}",
                conf.client,
                conf.ids.len(),
                format_decimal_hours(conf.rounded_seconds),
                conf.r#ref
            ),
            "Zack rechnet den Betrag für diese Auswahl …".to_string(),
        ),
    };
    let ready = matches!(conf.draft, Some(Ok(_)));
    let body = col()
        .w_full()
        .gap(12.0)
        .child(label(summary, BODY, text_1()).wrap().key("inv-confirm-summary"))
        .child(label(note, META, text_3()).wrap())
        .children(
            state
                .time
                .billing
                .error
                .as_ref()
                .map(|e| label(e, META, glut()).wrap().role("status")),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(ghost("inv-confirm-cancel", "Abbrechen", None, |s: &mut State, tx| {
                    s.time.billing.confirmation = None;
                    s.time.billing.error = None;
                    tx.blur();
                }))
                .child(
                    primary(
                        state,
                        "inv-confirm-ok",
                        "Als abgerechnet markieren",
                        220.0,
                        State::time_billing_confirm_mark,
                    )
                    .disabled(state.pending.is_some() || !ready),
                ),
        );
    modal_shell(
        "invoice-confirm",
        "Als abgerechnet markieren",
        480.0,
        look,
        |s, tx| {
            s.time.billing.confirmation = None;
            tx.blur();
        },
        body,
    )
}

pub fn uninvoice_confirm_modal(state: &State, r: &str, look: Look) -> El {
    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            label(
                format!("Die Zeiten für {r} werden wieder als offen angezeigt."),
                BODY,
                text_2(),
            )
            .wrap(),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(ghost("uninv-cancel", "Abbrechen", None, |s: &mut State, tx| {
                    s.time.billing.uninvoice_ref = None;
                    tx.blur();
                }))
                .child(
                    primary(
                        state,
                        "uninv-confirm",
                        "Abrechnung aufheben",
                        196.0,
                        State::time_billing_confirm_uninvoice,
                    )
                    .disabled(state.pending.is_some()),
                ),
        );
    modal_shell(
        "uninvoice-confirm",
        "Abrechnung aufheben",
        460.0,
        look,
        |s, tx| {
            s.time.billing.uninvoice_ref = None;
            tx.blur();
        },
        body,
    )
}

// ---------------------------------------------------------------------------
// TimeSettings & ProjectTime modals (`TimeSettings.tsx`)
// ---------------------------------------------------------------------------

pub fn settings_modal(state: &State, dlg: &TimeSettingsDialog, look: Look) -> El {
    let owner = state.time_is_owner();
    let cfg = state.time.settings.as_ref();
    let body = if !owner {
        let Some(cfg) = cfg else {
            return modal_shell(
                "time-settings",
                "Zeiteinstellungen",
                640.0,
                look,
                |s, tx| {
                    s.time.settings_dialog = None;
                    tx.blur();
                },
                quiet("Einstellungen werden geladen …"),
            );
        };
        let cap_mins = state
            .model
            .data
            .as_ref()
            .and_then(|d| d.me.daily_capacity_minutes)
            .unwrap_or(cfg.daily_capacity_minutes);
        let workdays: String = cfg
            .workdays
            .iter()
            .filter_map(|&d| DAY_NAMES.get((d.saturating_sub(1)) as usize).copied())
            .collect::<Vec<_>>()
            .join(", ");
        let mut req = Vec::new();
        if cfg.require_project {
            req.push("Projekt");
        }
        if cfg.require_description {
            req.push("Beschreibung");
        }
        let req_text = if req.is_empty() {
            "Keine".into()
        } else {
            req.join(", ")
        };
        col()
            .w_full()
            .gap(14.0)
            .child(preferences_section(state, dlg))
            .child(time_section(
                Some("Arbeitsbereich"),
                None,
                col()
                    .w_full()
                    .gap(10.0)
                    .child(kv_row("Kapazität pro Arbeitstag", &format!("{} Std.", format_duration(cap_mins * 60, false))))
                    .child(kv_row("Arbeitstage", &workdays))
                    .child(kv_row("Zeitzone", &cfg.timezone))
                    .child(kv_row("Pflichtfelder", &req_text)),
            ))
    } else {
        col()
            .w_full()
            .gap(14.0)
            .child(preferences_section(state, dlg))
            .child(workspace_settings_section(state, dlg))
            .child(clients_section(state, dlg))
            .child(rates_section(state, dlg))
    };

    modal_shell(
        "time-settings-modal",
        "Zeiteinstellungen",
        780.0,
        look,
        |s, tx| {
            s.time.settings_dialog = None;
            tx.blur();
        },
        body,
    )
}

fn preferences_section(state: &State, dlg: &TimeSettingsDialog) -> El {
    let mut state_pills = row().flex_wrap().gap(4.0).child(selected_pill(
        "pref-state-default",
        "Arbeitsbereich",
        dlg.pref_holiday_state.is_none(),
        |s| {
            if let Some(d) = s.time.settings_dialog.as_mut() {
                d.pref_holiday_state = None;
            }
        },
    ));
    for (code, name) in GERMAN_STATES {
        let code_s = (*code).to_string();
        let active = dlg.pref_holiday_state.as_deref() == Some(*code);
        state_pills = state_pills.child(selected_pill(
            &format!("pref-state-{code}"),
            name,
            active,
            move |s| {
                if let Some(d) = s.time.settings_dialog.as_mut() {
                    d.pref_holiday_state = Some(code_s.clone());
                }
            },
        ));
    }

    let body = col()
        .w_full()
        .gap(10.0)
        .child(checkbox(
            "pref-rem-enabled",
            "Erinnerung wenn während der Arbeitszeit kein Timer läuft",
            dlg.pref_reminder_enabled,
            |s: &mut State, _| {
                if let Some(d) = s.time.settings_dialog.as_mut() {
                    d.pref_reminder_enabled = !d.pref_reminder_enabled;
                }
            },
        ))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(10.0)
                .child(
                    col().w(120.0).gap(4.0)
                        .child(label("Arbeitsbeginn", META, text_2()))
                        .child(
                            input(&dlg.pref_work_start, "pref-work-start", "Beginn", "09:00")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().pref_work_start),
                        ),
                )
                .child(
                    col().w(120.0).gap(4.0)
                        .child(label("Arbeitsende", META, text_2()))
                        .child(
                            input(&dlg.pref_work_end, "pref-work-end", "Ende", "18:00")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().pref_work_end),
                        ),
                )
                .child(
                    col().w(140.0).gap(4.0)
                        .child(label("Erinnern nach (Min.)", META, text_2()))
                        .child(
                            input(&dlg.pref_reminder_after, "pref-rem-after", "Minuten", "45")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().pref_reminder_after),
                        ),
                )
                .child(
                    col().w(130.0).gap(4.0)
                        .child(label("Tagesgrenze", META, text_2()))
                        .child(
                            input(&dlg.pref_cutoff, "pref-cutoff", "Tagesgrenze", "19:00")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().pref_cutoff),
                        ),
                )
                .child(
                    col().w(140.0).gap(4.0)
                        .child(label("Langläufer (Min.)", META, text_2()))
                        .child(
                            input(&dlg.pref_long_run, "pref-long-run", "Minuten", "600")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().pref_long_run),
                        ),
                )
                .child(
                    col().w(160.0).gap(4.0)
                        .child(label("Tagesziel (Std., optional)", META, text_2()))
                        .child(
                            input(&dlg.pref_target_hours, "pref-target-hours", "Tagesziel", "leer = kein Ziel")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().pref_target_hours),
                        ),
                ),
        )
        .child(
            col()
                .gap(4.0)
                .child(label("Mein Bundesland (Feiertage)", META, text_2()))
                .child(state_pills),
        )
        .children(dlg.pref_error.as_ref().map(|e| label(e, META, glut()).wrap().role("status")))
        .child(row().child(
            primary(
                state,
                "pref-save-btn",
                "Erinnerungen speichern",
                196.0,
                State::time_save_preferences,
            )
            .disabled(state.pending.is_some()),
        ));
    time_section(Some("Erinnerungen & Feiertage"), None, body)
}

fn kv_row(k: &str, v: &str) -> El {
    col()
        .gap(2.0)
        .child(label(k, META, text_3()))
        .child(label(v, BODY, text_1()))
}

fn workspace_settings_section(state: &State, dlg: &TimeSettingsDialog) -> El {
    let curr = dlg.currency.text.as_str();
    let mut wd_row = row().flex_wrap().gap(6.0);
    for (idx, name) in DAY_NAMES.iter().enumerate() {
        let day_num = (idx + 1) as u8;
        let checked = dlg.workdays.contains(&day_num);
        wd_row = wd_row.child(checkbox(
            &format!("ts-wd-{day_num}"),
            name,
            checked,
            move |s: &mut State, _| {
                if let Some(d) = s.time.settings_dialog.as_mut() {
                    if d.workdays.contains(&day_num) {
                        d.workdays.retain(|&v| v != day_num);
                    } else {
                        d.workdays.push(day_num);
                        d.workdays.sort();
                    }
                }
            },
        ));
    }

    let round_row = row()
        .flex_wrap()
        .gap(6.0)
        .child(selected_pill("ts-rnd-0", "Exakt", dlg.rounding == 0, |s| {
            if let Some(d) = s.time.settings_dialog.as_mut() { d.rounding = 0; }
        }))
        .child(selected_pill("ts-rnd-6", "6 Minuten", dlg.rounding == 6, |s| {
            if let Some(d) = s.time.settings_dialog.as_mut() { d.rounding = 6; }
        }))
        .child(selected_pill("ts-rnd-15", "15 Minuten", dlg.rounding == 15, |s| {
            if let Some(d) = s.time.settings_dialog.as_mut() { d.rounding = 15; }
        }))
        .child(selected_pill("ts-mode-up", "Aufrunden", dlg.rounding_mode != "nearest", |s| {
            if let Some(d) = s.time.settings_dialog.as_mut() { d.rounding_mode = "up".into(); }
        }))
        .child(selected_pill(
            "ts-mode-nearest",
            "Zum nächsten Schritt",
            dlg.rounding_mode == "nearest",
            |s| {
                if let Some(d) = s.time.settings_dialog.as_mut() { d.rounding_mode = "nearest".into(); }
            },
        ));

    let body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col().grow(1.0).gap(4.0)
                        .child(label(format!("Standardstundensatz ({curr})"), META, text_2()))
                        .child(
                            input(&dlg.rate, "ts-rate", "Standardstundensatz", "120,00")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().rate),
                        ),
                )
                .child(
                    col().w(120.0).gap(4.0)
                        .child(label("Währung", META, text_2()))
                        .child(
                            input(&dlg.currency, "ts-currency", "Währung", "EUR")
                                .max_len(3)
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().currency),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col().grow(1.0).gap(4.0)
                        .child(label("Kapazität pro Arbeitstag in Minuten", META, text_2()))
                        .child(
                            input(&dlg.capacity, "ts-capacity", "Kapazität", "480")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().capacity),
                        ),
                )
                .child(
                    col().grow(1.0).gap(4.0)
                        .child(label("Zeiten sperren bis", META, text_2()))
                        .child(
                            input(&dlg.locked_until, "ts-locked", "Sperrdatum", "JJJJ-MM-TT")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().locked_until),
                        ),
                ),
        )
        .child(col().gap(4.0).child(label("Rundung", META, text_2())).child(round_row))
        .child(col().gap(4.0).child(label("Arbeitstage", META, text_2())).child(wd_row))
        .child({
            let mut ws_states = row().flex_wrap().gap(4.0);
            for (code, name) in GERMAN_STATES {
                let code_s = (*code).to_string();
                let active = dlg.holiday_state == *code;
                ws_states = ws_states.child(selected_pill(
                    &format!("ts-state-{code}"),
                    name,
                    active,
                    move |s| {
                        if let Some(d) = s.time.settings_dialog.as_mut() {
                            d.holiday_state = code_s.clone();
                        }
                    },
                ));
            }
            col()
                .gap(4.0)
                .child(label("Bundesland (Standard für Feiertage)", META, text_2()))
                .child(ws_states)
        })
        .child(
            row()
                .flex_wrap()
                .gap(12.0)
                .child(checkbox("ts-req-proj", "Projekt erforderlich", dlg.require_project, |s: &mut State, _| {
                    if let Some(d) = s.time.settings_dialog.as_mut() { d.require_project = !d.require_project; }
                }))
                .child(checkbox("ts-req-desc", "Beschreibung erforderlich", dlg.require_description, |s: &mut State, _| {
                    if let Some(d) = s.time.settings_dialog.as_mut() { d.require_description = !d.require_description; }
                })),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col().grow(1.0).gap(4.0)
                        .child(label("Firma auf dem Leistungsnachweis", META, text_2()))
                        .child(
                            input(&dlg.company_name, "ts-company", "Firma", "Firma GmbH")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().company_name),
                        ),
                )
                .child(
                    col().grow(1.0).gap(4.0)
                        .child(label("Firmenadresse", META, text_2()))
                        .child(
                            input(&dlg.company_address, "ts-address", "Firmenadresse", "Straße, PLZ Ort")
                                .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().company_address),
                        ),
                ),
        )
        .children(dlg.error.as_ref().map(|e| label(e, META, glut()).wrap().role("status")))
        .child(row().child(
            primary(
                state,
                "ts-save-workspace",
                "Einstellungen speichern",
                200.0,
                State::time_save_workspace_settings,
            )
            .disabled(state.pending.is_some()),
        ));

    time_section(Some("Arbeitsbereich"), None, body)
}

fn clients_section(state: &State, dlg: &TimeSettingsDialog) -> El {
    let body = if let Some(form) = &dlg.client_form {
        client_form_view(state, form)
    } else if state.time.clients.is_empty() {
        quiet("Noch keine Kunden.")
    } else {
        let mut list = col().w_full().gap(4.0);
        for c in &state.time.clients {
            let edited = c.clone();
            list = list.child(
                row()
                    .key(format!("client-row-{}", c.id))
                    .w_full()
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .border_sides([0.0, 0.0, 1.0, 0.0], line())
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(label(&c.name, META_STRONG, text_1()).truncate())
                            .children(c.archived_at.as_ref().map(|_| label("Archiviert", KEY, text_3()))),
                    )
                    .child(ghost(
                        &format!("client-edit-{}", c.id),
                        "Bearbeiten",
                        None,
                        move |s: &mut State, tx| s.time_open_client_form(Some(edited.clone()), tx),
                    )),
            );
        }
        list
    };
    time_section(
        Some("Kunden"),
        Some(ghost(
            "client-add-btn",
            "Kunde hinzufügen",
            Some(&icons::PLUS),
            |s: &mut State, tx| s.time_open_client_form(None, tx),
        )),
        body,
    )
}

fn client_form_view(state: &State, form: &ClientFormState) -> El {
    let round_row = row()
        .flex_wrap()
        .gap(5.0)
        .child(selected_pill("cl-rnd-def", "Arbeitsbereich verwenden", form.rounding.is_none(), |s| {
            if let Some(f) = s.time.settings_dialog.as_mut().and_then(|d| d.client_form.as_mut()) {
                f.rounding = None;
            }
        }))
        .child(selected_pill("cl-rnd-0", "Exakt", form.rounding == Some(0), |s| {
            if let Some(f) = s.time.settings_dialog.as_mut().and_then(|d| d.client_form.as_mut()) {
                f.rounding = Some(0);
            }
        }))
        .child(selected_pill("cl-rnd-6", "6 Minuten", form.rounding == Some(6), |s| {
            if let Some(f) = s.time.settings_dialog.as_mut().and_then(|d| d.client_form.as_mut()) {
                f.rounding = Some(6);
            }
        }))
        .child(selected_pill("cl-rnd-15", "15 Minuten", form.rounding == Some(15), |s| {
            if let Some(f) = s.time.settings_dialog.as_mut().and_then(|d| d.client_form.as_mut()) {
                f.rounding = Some(15);
            }
        }));

    let mut actions = row()
        .flex_wrap()
        .gap(8.0)
        .child(
            primary(state, "client-save-btn", "Kunde speichern", 160.0, State::time_save_client)
                .disabled(state.pending.is_some()),
        )
        .child(ghost("client-cancel-btn", "Abbrechen", None, |s: &mut State, _| {
            if let Some(d) = s.time.settings_dialog.as_mut() {
                d.client_form = None;
            }
        }));
    if let Some(editing) = &form.editing {
        actions = actions.child(
            ghost(
                "client-archive-btn",
                if editing.archived_at.is_some() {
                    "Wiederherstellen"
                } else {
                    "Archivieren"
                },
                None,
                State::time_archive_client,
            )
            .disabled(state.pending.is_some()),
        );
    }

    col()
        .w_full()
        .gap(10.0)
        .child(
            col().gap(4.0).child(label("Name", META, text_2())).child(
                input(&form.name, "client-name-input", "Name", "Kundenname")
                    .max_len(crate::text_limits::CLIENT_NAME)
                    .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().client_form.as_mut().unwrap().name),
            ),
        )
        .child(col().gap(4.0).child(label("Rundung", META, text_2())).child(round_row))
        .child(
            col().gap(4.0).child(label("Rechnungsadresse", META, text_2())).child(
                input(&form.address, "client-address-input", "Rechnungsadresse", "Straße, PLZ Ort")
                    .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().client_form.as_mut().unwrap().address),
            ),
        )
        .children(form.error.as_ref().map(|e| label(e, META, glut()).wrap().role("status")))
        .child(actions)
}

fn rates_section(state: &State, dlg: &TimeSettingsDialog) -> El {
    let data = state.model.data.as_ref();
    let curr = state
        .time
        .settings
        .as_ref()
        .map(|s| s.currency.as_str())
        .unwrap_or("EUR");

    let mut person_pills = row().flex_wrap().gap(4.0);
    if let Some(data) = data {
        for a in data.actors.iter().filter(|a| !a.agent()) {
            let h = a.handle.clone();
            let active = dlg.person_form.as_ref().is_some_and(|f| f.handle == h);
            person_pills = person_pills.child(selected_pill(
                &format!("rate-person-{h}"),
                &a.name,
                active,
                move |s| s.time_select_person_settings(Some(h.clone())),
            ));
        }
    }
    let mut person_col = col()
        .grow(1.0)
        .min_w(280.0)
        .gap(8.0)
        .child(label("Person", META_STRONG, text_2()))
        .child(person_pills);
    if let Some(pf) = &dlg.person_form {
        person_col = person_col.child(person_rate_form(state, pf, curr));
    }

    let mut project_pills = row().flex_wrap().gap(4.0);
    if let Some(data) = data {
        for p in &data.projects {
            let slug = p.slug.clone();
            let active = dlg.project_form.as_ref().is_some_and(|f| f.slug == slug);
            project_pills = project_pills.child(selected_pill(
                &format!("rate-proj-{slug}"),
                &p.name,
                active,
                move |s| {
                    let form = s.make_project_time_form(&slug);
                    if let Some(d) = s.time.settings_dialog.as_mut() {
                        d.project_form = form;
                    }
                },
            ));
        }
    }
    let mut project_col = col()
        .grow(1.0)
        .min_w(280.0)
        .gap(8.0)
        .child(label("Projekt", META_STRONG, text_2()))
        .child(project_pills);
    if let Some(pf) = &dlg.project_form {
        project_col = project_col.child(project_time_form_view(state, pf, false));
    }

    time_section(
        Some("Stundensätze und Kapazität"),
        None,
        row()
            .w_full()
            .flex_wrap()
            .gap(16.0)
            .items_start()
            .child(person_col)
            .child(project_col),
    )
}

fn person_rate_form(state: &State, form: &PersonRateForm, curr: &str) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(
            col().gap(3.0)
                .child(label(format!("Stundensatz ({curr})"), META, text_2()))
                .child(
                    input(&form.rate, "person-rate-input", "Stundensatz", "130,00")
                        .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().person_form.as_mut().unwrap().rate),
                ),
        )
        .child(
            col().gap(3.0)
                .child(label(format!("Interne Kosten pro Stunde ({curr})"), META, text_2()))
                .child(
                    input(&form.cost, "person-cost-input", "Interne Kosten", "75,00")
                        .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().person_form.as_mut().unwrap().cost),
                ),
        )
        .child(
            col().gap(3.0)
                .child(label("Kapazität in Minuten", META, text_2()))
                .child(
                    input(&form.capacity, "person-cap-input", "Kapazität", "Arbeitsbereich")
                        .on_edit(|s: &mut State| &mut s.time.settings_dialog.as_mut().unwrap().person_form.as_mut().unwrap().capacity),
                ),
        )
        .children(form.error.as_ref().map(|e| label(e, META, glut()).wrap().role("status")))
        .child(row().child(
            ghost("person-rate-save", "Person speichern", None, State::time_save_person_settings)
                .disabled(state.pending.is_some()),
        ))
}

fn project_form_mut(s: &mut State, modal: bool) -> &mut ProjectTimeForm {
    if modal {
        s.time.project_time_form.as_mut().unwrap()
    } else {
        s.time.settings_dialog.as_mut().unwrap().project_form.as_mut().unwrap()
    }
}

fn project_time_form_view(state: &State, form: &ProjectTimeForm, modal: bool) -> El {
    let owner = state.time_is_owner();
    let curr = state
        .time
        .settings
        .as_ref()
        .map(|s| s.currency.as_str())
        .unwrap_or("EUR");

    let mut client_pills = row().flex_wrap().gap(4.0).child(selected_pill(
        "ptf-client-none",
        "Kein Kunde",
        form.client.is_none(),
        move |s| project_form_mut(s, modal).client = None,
    ));
    for c in &state.time.clients {
        let id = c.id.clone();
        let active = form.client.as_deref() == Some(id.as_str());
        client_pills = client_pills.child(selected_pill(
            &format!("ptf-client-{id}"),
            &c.name,
            active,
            move |s| project_form_mut(s, modal).client = Some(id.clone()),
        ));
    }

    let mut box_el = col()
        .w_full()
        .gap(8.0)
        .child(col().gap(3.0).child(label("Kunde", META, text_2())).child(client_pills));

    if owner {
        box_el = box_el
            .child(
                col().gap(3.0)
                    .child(label(format!("Stundensatz ({curr})"), META, text_2()))
                    .child(
                        input(&form.rate, "proj-time-rate", "Stundensatz", "140,00")
                            .on_edit(move |s: &mut State| &mut project_form_mut(s, modal).rate),
                    ),
            )
            .child(
                col().gap(3.0)
                    .child(label(format!("Geldbudget ({curr})"), META, text_2()))
                    .child(
                        input(&form.budget_cents, "proj-time-budget-cents", "Geldbudget", "4000,00")
                            .on_edit(move |s: &mut State| &mut project_form_mut(s, modal).budget_cents),
                    ),
            );
    }

    box_el = box_el
        .child(
            col().gap(3.0)
                .child(label("Zeitbudget in Stunden", META, text_2()))
                .child(
                    input(&form.budget, "proj-time-budget", "Zeitbudget", "40,00")
                        .on_edit(move |s: &mut State| &mut project_form_mut(s, modal).budget),
                ),
        )
        .child(checkbox(
            "proj-time-budget-monthly",
            "Budget monatlich neu zählen",
            form.budget_monthly,
            move |s: &mut State, _| {
                let f = project_form_mut(s, modal);
                f.budget_monthly = !f.budget_monthly;
            },
        ))
        .child(checkbox(
            "proj-time-billable",
            "Neue Einträge sind abrechenbar",
            form.billable,
            move |s: &mut State, _| {
                let f = project_form_mut(s, modal);
                f.billable = !f.billable;
            },
        ))
        .children(form.error.as_ref().map(|e| label(e, META, glut()).wrap().role("status")))
        .child(row().child(
            ghost(
                "proj-time-save",
                "Projekt speichern",
                None,
                move |s: &mut State, tx| s.time_save_project_settings(modal, tx),
            )
            .disabled(state.pending.is_some()),
        ));
    box_el
}

pub fn project_time_modal(state: &State, form: &ProjectTimeForm, look: Look) -> El {
    modal_shell(
        "project-time-modal",
        "Zeiteinstellungen des Projekts",
        500.0,
        look,
        |s, tx| {
            s.time.project_time_form = None;
            tx.blur();
        },
        project_time_form_view(state, form, true),
    )
}
