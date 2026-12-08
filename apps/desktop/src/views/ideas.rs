use super::*;
use crate::{
    api::ideas::{
        ExperimentItem, IdeaListItem, PlaybookItem, decision_reason_label, find_similar,
        format_short_date, outcome_label, playbook_assignee_label, stage_label,
    },
    ideas::{
        ArchiveFilter, ArchiveSort, DecisionDraft, IdeaAction, IdeaTab, PipelineCol,
        PlaybookDraft, RoundDialogDraft, WandFilter, WandSort, stage_tone_color,
    },
};
use rune::{Drag, Phase, ScrollSpec};

pub(super) fn clean_math(text: &str) -> String {
    text.replace('≥', ">=").replace('≤', "<=")
}

pub fn view(state: &State, look: Look, window_w: f32) -> El {
    let rail_w = if state.shell.compact { 64.0 } else { RAIL };
    let content_w = (window_w - rail_w - 56.0).max(480.0);

    if state.ideas.open.is_some() {
        return super::idea_detail::view(state, look, content_w);
    }

    let overview = match &state.ideas.overview {
        Some(Ok(bundle)) => bundle,
        Some(Err(err)) => {
            return wrap_page(
                content_w,
                col()
                    .w_full()
                    .gap(16.0)
                    .child(header("Ideen", None, None))
                    .child(
                        tile(col().key("ideas-error").w_full().padding(20.0).gap(12.0).radius(18.0))
                            .child(label("Ideen konnten nicht geladen werden.", TITLE, text_1()))
                            .child(label(err.one_line(), BODY, hex("#ffb59e")).wrap())
                            .child(row().child(ghost(
                                "ideas-retry",
                                "Erneut versuchen",
                                None,
                                |s, _| s.load_ideas_overview(),
                            ))),
                    ),
            );
        }
        None => {
            return wrap_page(
                content_w,
                col()
                    .w_full()
                    .gap(16.0)
                    .child(header("Ideen", Some("Lade Ideen …".into()), None)),
            );
        }
    };

    let active_count = overview
        .active
        .iter()
        .filter(|i| matches!(i.stage.as_str(), "funke" | "auswahl" | "validierung"))
        .count();
    let running_exp_count = overview
        .experiments
        .iter()
        .filter(|e| e.state == "laeuft")
        .count();
    let exp_word = if running_exp_count == 1 {
        "laufendes Experiment"
    } else {
        "laufende Experimente"
    };
    let lede = format!(
        "{active_count} aktiv · {running_exp_count} {exp_word} · {} gesamt",
        overview.active.len()
    );

    let mut tabs = row()
        .key("ideas-tabs")
        .padding(3.0)
        .gap(2.0)
        .radius(999.0)
        .fill(shade(0.32))
        .border(1.0, line());
    for tab in IdeaTab::ALL {
        let active = state.ideas.tab == tab;
        let mut btn = row()
            .key(format!("idea-tab-{}", tab.slug()))
            .role("button")
            .label(tab.label())
            .help(tab.hint())
            .a11y_selected(active)
            .focusable(true)
            .press_on_return()
            .h(28.0)
            .px(11.0)
            .center_y()
            .radius(999.0)
            .hover_fill(fill_1())
            .press_scale(0.97)
            .focus_ring(2.0, 2.0, strom().alpha(0.7))
            .on_press_tx(move |s: &mut State, tx| s.set_idea_tab(tab, tx))
            .child(label(tab.label(), META_STRONG, if active { text_1() } else { text_2() }));
        if active {
            btn = lit(btn.fill(Color::WHITE.alpha(0.08)));
        }
        tabs = tabs.child(btn);
    }

    let head = col()
        .w_full()
        .gap(12.0)
        .pb(16.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_end()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(label("Ideen", PAGE, text_1()))
                        .child(label(lede, META, text_2())),
                )
                .child(primary(state, "ideas-new-btn", "Idee festhalten", 148.0, |s, tx| {
                    s.open_quick_idea(tx);
                })),
        )
        .child(row().w_full().child(tabs).child(el().grow(1.0)));

    let content = match state.ideas.tab {
        IdeaTab::Wand => wand_view(state, overview, content_w),
        IdeaTab::Pipeline => pipeline_view(state, content_w),
        IdeaTab::Matrix => matrix_view(state, content_w),
        IdeaTab::Experimente => experiments_view(state, &overview.experiments),
        IdeaTab::Archiv => archive_view(state, content_w),
        IdeaTab::Vorlagen => playbooks_view(state, &overview.playbooks, content_w),
    };

    wrap_page(content_w, col().key("ideas-page").w_full().child(head).child(content))
}

fn wrap_page(content_w: f32, body: El) -> El {
    let max_w = content_w.clamp(560.0, 1180.0);
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .pb(32.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(20.0)
        .child(col().w_full().max_w(max_w).child(body))
}

fn chip_btn(
    key: &str,
    caption: &str,
    active: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut btn = row()
        .key(key)
        .role("button")
        .label(caption)
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .h(30.0)
        .px(12.0)
        .center_y()
        .radius(999.0)
        .fill(fill_1())
        .border(1.0, line())
        .hover_fill(fill_2())
        .press_scale(0.97)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(press)
        .child(label(caption, META_STRONG, if active { text_1() } else { text_2() }));
    if active {
        btn = lit(btn.fill(Color::WHITE.alpha(0.09)));
    }
    btn
}

// ============================================================================
// 1. WandView
// ============================================================================

fn wand_view(state: &State, bundle: &crate::api::ideas::IdeasBundle, content_w: f32) -> El {
    let round_known = bundle.round.is_known();
    let round = bundle.round.as_option();
    let round_active = round.is_some_and(|r| r.closed_at.is_none());
    let countdown = state.ideas.round_countdown();
    let round_expired = round_active && countdown.as_ref().is_some_and(|(_, exp)| *exp);

    let similar = find_similar(&state.ideas.wand_title.text, &bundle.all);

    // Fast capture bar
    let mut capture = tile(col().key("wand-capture").w_full().padding(14.0).gap(10.0).radius(20.0))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    input(
                        &state.ideas.wand_title,
                        "wand-capture-title",
                        "Neue Idee festhalten",
                        "Neue Idee festhalten …",
                    )
                    .max_len(140)
                    .grow(1.0)
                    .min_w(0.0)
                    .on_edit(|s: &mut State| &mut s.ideas.wand_title)
                    .on_submit(|s: &mut State, tx| s.submit_wand_capture(tx)),
                )
                .child(ghost(
                    "wand-toggle-summary",
                    if state.ideas.wand_show_summary { "Ohne Kurztext" } else { "+ Problem" },
                    None,
                    |s, _| s.ideas.wand_show_summary = !s.ideas.wand_show_summary,
                ))
                .child(primary(state, "wand-capture-submit", "An die Wand", 126.0, |s, tx| {
                    s.submit_wand_capture(tx);
                })),
        );

    if state.ideas.wand_show_summary {
        capture = capture.child(
            input(
                &state.ideas.wand_summary,
                "wand-capture-summary",
                "Kurzbeschreibung",
                "Wer hat welches Problem? (1–2 Sätze, optional)",
            )
            .max_len(600)
            .on_edit(|s: &mut State| &mut s.ideas.wand_summary)
            .on_submit(|s: &mut State, tx| s.submit_wand_capture(tx)),
        );
    }

    if !similar.is_empty() {
        let mut chips = row().w_full().gap(6.0).flex_wrap();
        for item in similar {
            let num = item.num;
            chips = chips.child(
                row()
                    .key(format!("wand-similar-{num}"))
                    .role("button")
                    .label(&item.title)
                    .focusable(true)
                    .press_on_return()
                    .h(28.0)
                    .px(10.0)
                    .gap(6.0)
                    .center_y()
                    .radius(999.0)
                    .fill(fill_2())
                    .hover_border(line_strong())
                    .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx))
                    .child(label(format!("I-{num}"), MONO, text_3()))
                    .child(label(&item.title, META, text_1()).max_w(210.0).truncate())
                    .child(label(format!("· {}", stage_label(&item.stage)), META, text_3())),
            );
        }
        capture = capture.child(
            col()
                .w_full()
                .padding(10.0)
                .gap(6.0)
                .radius(14.0)
                .fill(fill_1())
                .border(1.0, line())
                .child(
                    label(
                        "Ähnliche Ideen bereits vorhanden – vielleicht ergänzen statt doppeln:",
                        EYEBROW,
                        text_3(),
                    )
                    .wrap(),
                )
                .child(chips),
        );
    }

    let mut page = col().key("wand-view").w_full().gap(16.0).child(capture);

    // Active blind round banner
    if let Some(round) = round.filter(|_| round_active) {
        let remaining = round.votes_each.saturating_sub(round.my_votes.len());
        let timer_text = countdown
            .as_ref()
            .map(|(s, _)| s.as_str())
            .unwrap_or("Zeit abgelaufen");
        let desc = if round_expired {
            "Abstimmungszeit abgelaufen · Aufdecken, um die Ergebnisse anzuzeigen.".to_string()
        } else {
            format!(
                "Du hast noch {remaining} von {} Stimmen frei · Ergebnisse erst beim Aufdecken sichtbar.",
                round.votes_each
            )
        };
        page = page.child(
            tile(
                row()
                    .key("blind-round-banner")
                    .w_full()
                    .padding(14.0)
                    .gap(12.0)
                    .center_y()
                    .radius(18.0),
            )
            .border(1.0, strom().alpha(0.45))
            .child(el().w(3.0).h(36.0).radius(2.0).fill(strom()))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(label("Verdeckte Abstimmung läuft", STRONG, text_1()))
                            .child(super::lists::capsule(timer_text, strom())),
                    )
                    .child(label(desc, META, text_2()).wrap()),
            )
            .child(primary(state, "round-close-btn", "Aufdecken", 118.0, |s, tx| {
                s.close_blind_round(tx);
            })),
        );
    }

    // Closed round revealed results banner
    if let Some(round) = round.filter(|r| {
        r.closed_at.is_some()
            && r.results.as_ref().is_some_and(|res| !res.is_empty())
            && state.ideas.dismissed_round.as_deref() != Some(r.id.as_str())
    }) {
        let round_id = round.id.clone();
        let results = round.results.as_deref().unwrap_or(&[]);
        let mut pills = row().w_full().gap(8.0).flex_wrap();
        for (idx, res) in results.iter().take(6).enumerate() {
            let num = res.num;
            let mut pill = row()
                .key(format!("round-res-{num}"))
                .role("button")
                .label(&res.title)
                .focusable(true)
                .press_on_return()
                .h(30.0)
                .px(12.0)
                .gap(7.0)
                .center_y()
                .radius(999.0)
                .fill(if idx == 0 { strom().alpha(0.22) } else { fill_1() })
                .border(1.0, if idx == 0 { strom().alpha(0.55) } else { line() })
                .hover_fill(fill_2())
                .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx))
                .child(label(format!("{}×", res.votes), MONO, text_1()))
                .child(label(format!("I-{num}"), MONO, text_3()))
                .child(label(&res.title, META, text_1()).max_w(200.0).truncate());
            if idx == 0 {
                pill = lit(pill);
            }
            pills = pills.child(pill);
        }
        page = page.child(
            tile(col().key("round-results-banner").w_full().padding(14.0).gap(10.0).radius(18.0))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            label(
                                format!(
                                    "Ergebnis der letzten Abstimmung ({} Stimmgeber)",
                                    round.participants.unwrap_or(0)
                                ),
                                META_STRONG,
                                text_1(),
                            )
                            .grow(1.0),
                        )
                        .child(ghost("round-dismiss", "Ausblenden", None, move |s, _| {
                            s.ideas.dismissed_round = Some(round_id.clone());
                        })),
                )
                .child(pills),
        );
    }

    // Filter, sort, blind round trigger
    let mut filters = row().gap(6.0).flex_wrap();
    for f in WandFilter::ALL {
        filters = filters.child(chip_btn(
            &format!("wand-filter-{f:?}"),
            f.label(),
            state.ideas.wand_filter == f,
            move |s, _| s.ideas.wand_filter = f,
        ));
    }
    let mut sort_bar = row().gap(6.0).center_y().flex_wrap();
    for s_opt in WandSort::ALL {
        sort_bar = sort_bar.child(chip_btn(
            &format!("wand-sort-{s_opt:?}"),
            s_opt.label(),
            state.ideas.wand_sort == s_opt,
            move |s, _| s.ideas.wand_sort = s_opt,
        ));
    }
    if !round_active {
        sort_bar = sort_bar.child(ghost(
            "round-start-btn",
            "Abstimmung starten",
            Some(&icons::CLOCK),
            |s, tx| {
                s.ideas.round_dialog = Some(RoundDialogDraft::default());
                tx.focus("round-minutes", true);
            },
        ));
    }
    page = page.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .flex_wrap()
            .child(filters)
            .child(el().grow(1.0))
            .child(sort_bar),
    );

    // Filtered & sorted cards
    let mut visible: Vec<&IdeaListItem> = bundle
        .active
        .iter()
        .filter(|i| state.ideas.wand_filter.matches(&i.stage))
        .collect();
    visible.sort_by(|a, b| match state.ideas.wand_sort {
        WandSort::Votes => b.votes.cmp(&a.votes).then_with(|| b.num.cmp(&a.num)),
        WandSort::Wert => b
            .avg_wert
            .unwrap_or(0.0)
            .partial_cmp(&a.avg_wert.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.votes.cmp(&a.votes)),
        WandSort::Newest => b.created_at.cmp(&a.created_at).then_with(|| b.num.cmp(&a.num)),
    });

    if visible.is_empty() {
        let msg = if bundle.active.is_empty() {
            "Hier landen eure Produktideen. Tippe oben einfach einen Titel ein und drücke Enter."
        } else {
            "Keine Ideen in dieser Phase."
        };
        return page.child(empty(msg, "wand-empty"));
    }

    let cols = if content_w >= 880.0 {
        3
    } else if content_w >= 540.0 {
        2
    } else {
        1
    };
    let mut grid = col().key("wand-grid").w_full().gap(12.0);
    for chunk in visible.chunks(cols) {
        let mut r = row().w_full().gap(12.0).items_stretch();
        for item in chunk {
            r = r.child(wand_card(state, item, round, round_known, round_active, round_expired));
        }
        for _ in chunk.len()..cols {
            r = r.child(el().grow(1.0).w(0.0));
        }
        grid = grid.child(r);
    }
    page.child(grid)
}

fn wand_card(
    state: &State,
    item: &IdeaListItem,
    round: Option<&crate::api::ideas::RoundStatus>,
    round_known: bool,
    round_active: bool,
    round_expired: bool,
) -> El {
    let data = state.model.data.as_ref();
    let owner = item
        .owner
        .as_deref()
        .and_then(|h| data.and_then(|d| d.actor(None, Some(h))));
    let voted_in_round = round_active && round.is_some_and(|r| r.my_votes.contains(&item.num));
    let is_voted = if !round_known {
        false
    } else if round_active {
        voted_in_round
    } else {
        item.my_vote
    };
    let num = item.num;
    let my_vote = item.my_vote;
    let can_vote = round_known && !round_expired;
    let vote_caption = if !round_known {
        "…".into()
    } else if round_active {
        if voted_in_round { "✓".into() } else { "+1".into() }
    } else {
        item.votes.to_string()
    };

    let mut vote_btn = row()
        .key(format!("wand-vote-{num}"))
        .role("button")
        .label(if is_voted { "Stimme zurücknehmen" } else { "Idee unterstützen" })
        .focusable(can_vote)
        .press_on_return()
        .h(28.0)
        .px(10.0)
        .gap(5.0)
        .center_y()
        .radius(999.0)
        .fill(if is_voted { strom().alpha(0.26) } else { fill_1() })
        .border(1.0, if is_voted { strom().alpha(0.6) } else { line() })
        .hover_fill(fill_2())
        .press_scale(0.95)
        .child(icon(&icons::ARROW_UP, 12.0, if is_voted { text_1() } else { text_2() }))
        .child(label(vote_caption, MONO, if is_voted { text_1() } else { text_2() }));
    if can_vote {
        vote_btn = vote_btn.on_press_tx(move |s: &mut State, tx| s.toggle_idea_vote(num, my_vote, tx));
    }

    let mut top = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(label(format!("I-{num}"), MONO, text_3()))
        .child(super::lists::capsule(stage_label(&item.stage), stage_tone_color(&item.stage)));
    if item.creator_kind.as_deref() == Some("agent") {
        top = top.child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon(&icons::SPARK, 11.0, strom()))
                .child(label(item.creator.as_deref().unwrap_or("agent"), MONO, text_3())),
        );
    }
    top = top.child(el().grow(1.0)).child(vote_btn);

    let mut body = col()
        .key(format!("wand-open-{num}"))
        .role("button")
        .label(&item.title)
        .focusable(true)
        .press_on_return()
        .w_full()
        .grow(1.0)
        .gap(6.0)
        .radius(10.0)
        .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx))
        .child(label(&item.title, TITLE, text_1()).wrap());
    if let Some(summary) = item.summary.as_deref().filter(|s| !s.trim().is_empty()) {
        body = body.child(label(summary, META, text_2()).wrap());
    }

    let mut stats = row().w(0.0).grow(1.0).min_w(0.0).gap(6.0).flex_wrap().center_y();
    if item.evidence.einsatz > 0 {
        stats = stats.child(label(format!("{} Einsatz", item.evidence.einsatz), META_STRONG, minze()));
    } else if item.evidence.meinung > 0 {
        stats = stats.child(label(format!("{} Meinung", item.evidence.meinung), META, text_3()));
    }
    if item.running_experiments > 0 {
        let col_c = if item.overdue_experiments > 0 { hex("#ffb7a3") } else { strom() };
        stats = stats.child(label(format!("{} Exp.", item.running_experiments), META, col_c));
    }
    if let Some(w) = item.avg_wert {
        stats = stats.child(label(
            format!(
                "W{w:.1}·A{:.1}·S{:.1}",
                item.avg_aufwand.unwrap_or(0.0),
                item.avg_sicherheit.unwrap_or(0.0)
            ),
            MONO,
            text_3(),
        ));
    }
    let mut footer = row().w_full().gap(8.0).center_y().pt(4.0).child(stats);
    if owner.is_some() {
        footer = footer.child(avatar(owner, 22.0));
    }

    let mut card = tile(
        col()
            .key(format!("wand-card-{num}"))
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .padding(16.0)
            .gap(10.0)
            .radius(18.0),
    )
    .hover_border(line_strong())
    .child(top)
    .child(body);

    if let Some(risk) = &item.riskiest_assumption {
        card = card.child(
            el().w_full()
                .px(10.0)
                .py(7.0)
                .radius(10.0)
                .fill(fill_1())
                .child(label(format!("Riskant: {}", risk.statement), META, text_2()).truncate()),
        );
    }

    card = card.child(footer);

    if item.overdue_experiments > 0 {
        card = card.border(1.0, glut().alpha(0.45));
    }
    card
}

// ============================================================================
// 2. PipelineView
// ============================================================================

fn pipeline_view(state: &State, content_w: f32) -> El {
    let active = state.ideas.active_ideas();
    if active.is_empty() {
        return col()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(empty(
                "Hier wandern Ideen von Funke über Auswahl und Validierung bis zur Entscheidung.",
                "pipeline-empty",
            ))
            .child(primary(state, "pipeline-first", "Erste Idee festhalten", 184.0, |s, tx| {
                s.open_quick_idea(tx);
            }));
    }

    let cols = state.ideas.pipeline_columns();
    let validating_count = cols[2].len();

    let mut page = col().key("pipeline-view").w_full().gap(14.0);
    if validating_count > 3 {
        page = page.child(
            row()
                .key("pipeline-wip-warning")
                .w_full()
                .padding(12.0)
                .gap(10.0)
                .center_y()
                .radius(14.0)
                .fill(bernstein().alpha(0.12))
                .border(1.0, bernstein().alpha(0.38))
                .child(el().w(3.0).h(26.0).radius(2.0).fill(bernstein()))
                .child(
                    label(
                        format!(
                            "Gerade {validating_count} Ideen gleichzeitig in Validierung – drei zur selben Zeit reichen, damit Experimente sauber ausgewertet werden."
                        ),
                        META,
                        text_1(),
                    )
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
                ),
        );
    }

    let mut col_els = Vec::with_capacity(4);
    for (idx, col_kind) in PipelineCol::ALL.into_iter().enumerate() {
        let items = &cols[idx];
        let over_limit = col_kind == PipelineCol::Validierung && items.len() > 3;
        let dot_color = match col_kind {
            PipelineCol::Funke => Color::WHITE.alpha(0.45),
            PipelineCol::Auswahl => strom(),
            PipelineCol::Validierung => if over_limit { bernstein() } else { minze() },
            PipelineCol::Entschieden => silber(),
        };
        let is_drop = state.ideas.pipeline_drop == Some(col_kind);

        let mut col_el = col()
            .key(format!("pipeline-col-{}", col_kind.stage_str()))
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .min_h(360.0)
            .padding(8.0)
            .gap(8.0)
            .radius(18.0)
            .fill(if is_drop { strom().alpha(0.14) } else { hex("#080a18").alpha(0.32) })
            .border(
                if is_drop { 1.5 } else { 1.0 },
                if is_drop { strom().alpha(0.6) } else { Color::WHITE.alpha(0.05) },
            )
            .child(
                row()
                    .w_full()
                    .px(6.0)
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .child(bead(dot_color, 8.0))
                    .child(label(col_kind.label(), META_STRONG, text_1()))
                    .child(label(
                        items.len().to_string(),
                        META,
                        if over_limit { bernstein() } else { text_3() },
                    )),
            );

        for item in items {
            col_el = col_el.child(pipeline_card(state, item, col_kind, idx));
        }

        col_el = col_el
            .on_payload_hover(move |s: &mut State, hover, _| {
                if hover.phase() == rune::PayloadHoverPhase::Leave {
                    if s.ideas.pipeline_drop == Some(col_kind) {
                        s.ideas.pipeline_drop = None;
                    }
                } else {
                    s.ideas.pipeline_drop = Some(col_kind);
                }
            })
            .on_payload_drop_as(move |s: &mut State, num: &u32, _, tx| {
                s.ideas.pipeline_drop = None;
                s.pipeline_move(*num, col_kind, tx);
            });

        col_els.push(col_el);
    }

    let board = if content_w < 840.0 {
        let mut iter = col_els.into_iter();
        let c0 = iter.next().unwrap();
        let c1 = iter.next().unwrap();
        let c2 = iter.next().unwrap();
        let c3 = iter.next().unwrap();
        col()
            .key("pipeline-board")
            .w_full()
            .gap(10.0)
            .child(row().w_full().gap(10.0).items_start().child(c0).child(c1))
            .child(row().w_full().gap(10.0).items_start().child(c2).child(c3))
    } else {
        row()
            .key("pipeline-board")
            .w_full()
            .gap(10.0)
            .items_start()
            .children(col_els)
    };

    page = page.child(board).child(
        row()
            .w_full()
            .gap(16.0)
            .flex_wrap()
            .child(shortcut("↑ ↓ ← →", "Auswählen"))
            .child(shortcut("Umschalt ← →", "Verschieben"))
            .child(shortcut("↵", "Öffnen")),
    );
    page
}

fn pipeline_card(state: &State, item: &IdeaListItem, col_kind: PipelineCol, col_idx: usize) -> El {
    let data = state.model.data.as_ref();
    let owner = item
        .owner
        .as_deref()
        .and_then(|h| data.and_then(|d| d.actor(None, Some(h))));
    let selected = state.ideas.pipeline_selected == Some(item.num);
    let num = item.num;
    let prev = (col_idx > 0).then(|| PipelineCol::ALL[col_idx - 1]);
    let next = (col_idx + 1 < PipelineCol::ALL.len()).then(|| PipelineCol::ALL[col_idx + 1]);

    let mut head = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(label(format!("I-{num}"), MONO, text_3()));
    if col_kind == PipelineCol::Entschieden {
        head = head.child(super::lists::capsule(stage_label(&item.stage), stage_tone_color(&item.stage)));
    }
    head = head
        .child(el().grow(1.0))
        .child(label(format!("▲ {}", item.votes), MONO, text_3()));

    let mut foot = row().w_full().gap(6.0).center_y();
    if item.evidence.einsatz > 0 {
        foot = foot.child(label(format!("{} Einsatz", item.evidence.einsatz), META_STRONG, minze()));
    }
    if item.running_experiments > 0 {
        foot = foot.child(label(
            format!("{} Exp.", item.running_experiments),
            META,
            if item.overdue_experiments > 0 { hex("#ffb7a3") } else { strom() },
        ));
    }
    foot = foot.child(el().grow(1.0));
    if let Some(p) = prev {
        foot = foot.child(
            el().key(format!("pipe-prev-{num}"))
                .role("button")
                .label(format!("Nach {}", p.label()))
                .help(format!("Nach {}", p.label()))
                .focusable(true)
                .press_on_return()
                .px(6.0)
                .h(22.0)
                .center()
                .radius(999.0)
                .hover_fill(fill_2())
                .on_press_tx(move |s: &mut State, tx| s.pipeline_move(num, p, tx))
                .child(label("←", META, text_2())),
        );
    }
    if let Some(n) = next {
        foot = foot.child(
            el().key(format!("pipe-next-{num}"))
                .role("button")
                .label(format!("Nach {}", n.label()))
                .help(format!("Nach {}", n.label()))
                .focusable(true)
                .press_on_return()
                .px(6.0)
                .h(22.0)
                .center()
                .radius(999.0)
                .hover_fill(fill_2())
                .on_press_tx(move |s: &mut State, tx| s.pipeline_move(num, n, tx))
                .child(label("→", META, text_2())),
        );
    }
    if owner.is_some() {
        foot = foot.child(avatar(owner, 20.0));
    }

    let mut card = tile(
        col()
            .key(format!("pipeline-card-{num}"))
            .role("button")
            .label(&item.title)
            .a11y_selected(selected)
            .focusable(true)
            .press_on_return()
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .radius(14.0),
    )
    .hover_border(line_strong())
    .press_scale(0.98)
    .drag_payload(num)
    .on_press_tx(move |s: &mut State, tx| {
        s.ideas.pipeline_selected = Some(num);
        s.open_idea(num, tx);
    })
    .child(head)
    .child(label(&item.title, META_STRONG, text_1()).wrap());

    if let Some(risk) = item
        .riskiest_assumption
        .as_ref()
        .filter(|_| col_kind != PipelineCol::Entschieden)
    {
        card = card.child(label(&risk.statement, META, text_3()).truncate());
    }
    card = card.child(foot);
    if selected {
        card = lit(card).border(1.0, strom().alpha(0.65));
    } else if item.overdue_experiments > 0 {
        card = card.border(1.0, glut().alpha(0.45));
    }
    card
}

// ============================================================================
// 3. MatrixView + reusable native ScatterMatrix
// ============================================================================

#[derive(Clone, Debug)]
pub struct MatrixPoint {
    pub id: String,
    pub badge: Option<String>,
    pub label: String,
    pub sublabel: String,
    pub x: f32,
    pub y: f32,
    pub color: Color,
    pub fill: Color,
    pub strong: bool,
    pub selected: bool,
}

#[derive(Clone, Copy)]
pub struct MatrixSpec {
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
    pub x_label: &'static str,
    pub x_low: &'static str,
    pub x_high: &'static str,
    pub y_label: &'static str,
    pub y_low: &'static str,
    pub y_high: &'static str,
    pub top_left: &'static str,
    pub top_right: &'static str,
    pub bottom_left: &'static str,
    pub bottom_right: &'static str,
    pub highlight_top_right: bool,
    pub height: f32,
}

fn layout_points(raw: &[(String, f32, f32)], min_dx: f32, min_dy: f32) -> Vec<(String, f32, f32)> {
    let mut placed: Vec<(String, f32, f32)> = raw.to_vec();
    for _ in 0..18 {
        let mut moved = false;
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                let dx = placed[j].1 - placed[i].1;
                let dy = placed[j].2 - placed[i].2;
                if dx.abs() < min_dx && dy.abs() < min_dy {
                    let push_y = (min_dy - dy.abs()) / 2.0 + 0.6;
                    let dir_y = if dy >= 0.0 { 1.0 } else { -1.0 };
                    placed[i].2 = (placed[i].2 - dir_y * push_y).clamp(12.0, 88.0);
                    placed[j].2 = (placed[j].2 + dir_y * push_y).clamp(12.0, 88.0);
                    if dx.abs() < 2.0 {
                        placed[i].1 = (placed[i].1 - 1.5).clamp(11.0, 89.0);
                        placed[j].1 = (placed[j].1 + 1.5).clamp(11.0, 89.0);
                    }
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
    placed
}

pub fn scatter_matrix(
    key: &str,
    points: &[MatrixPoint],
    spec: MatrixSpec,
    plot_w: f32,
    on_select: impl Fn(&mut State, &str, &mut Tx) + Clone + 'static,
    on_move: Option<impl Fn(&mut State, &str, i32, i32, &mut Tx) + Clone + 'static>,
    on_hover: Option<impl Fn(&mut State, Option<String>) + Clone + 'static>,
) -> El {
    let to_pct_x = |v: f32| {
        if (spec.max_x - spec.min_x).abs() < f32::EPSILON {
            50.0
        } else {
            14.0 + ((v - spec.min_x) / (spec.max_x - spec.min_x)) * 72.0
        }
    };
    let to_pct_y = |v: f32| {
        if (spec.max_y - spec.min_y).abs() < f32::EPSILON {
            50.0
        } else {
            86.0 - ((v - spec.min_y) / (spec.max_y - spec.min_y)) * 72.0
        }
    };

    let raw: Vec<(String, f32, f32)> = points
        .iter()
        .map(|p| (p.id.clone(), to_pct_x(p.x), to_pct_y(p.y)))
        .collect();
    let placed = layout_points(
        &raw,
        if plot_w < 540.0 { 28.0 } else { 18.0 },
        if spec.height < 320.0 { 14.0 } else { 9.5 },
    );

    let plot_h = spec.height;
    let mut canvas = tile(
        el().key(key)
            .w(plot_w)
            .h(plot_h)
            .radius(20.0)
            .clip_rounded(20.0),
    );

    // Quadrant radial highlight
    if spec.highlight_top_right {
        canvas = canvas.child(
            el().absolute(plot_w * 0.5, 0.0)
                .size(plot_w * 0.5, plot_h * 0.5)
                .radial_gradient(
                    [1.0, 0.0],
                    [plot_w * 0.6, plot_h * 0.6],
                    [(0.0, glut().alpha(0.16)), (1.0, Color::TRANSPARENT)],
                ),
        );
    } else {
        canvas = canvas.child(
            el().absolute(0.0, 0.0)
                .size(plot_w * 0.5, plot_h * 0.5)
                .radial_gradient(
                    [0.0, 0.0],
                    [plot_w * 0.6, plot_h * 0.6],
                    [(0.0, minze().alpha(0.13)), (1.0, Color::TRANSPARENT)],
                ),
        );
    }

    // Crosshairs + subtle 5x5 grid lines
    canvas = canvas
        .child(el().absolute(0.0, plot_h * 0.5).size(plot_w, 1.0).fill(line_strong()))
        .child(el().absolute(plot_w * 0.5, 0.0).size(1.0, plot_h).fill(line_strong()));
    if spec.max_x - spec.min_x >= 4.0 {
        for pct in [0.25f32, 0.75] {
            canvas = canvas
                .child(el().absolute(plot_w * pct, 0.0).size(1.0, plot_h).fill(line()))
                .child(el().absolute(0.0, plot_h * pct).size(plot_w, 1.0).fill(line()));
        }
    }

    // Quadrant labels
    canvas = canvas
        .child(el().absolute(12.0, 10.0).child(label(spec.top_left, EYEBROW, text_3())))
        .child(el().pin(None, Some(10.0), Some(12.0), None).child(label(spec.top_right, EYEBROW, text_3())))
        .child(el().pin(Some(12.0), None, None, Some(10.0)).child(label(spec.bottom_left, EYEBROW, text_3())))
        .child(el().pin(None, None, Some(12.0), Some(10.0)).child(label(spec.bottom_right, EYEBROW, text_3())));

    let pill_w: f32 = if plot_w < 540.0 { 118.0 } else { 154.0 };
    let pill_h: f32 = 28.0;

    for (point, (_, pct_x, pct_y)) in points.iter().zip(placed.iter()) {
        let cx_px = (pct_x / 100.0) * plot_w;
        let cy_px = (pct_y / 100.0) * plot_h;
        let left = (cx_px - pill_w * 0.5).clamp(8.0, (plot_w - pill_w - 8.0).max(8.0));
        let top = (cy_px - pill_h * 0.5).clamp(28.0, (plot_h - pill_h - 28.0).max(28.0));

        let pid = point.id.clone();
        let pid_hover = point.id.clone();
        let select_cb = on_select.clone();
        let move_cb = on_move.clone();
        let hover_cb = on_hover.clone();

        let mut pill = row()
            .key(format!("{key}-pt-{}", point.id))
            .role("button")
            .label(format!("{} — {}", point.label, point.sublabel))
            .help(format!("{} — {}", point.label, point.sublabel))
            .a11y_selected(point.selected)
            .focusable(true)
            .press_on_return()
            .absolute(left, top)
            .w(pill_w)
            .h(pill_h)
            .px(9.0)
            .gap(5.0)
            .center_y()
            .radius(999.0)
            .fill(point.fill)
            .border(
                if point.selected || point.strong { 2.0 } else { 1.4 },
                if point.selected { text_1() } else { point.color },
            )
            .focus_ring(2.0, 2.0, strom().alpha(0.85))
            .children(point.badge.as_deref().map(|b| label(b, MONO, point.color)))
            .child(label(&point.label, META_STRONG, text_1()).grow(1.0).min_w(0.0).truncate());

        if let Some(hcb) = hover_cb {
            pill = pill.on_hover_change(move |s: &mut State, entered, _| {
                hcb(s, entered.then(|| pid_hover.clone()));
            });
        }

        if let Some(mcb) = move_cb {
            let start_cx = cx_px;
            let start_cy = cy_px;
            pill = pill.on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                if drag.phase == Phase::Up {
                    let dist = drag.dx.hypot(drag.dy);
                    if dist >= 10.0 {
                        let rx = ((start_cx + drag.dx) / plot_w).clamp(0.0, 1.0);
                        let ry = ((start_cy + drag.dy) / plot_h).clamp(0.0, 1.0);
                        let norm_x = ((rx - 0.14) / 0.72).clamp(0.0, 1.0);
                        let norm_y = ((0.86 - ry) / 0.72).clamp(0.0, 1.0);
                        let nx = (spec.min_x + norm_x * (spec.max_x - spec.min_x)).round() as i32;
                        let ny = (spec.min_y + norm_y * (spec.max_y - spec.min_y)).round() as i32;
                        mcb(s, &pid, nx, ny, tx);
                    } else {
                        select_cb(s, &pid, tx);
                    }
                }
            });
        } else {
            pill = pill.on_press_tx(move |s: &mut State, tx| select_cb(s, &pid, tx));
        }

        canvas = canvas.child(pill);
    }

    let y_rail = col()
        .w(32.0)
        .h(plot_h)
        .py(12.0)
        .items_center()
        .justify_between()
        .child(label(spec.y_high, MONO, text_3()))
        .child(label(spec.y_label, EYEBROW, text_3()))
        .child(label(spec.y_low, MONO, text_3()));

    let x_rail = row()
        .w(plot_w)
        .pl(38.0)
        .justify_between()
        .center_y()
        .child(label(spec.x_low, EYEBROW, text_3()))
        .child(label(spec.x_label, EYEBROW, text_3()))
        .child(label(spec.x_high, EYEBROW, text_3()));

    col()
        .w_full()
        .gap(8.0)
        .child(row().gap(6.0).items_stretch().child(y_rail).child(canvas))
        .child(x_rail)
}

fn matrix_view(state: &State, content_w: f32) -> El {
    let active = state.ideas.active_ideas();
    if active.is_empty() {
        return col()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(empty(
                "Hier landen bewertete Ideen nach Wert, Aufwand und Sicherheit.",
                "matrix-empty",
            ))
            .child(primary(state, "matrix-first", "Erste Idee festhalten", 184.0, |s, tx| {
                s.open_quick_idea(tx);
            }));
    }

    let rated = state.ideas.matrix_rated();
    let unrated = state.ideas.matrix_unrated();
    let plot_w = (content_w - 44.0).clamp(440.0, 960.0);

    let points: Vec<MatrixPoint> = rated
        .iter()
        .map(|item| {
            let (color, fill) = match item.avg_sicherheit {
                Some(s) if s >= 4.0 => (minze(), hex("#0d2824").alpha(0.92)),
                Some(s) if s >= 3.0 => (strom(), hex("#101c38").alpha(0.92)),
                Some(_) => (bernstein(), hex("#292011").alpha(0.92)),
                None => (line_strong(), hex("#15192b").alpha(0.92)),
            };
            MatrixPoint {
                id: item.num.to_string(),
                badge: Some(format!("I-{}", item.num)),
                label: item.title.clone(),
                sublabel: format!(
                    "Wert {:.1} · Aufwand {:.1} · Sicherheit {} · {} Einsatz-Belege",
                    item.avg_wert.unwrap_or(0.0),
                    item.avg_aufwand.unwrap_or(0.0),
                    item.avg_sicherheit.map_or("–".into(), |s| format!("{s:.1}")),
                    item.evidence.einsatz,
                ),
                x: item.avg_aufwand.unwrap_or(3.0),
                y: item.avg_wert.unwrap_or(3.0),
                color,
                fill,
                strong: item.evidence.einsatz > 0,
                selected: state.ideas.matrix_selected == Some(item.num)
                    || state.ideas.matrix_hovered == Some(item.num),
            }
        })
        .collect();

    let checked = state.ideas.matrix_include_decided;
    let top = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .flex_wrap()
        .child(
            label(
                "Ziehe eine Idee auf das Feld (oder nutze Pfeiltasten + Umschalt), um Wert & Aufwand zu setzen. Klick oder Enter öffnet die Idee.",
                META,
                text_2(),
            )
            .wrap()
            .grow(1.0)
            .min_w(260.0),
        )
        .child(
            row()
                .key("matrix-include-decided")
                .role("button")
                .label("Entschiedene einblenden")
                .focusable(true)
                .press_on_return()
                .gap(8.0)
                .center_y()
                .px(10.0)
                .h(32.0)
                .radius(999.0)
                .fill(fill_1())
                .border(1.0, line())
                .on_press_tx(|s: &mut State, _| {
                    s.ideas.matrix_include_decided = !s.ideas.matrix_include_decided;
                })
                .child(
                    el().size(15.0, 15.0)
                        .radius(4.0)
                        .center()
                        .fill(if checked { strom().alpha(0.35) } else { fill_1() })
                        .border(1.2, if checked { strom() } else { line_strong() })
                        .children(checked.then(|| icon(&icons::CHECK, 10.0, text_1()))),
                )
                .child(label("Entschiedene einblenden", META, text_2())),
        );

    let matrix = scatter_matrix(
        "ideas-matrix",
        &points,
        MatrixSpec {
            min_x: 1.0,
            max_x: 5.0,
            min_y: 1.0,
            max_y: 5.0,
            x_label: "AUFWAND",
            x_low: "1 · Klein",
            x_high: "5 · Groß",
            y_label: "WERT",
            y_low: "1",
            y_high: "5",
            top_left: "Hoher Wert · geringer Aufwand",
            top_right: "Große Wetten",
            bottom_left: "Kleine Extras",
            bottom_right: "Lieber lassen",
            highlight_top_right: false,
            height: 430.0,
        },
        plot_w,
        |s, id, tx| {
            if let Ok(num) = id.parse::<u32>() {
                s.ideas.matrix_selected = Some(num);
                s.open_idea(num, tx);
            }
        },
        Some(|s: &mut State, id: &str, aufwand: i32, wert: i32, tx: &mut Tx| {
            let Ok(num) = id.parse::<u32>() else { return };
            let sicherheit = s
                .ideas
                .active_ideas()
                .iter()
                .find(|i| i.num == num)
                .map(|i| {
                    i.my_rating
                        .as_ref()
                        .map(|r| r.sicherheit)
                        .unwrap_or_else(|| i.avg_sicherheit.unwrap_or(3.0).round() as u8)
                })
                .unwrap_or(3);
            s.submit_idea(
                "idea.rate",
                serde_json::json!({ "id": num, "wert": wert, "aufwand": aufwand, "sicherheit": sicherheit }),
                Some(format!("I-{num} bewertet: Wert {wert}, Aufwand {aufwand}")),
                false,
                IdeaAction::Generic,
                tx,
            );
        }),
        Some(|s: &mut State, hovered: Option<String>| {
            s.ideas.matrix_hovered = hovered.and_then(|id| id.parse().ok());
        }),
    );

    let legend = row()
        .w_full()
        .pl(38.0)
        .gap(16.0)
        .flex_wrap()
        .child(row().gap(6.0).center_y().child(bead(minze(), 8.0)).child(label("Sicherheit hoch (4–5)", META, text_3())))
        .child(row().gap(6.0).center_y().child(bead(strom(), 8.0)).child(label("Sicherheit mittel (3)", META, text_3())))
        .child(row().gap(6.0).center_y().child(bead(bernstein(), 8.0)).child(label("Sicherheit niedrig (1–2)", META, text_3())))
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(el().size(9.0, 9.0).radius(999.0).fill(fill_2()).border(1.5, text_1()))
                .child(label("Mit Einsatz-Beleg", META, text_3())),
        );

    let focused_num = state.ideas.matrix_hovered.or(state.ideas.matrix_selected);
    let inspector = focused_num
        .and_then(|num| rated.iter().find(|i| i.num == num).copied())
        .map(|item| {
            let num = item.num;
            tile(
                row()
                    .key("matrix-inspector")
                    .w_full()
                    .padding(12.0)
                    .gap(12.0)
                    .center_y()
                    .radius(14.0),
            )
            .child(label(format!("I-{num}"), MONO, strom()))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(label(&item.title, STRONG, text_1()).truncate())
                    .child(label(
                        format!(
                            "Wert {:.1} · Aufwand {:.1} · Sicherheit {} · {} Einsatz-Belege",
                            item.avg_wert.unwrap_or(0.0),
                            item.avg_aufwand.unwrap_or(0.0),
                            item.avg_sicherheit.map_or("–".into(), |s| format!("{s:.1}")),
                            item.evidence.einsatz,
                        ),
                        META,
                        text_2(),
                    )),
            )
            .child(ghost("matrix-open-selected", "Öffnen", None, move |s, tx| {
                s.open_idea(num, tx);
            }))
        });

    let mut page = col()
        .key("matrix-view")
        .w_full()
        .gap(16.0)
        .child(top)
        .child(matrix)
        .child(legend)
        .children(inspector)
        .child(
            row()
                .w_full()
                .pl(38.0)
                .gap(16.0)
                .flex_wrap()
                .child(shortcut("← → ↑ ↓", "Punkt wählen"))
                .child(shortcut("Umschalt ← → ↑ ↓", "Aufwand / Wert ändern"))
                .child(shortcut("↵", "Öffnen")),
        );

    if !unrated.is_empty() {
        let mut pills = row().w_full().gap(8.0).flex_wrap();
        for item in &unrated {
            let num = item.num;
            pills = pills.child(
                row()
                    .key(format!("matrix-unrated-{num}"))
                    .h(34.0)
                    .pl(12.0)
                    .pr(6.0)
                    .gap(8.0)
                    .center_y()
                    .radius(999.0)
                    .fill(fill_1())
                    .border(1.0, line())
                    .child(
                        row()
                            .role("button")
                            .label(&item.title)
                            .focusable(true)
                            .press_on_return()
                            .gap(6.0)
                            .center_y()
                            .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx))
                            .child(label(format!("I-{num}"), MONO, text_3()))
                            .child(label(&item.title, META, text_1()).max_w(190.0).truncate()),
                    )
                    .child(super::lists::capsule(stage_label(&item.stage), stage_tone_color(&item.stage)))
                    .child(ghost(&format!("matrix-place-{num}"), "Platzieren", None, move |s, tx| {
                        s.submit_idea(
                            "idea.rate",
                            serde_json::json!({ "id": num, "wert": 3, "aufwand": 3, "sicherheit": 2 }),
                            Some(format!("I-{num} auf die Matrix gelegt")),
                            false,
                            IdeaAction::Generic,
                            tx,
                        );
                    }).h(24.0).px(9.0)),
            );
        }
        page = page.child(
            tile(col().w_full().padding(14.0).gap(10.0).radius(18.0))
                .child(label(format!("Noch nicht bewertet ({})", unrated.len()), META_STRONG, text_1()))
                .child(pills),
        );
    }
    page
}

// ============================================================================
// 4. ExperimentsView
// ============================================================================

fn experiments_view(state: &State, experiments: &[ExperimentItem]) -> El {
    if experiments.is_empty() {
        return col()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(empty(
                "Hier laufen alle Tests über alle Ideen hinweg. Öffne eine Idee und starte ein Experiment aus einer Vorlage.",
                "experiments-empty",
            ))
            .child(primary(state, "experiments-go-wand", "Idee auswählen", 156.0, |s, tx| {
                s.set_idea_tab(IdeaTab::Wand, tx);
            }));
    }

    let running: Vec<&ExperimentItem> = experiments.iter().filter(|e| e.state == "laeuft").collect();
    let drafts: Vec<&ExperimentItem> = experiments.iter().filter(|e| e.state == "entwurf").collect();
    let finished: Vec<&ExperimentItem> = experiments.iter().filter(|e| e.state == "beendet").collect();

    let mut running_sec = col()
        .w_full()
        .gap(10.0)
        .child(label(format!("LÄUFT GERADE ({})", running.len()), EYEBROW, text_3()));
    if running.is_empty() {
        running_sec = running_sec.child(
            tile(el().w_full().padding(16.0).radius(14.0)).child(
                label(
                    "Aktuell läuft kein Experiment. Öffne eine Idee in Auswahl oder Validierung, um einen Test zu starten.",
                    META,
                    text_2(),
                )
                .wrap(),
            ),
        );
    } else {
        for exp in running {
            running_sec = running_sec.child(running_experiment_card(state, exp));
        }
    }

    let mut page = col().key("experiments-view").w_full().gap(22.0).child(running_sec);

    if !drafts.is_empty() {
        let mut draft_sec = col()
            .w_full()
            .gap(10.0)
            .child(label(format!("ENTWÜRFE ({})", drafts.len()), EYEBROW, text_3()));
        for exp in drafts {
            let exp_id = exp.id.clone();
            let exp_title = exp.title.clone();
            let exp_slug = exp.playbook_slug.clone();
            let idea_num = exp.idea_num;
            draft_sec = draft_sec.child(
                tile(col().w_full().padding(14.0).gap(8.0).radius(16.0))
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                row()
                                    .role("button")
                                    .label(&exp.idea_title)
                                    .focusable(true)
                                    .press_on_return()
                                    .gap(6.0)
                                    .on_press_tx(move |s: &mut State, tx| s.open_idea(idea_num, tx))
                                    .child(label(format!("I-{idea_num}"), MONO, strom()))
                                    .child(label(&exp.idea_title, META_STRONG, strom()).truncate()),
                            )
                            .child(super::lists::capsule(&exp.title, text_2()))
                            .child(el().grow(1.0))
                            .child(ghost(&format!("exp-start-draft-{exp_id}"), "Starten", None, move |s, tx| {
                                let proto_warn = s
                                    .ideas
                                    .current_detail()
                                    .filter(|b| b.detail.num == idea_num)
                                    .map(|b| b.detail.prototype_warning);
                                s.start_draft_experiment(
                                    exp_id.clone(),
                                    exp_title.clone(),
                                    exp_slug.as_deref(),
                                    proto_warn,
                                    tx,
                                );
                            })),
                    )
                    .child(label(clean_math(&exp.hypothesis), BODY, text_1()).wrap()),
            );
        }
        page = page.child(draft_sec);
    }

    if !finished.is_empty() {
        let mut fin_sec = col()
            .w_full()
            .gap(10.0)
            .child(label(format!("KÜRZLICH BEENDET ({})", finished.len()), EYEBROW, text_3()));
        for exp in finished {
            let idea_num = exp.idea_num;
            let outcome_color = match exp.outcome.as_deref() {
                Some("bestanden") => minze(),
                Some("durchgefallen") => glut(),
                _ => bernstein(),
            };
            let mut card = tile(col().w_full().padding(16.0).gap(8.0).radius(16.0)).child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        row()
                            .role("button")
                            .label(&exp.idea_title)
                            .focusable(true)
                            .press_on_return()
                            .gap(6.0)
                            .on_press_tx(move |s: &mut State, tx| s.open_idea(idea_num, tx))
                            .child(label(format!("I-{idea_num}"), MONO, strom()))
                            .child(label(&exp.idea_title, META_STRONG, strom()).truncate()),
                    )
                    .child(label(format!("· {}", exp.title), META, text_3()))
                    .child(el().grow(1.0))
                    .children(exp.outcome.as_deref().map(|o| {
                        super::lists::capsule(outcome_label(o), outcome_color)
                    })),
            );
            if let Some(res) = &exp.result {
                card = card.child(label(format!("Ergebnis: {res}"), STRONG, text_1()).wrap());
            }
            if let Some(learn) = &exp.learning {
                card = card.child(label(learn, META, text_2()).wrap());
            }
            if let Some(at) = &exp.concluded_at {
                card = card.child(label(format!("Beendet am {}", format_short_date(at)), META, text_3()));
            }
            fin_sec = fin_sec.child(card);
        }
        page = page.child(fin_sec);
    }

    page
}

fn running_experiment_card(state: &State, exp: &ExperimentItem) -> El {
    let data = state.model.data.as_ref();
    let owner = exp
        .owner
        .as_deref()
        .and_then(|h| data.and_then(|d| d.actor(None, Some(h))));
    let idea_num = exp.idea_num;
    let exp_id = exp.id.clone();
    let exp_title = exp.title.clone();
    let exp_hyp = exp.hypothesis.clone();
    let exp_thr = exp.threshold.clone();
    let exp_init = exp.initial_threshold.clone();

    let days_chip = exp.days_left.map(|days| {
        let (caption, color) = if exp.is_overdue {
            let abs = days.abs();
            let word = if abs == 1 { "Tag" } else { "Tage" };
            (format!("{abs} {word} überfällig"), glut())
        } else if days == 0 {
            ("Heute fällig".into(), bernstein())
        } else {
            let word = if days == 1 { "Tag" } else { "Tage" };
            (format!("noch {days} {word}"), if days <= 2 { bernstein() } else { text_2() })
        };
        super::lists::capsule(&caption, color)
    });

    let pct = if exp.tasks_total > 0 {
        (exp.tasks_done as f32 / exp.tasks_total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut threshold_line = row()
        .gap(6.0)
        .flex_wrap()
        .child(label("Schwelle:", META, text_3()))
        .child(label(clean_math(&exp.threshold), META, text_1()));
    if let Some(init) = exp.initial_threshold.as_deref().filter(|i| *i != exp.threshold) {
        threshold_line = threshold_line.child(label(format!("(angepasst, Start: {})", clean_math(init)), META, bernstein()));
    }

    let mut card = tile(
        col()
            .key(format!("exp-card-{}", exp.id))
            .w_full()
            .padding(16.0)
            .gap(10.0)
            .radius(18.0),
    )
    .child(
        row()
            .w_full()
            .gap(12.0)
            .items_start()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(6.0)
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .flex_wrap()
                            .child(
                                row()
                                    .role("button")
                                    .label(&exp.idea_title)
                                    .focusable(true)
                                    .press_on_return()
                                    .gap(6.0)
                                    .on_press_tx(move |s: &mut State, tx| s.open_idea(idea_num, tx))
                                    .child(label(format!("I-{idea_num}"), MONO, strom()))
                                    .child(label(&exp.idea_title, META_STRONG, strom()).truncate()),
                            )
                            .children(exp.playbook_slug.as_ref().map(|_| super::lists::capsule(&exp.title, text_2()))),
                    )
                    .child(label(clean_math(&exp.hypothesis), TITLE, text_1()).wrap()),
            )
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .children(days_chip)
                    .child(ghost(&format!("exp-conclude-{}", exp.id), "Auswerten", None, move |s, tx| {
                        s.open_conclude_experiment(
                            exp_id.clone(),
                            exp_title.clone(),
                            exp_hyp.clone(),
                            exp_thr.clone(),
                            exp_init.clone(),
                            tx,
                        );
                    })),
            ),
    )
    .child(
        col()
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(4.0)
            .radius(12.0)
            .fill(fill_1())
            .child(
                row()
                    .gap(6.0)
                    .flex_wrap()
                    .child(label("Messgröße:", META, text_3()))
                    .child(label(&exp.metric, META, text_1())),
            )
            .child(threshold_line),
    )
    .child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(
                row()
                    .grow(1.0)
                    .min_w(140.0)
                    .gap(10.0)
                    .center_y()
                    .child(
                        el().grow(1.0)
                            .h(6.0)
                            .radius(999.0)
                            .fill(fill_2())
                            .clip_rounded(999.0)
                            .child(el().w(pct * 220.0).h(6.0).radius(999.0).fill(strom())),
                    )
                    .child(label(
                        format!("{}/{} Aufgaben", exp.tasks_done, exp.tasks_total),
                        MONO,
                        text_3(),
                    )),
            )
            .children(exp.due_on.as_deref().map(|d| label(format!("bis {}", format_short_date(d)), META, text_3())))
            .children(owner.map(|a| {
                row()
                    .gap(6.0)
                    .center_y()
                    .child(avatar(Some(a), 20.0))
                    .child(label(a.display(), META, text_2()))
            })),
    );
    if exp.is_overdue {
        card = card.border(1.0, glut().alpha(0.45));
    }
    card
}

// ============================================================================
// 5. ArchiveView
// ============================================================================

fn archive_view(state: &State, content_w: f32) -> El {
    let all = state.ideas.all_ideas();
    if all.is_empty() {
        return col()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(empty(
                "Hier entsteht das Gedächtnis aller Ideen – inklusive Begründung, warum etwas geparkt oder verworfen wurde.",
                "archive-empty",
            ))
            .child(primary(state, "archive-first", "Erste Idee festhalten", 184.0, |s, tx| {
                s.open_quick_idea(tx);
            }));
    }

    let me_handle = state.model.data.as_ref().map_or("", |d| d.me.handle.as_str());
    let rows = state.ideas.archive_rows(me_handle);

    let mut filters = row().gap(6.0).flex_wrap();
    for f in ArchiveFilter::ALL {
        filters = filters.child(chip_btn(
            &format!("arch-filter-{f:?}"),
            f.label(),
            state.ideas.archive_filter == f,
            move |s, _| s.ideas.archive_filter = f,
        ));
    }

    let top = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .flex_wrap()
        .child(filters)
        .child(el().grow(1.0))
        .child(
            input(
                &state.ideas.archive_query,
                "archive-search",
                "Suchen",
                "Suchen (Titel, Grund, Erkenntnis) …",
            )
            .w(if content_w < 680.0 { 240.0 } else { 300.0 })
            .h(36.0)
            .on_edit(|s: &mut State| &mut s.ideas.archive_query),
        );

    let page = col().key("archive-view").w_full().gap(14.0).child(top);
    if rows.is_empty() {
        return page.child(empty("Keine Ideen passen zu diesem Filter.", "archive-no-match"));
    }

    let sort_hdr = |key: &str, caption: &str, col_sort: ArchiveSort, width: f32| {
        let arrow = if state.ideas.archive_sort == col_sort {
            if state.ideas.archive_asc { " ↑" } else { " ↓" }
        } else {
            ""
        };
        let mut cell = row()
            .key(key)
            .role("button")
            .label(caption)
            .focusable(true)
            .press_on_return()
            .h(32.0)
            .px(6.0)
            .center_y()
            .radius(8.0)
            .hover_fill(fill_1())
            .on_press_tx(move |s: &mut State, _| {
                if s.ideas.archive_sort == col_sort {
                    s.ideas.archive_asc = !s.ideas.archive_asc;
                } else {
                    s.ideas.archive_sort = col_sort;
                    s.ideas.archive_asc = false;
                }
            })
            .child(label(format!("{caption}{arrow}"), EYEBROW, text_3()));
        if width > 0.0 {
            cell = cell.w(width);
        } else {
            cell = cell.grow(1.0).min_w(220.0);
        }
        cell
    };

    let mut table = tile(
        col()
            .key("archive-table")
            .w_full()
            .padding(8.0)
            .gap(2.0)
            .radius(18.0),
    )
    .child(
        row()
            .w_full()
            .px(8.0)
            .pb(6.0)
            .gap(6.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], line())
            .child(sort_hdr("arch-sort-num", "ID", ArchiveSort::Num, 46.0))
            .child(el().w(0.0).grow(1.0).min_w(140.0).px(6.0).child(label("Idee & Entscheidungsnotiz", EYEBROW, text_3())))
            .child(sort_hdr("arch-sort-stage", "Phase", ArchiveSort::Stage, 96.0))
            .child(el().w(86.0).px(4.0).child(label("Belege", EYEBROW, text_3())))
            .child(sort_hdr("arch-sort-wert", "W / A / S", ArchiveSort::Wert, 94.0))
            .child(sort_hdr("arch-sort-votes", "Stimmen", ArchiveSort::Votes, 66.0))
            .child(sort_hdr("arch-sort-upd", "Stand", ArchiveSort::UpdatedAt, 94.0)),
    );

    let data = state.model.data.as_ref();
    for item in rows {
        let num = item.num;
        let owner = item
            .owner
            .as_deref()
            .and_then(|h| data.and_then(|d| d.actor(None, Some(h))));
        let mut title_col = col()
            .w(0.0)
            .grow(1.0)
            .min_w(140.0)
            .px(6.0)
            .gap(3.0)
            .child(label(&item.title, META_STRONG, text_1()).wrap());
        if let Some(reason) = &item.decision_reason {
            let note = match &item.decision_learning {
                Some(l) if !l.is_empty() => format!("{} · {l}", decision_reason_label(reason)),
                _ => decision_reason_label(reason).into(),
            };
            title_col = title_col.child(label(note, META, text_2()).wrap());
        }
        if let Some(trigger) = &item.revisit_trigger {
            let date_suffix = item
                .revisit_on
                .as_deref()
                .map(|d| format!(" ({})", format_short_date(d)))
                .unwrap_or_default();
            title_col = title_col.child(
                label(format!("Wieder ansehen: {trigger}{date_suffix}"), META, bernstein()).wrap(),
            );
        }

        let evidence_text = if item.evidence.einsatz > 0 {
            format!("{} Einsatz", item.evidence.einsatz)
        } else if item.evidence.meinung > 0 {
            format!("{} Meinung", item.evidence.meinung)
        } else {
            "0 Einsatz".into()
        };
        let was = match item.avg_wert {
            Some(w) => format!(
                "{w:.1}/{:.1}/{:.1}",
                item.avg_aufwand.unwrap_or(0.0),
                item.avg_sicherheit.unwrap_or(0.0)
            ),
            None => "–".into(),
        };
        let stand = format_short_date(item.decided_at.as_deref().unwrap_or(&item.updated_at));

        table = table.child(
            row()
                .key(format!("archive-row-{num}"))
                .role("button")
                .label(&item.title)
                .focusable(true)
                .press_on_return()
                .w_full()
                .px(8.0)
                .py(10.0)
                .gap(6.0)
                .items_start()
                .radius(12.0)
                .hover_fill(fill_1())
                .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx))
                .child(el().w(46.0).px(6.0).child(label(format!("I-{num}"), MONO, text_3())))
                .child(title_col)
                .child(
                    el().w(96.0)
                        .px(4.0)
                        .child(super::lists::capsule(stage_label(&item.stage), stage_tone_color(&item.stage))),
                )
                .child(
                    el().w(86.0).px(4.0).child(label(
                        evidence_text,
                        META,
                        if item.evidence.einsatz > 0 { minze() } else { text_3() },
                    )),
                )
                .child(el().w(94.0).px(6.0).child(label(was, MONO, text_2())))
                .child(el().w(66.0).px(6.0).child(label(item.votes.to_string(), MONO, text_2())))
                .child(
                    row()
                        .w(94.0)
                        .px(4.0)
                        .gap(6.0)
                        .center_y()
                        .child(label(stand, META, text_3()).truncate())
                        .children(owner.map(|a| avatar(Some(a), 18.0))),
                ),
        );
    }

    page.child(table)
}

// ============================================================================
// 6. PlaybooksView
// ============================================================================

fn playbooks_view(state: &State, playbooks: &[PlaybookItem], content_w: f32) -> El {
    let top = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .flex_wrap()
        .child(
            label(
                "Wiederverwendbare Rezepte für Validierungsexperimente. Jeder Schritt wird beim Start automatisch zu einer echten Aufgabe.",
                META,
                text_2(),
            )
            .wrap()
            .grow(1.0)
            .min_w(260.0),
        )
        .child(primary(state, "playbook-new-btn", "Neue Vorlage", 136.0, |s, tx| {
            s.ideas.playbook_dialog = Some(PlaybookDraft::from_item(None));
            tx.focus("pb-name", true);
        }));

    let page = col().key("playbooks-view").w_full().gap(16.0).child(top);
    if playbooks.is_empty() {
        return page
            .child(empty("Hier liegen eure wiederverwendbaren Validierungs-Vorlagen.", "playbooks-empty"))
            .child(row().w_full().justify_center().child(primary(
                state,
                "playbook-first",
                "Erste Vorlage anlegen",
                184.0,
                |s, tx| {
                    s.ideas.playbook_dialog = Some(PlaybookDraft::from_item(None));
                    tx.focus("pb-name", true);
                },
            )));
    }

    let cols = if content_w >= 820.0 { 2 } else { 1 };
    let mut grid = col().w_full().gap(12.0);
    for chunk in playbooks.chunks(cols) {
        let mut r = row().w_full().gap(12.0).items_stretch();
        for pb in chunk {
            r = r.child(playbook_card(state, pb));
        }
        for _ in chunk.len()..cols {
            r = r.child(el().grow(1.0).w(0.0));
        }
        grid = grid.child(r);
    }
    page.child(grid)
}

fn playbook_card(state: &State, pb: &PlaybookItem) -> El {
    let is_open = state.ideas.playbook_expanded.as_deref() == Some(pb.slug.as_str());
    let slug_toggle = pb.slug.clone();
    let pb_copy = pb.clone();
    let pb_edit = pb.clone();

    let mut card = tile(
        col()
            .key(format!("playbook-card-{}", pb.slug))
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .padding(16.0)
            .gap(10.0)
            .radius(18.0),
    )
    .child(
        row()
            .w_full()
            .gap(10.0)
            .items_start()
            .child(
                col()
                    .w(0.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(5.0)
                    .child(label(&pb.name, TITLE, text_1()).w_full().wrap())
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .flex_wrap()
                            .child(super::lists::capsule(
                                if pb.built_in { "Standard" } else { "Eigen" },
                                if pb.built_in { text_2() } else { minze() },
                            ))
                            .child(label(format!("{} · {}", pb.slug, pb.duration_label), MONO, text_3()).truncate()),
                    ),
            )
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(ghost(&format!("pb-copy-{}", pb.slug), "Kopieren", Some(&icons::COPY), move |s, tx| {
                        s.copy_playbook(&pb_copy, tx);
                    }))
                    .child(ghost(&format!("pb-edit-{}", pb.slug), "Bearbeiten", None, move |s, tx| {
                        s.ideas.playbook_dialog = Some(PlaybookDraft::from_item(Some(&pb_edit)));
                        tx.focus("pb-name", true);
                    })),
            ),
    )
    .child(label(&pb.when_to_use, META, text_2()).wrap())
    .child(
        col()
            .w_full()
            .padding(11.0)
            .gap(4.0)
            .radius(12.0)
            .fill(fill_1())
            .child(label(format!("Hypothese: {}", clean_math(&pb.hypothesis_template)), META, text_1()).wrap())
            .child(label(format!("Schwelle: {}", clean_math(&pb.default_threshold)), META, text_2()).wrap()),
    );

    if let Some(notice) = &pb.notice {
        card = card.child(
            el().w_full()
                .padding(10.0)
                .radius(12.0)
                .fill(bernstein().alpha(0.11))
                .border(1.0, bernstein().alpha(0.32))
                .child(label(notice, META, text_2()).wrap()),
        );
    }

    let toggle_label = if is_open {
        format!("Schritte ausblenden ({})", pb.steps.len())
    } else {
        format!("{} Schritte anzeigen", pb.steps.len())
    };
    let mut steps_box = col().w_full().gap(8.0).child(
        row()
            .key(format!("pb-steps-toggle-{}", pb.slug))
            .role("button")
            .label(&toggle_label)
            .focusable(true)
            .press_on_return()
            .on_press_tx(move |s: &mut State, _| {
                if s.ideas.playbook_expanded.as_deref() == Some(slug_toggle.as_str()) {
                    s.ideas.playbook_expanded = None;
                } else {
                    s.ideas.playbook_expanded = Some(slug_toggle.clone());
                }
            })
            .child(label(toggle_label, META_STRONG, strom())),
    );
    if is_open {
        let mut list = col()
            .w_full()
            .pt(8.0)
            .gap(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], line());
        for step in &pb.steps {
            list = list.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_start()
                    .child(label(format!("+{}T", step.day_offset), MONO, text_3()))
                    .child(label(&step.title, META, text_1()).grow(1.0).min_w(0.0).wrap())
                    .child(label(playbook_assignee_label(&step.default_assignee), META, text_3())),
            );
        }
        steps_box = steps_box.child(list);
    }
    card.child(steps_box)
}

pub mod scenes {
    use super::*;
    use crate::api::ideas::{IdeasBundle, InboxIdea};

    pub fn wand(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
    }

    pub fn pipeline(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.set_idea_tab(IdeaTab::Pipeline, &mut tx);
    }

    pub fn matrix(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.set_idea_tab(IdeaTab::Matrix, &mut tx);
    }

    pub fn experiments(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.set_idea_tab(IdeaTab::Experimente, &mut tx);
    }

    pub fn archive(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.set_idea_tab(IdeaTab::Archiv, &mut tx);
    }

    pub fn playbooks(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.set_idea_tab(IdeaTab::Vorlagen, &mut tx);
    }

    pub fn detail(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.open_idea(1, &mut tx);
    }

    pub fn empty(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.ideas.overview = Some(Ok(IdeasBundle {
            active: Vec::new(),
            all: Vec::new(),
            experiments: Vec::new(),
            playbooks: Vec::new(),
            round: crate::api::ideas::RoundState::Known(None),
        }));
    }

    pub fn error(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.ideas.overview = Some(Err(crate::api::ApiError::local(
            "Verbindung zum Server unterbrochen.",
        )));
    }

    pub fn quick(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        let mut draft = crate::ideas::QuickIdeaDraft::default();
        draft.title.text = "Kanzlei-Mandanten-Checkliste automatisieren".into();
        state.ideas.quick = Some(draft);
    }

    pub fn decision(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.open_idea(1, &mut tx);
        state.ideas.decision = Some(DecisionDraft::new(
            1,
            "Automatischer Praxis-Check für Bestandskunden".into(),
            "bauen",
        ));
    }

    pub fn round(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.ideas.round_dialog = Some(RoundDialogDraft::default());
        state.start_blind_round(&mut tx);
    }

    /// A 48-hour prototype draft on an idea without demand proof, after "Starten".
    pub fn prototype_start(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Ideen, &mut tx);
        state.open_idea(3, &mut tx);
        state.submit_idea(
            "experiment.create",
            serde_json::json!({ "idea": 3, "playbook": "prototyp-48h" }),
            None,
            false,
            IdeaAction::Generic,
            &mut tx,
        );
        let draft = state.ideas.current_detail().and_then(|b| {
            b.detail.experiments.iter()
                .find(|e| e.state == "entwurf" && e.playbook_slug.as_deref() == Some("prototyp-48h"))
                .cloned()
        });
        if let Some(exp) = draft {
            let warn = state.ideas.current_detail().map(|b| b.detail.prototype_warning);
            state.start_draft_experiment(exp.id, exp.title, exp.playbook_slug.as_deref(), warn, &mut tx);
        }
    }

    pub fn inbox(state: &mut State) {
        let mut tx = Tx::default();
        state.show(Screen::Inbox, &mut tx);
        if let Some(data) = &mut state.model.data {
            data.inbox.insert(
                0,
                crate::api::InboxItem {
                    id: "idea-exp-due-1".into(),
                    kind: crate::api::InboxKind::ExperimentDue,
                    task: None,
                    from: Some("zack".into()),
                    from_kind: Some("agent".into()),
                    comment: Some("Experiment-Frist abgelaufen — auswerten".into()),
                    comment_id: None,
                    patch: None,
                    created_at: Some(chrono::Utc::now().to_rfc3339()),
                    also: Vec::new(),
                    idea: Some(InboxIdea {
                        num: 1,
                        title: "Automatischer Praxis-Check für Bestandskunden".into(),
                        body: None,
                        quote: None,
                        revisit_trigger: None,
                        revisit_on: None,
                        experiment_id: Some("exp-1".into()),
                        experiment_title: Some("Kaltakquise: 15 Praxen anschreiben".into()),
                        experiment_hypothesis: Some(
                            "Mindestens 4 Praxen buchen einen bezahlten Vorab-Check.".into(),
                        ),
                        experiment_threshold: Some("4 verbindliche Termine in 14 Tagen".into()),
                        experiment_due_on: Some("2026-12-08".into()),
                        comment_id: None,
                        comment: None,
                        patch: None,
                    }),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use super::super::sheets::{Entry, palette_entries};

    #[test]
    fn one_switch_hides_the_whole_area() {
        let mut state = State::new();
        let mut mock = crate::mock::Mock::new();
        state.model.data = mock.snapshot().ok();
        state.mock = Some(mock);
        let mut tx = Tx::default();
        state.show(Screen::Today, &mut tx);
        state.ideas.area_off = true;

        state.show(Screen::Ideen, &mut tx);
        assert_eq!(state.model.screen, Screen::Today, "rail, menu and G D go through show");
        state.go_to(crate::desktop::parse_link("zack://ideen/I-1").unwrap(), &mut tx);
        assert_eq!(state.model.screen, Screen::Today, "deep link");
        state.open_quick_idea(&mut tx);
        assert!(state.ideas.quick.is_none(), "I and the palette command");

        state.open_palette(&mut tx);
        state.palette.as_mut().unwrap().query.text = "Idee".into();
        let ideas_listed = |state: &State| palette_entries(state).iter().any(|entry| matches!(
            entry,
            Entry::Idea(..) | Entry::Command("new-idea", _) | Entry::Screen(Screen::Ideen)
        ));
        assert!(!ideas_listed(&state), "palette");
        state.ideas.area_off = false;
        assert!(ideas_listed(&state));
    }
}
