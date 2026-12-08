use super::*;
use crate::{
    api::ideas::{
        ASSUMPTION_KINDS, ASSUMPTION_STATES, EVIDENCE_KINDS, EVIDENCE_VERDICTS, IdeaDetail,
        IdeaDetailBundle, assumption_kind_label, assumption_state_label, decision_reason_label,
        evidence_kind_label, evidence_strength_label, evidence_verdict_label, format_short_date,
        outcome_label, stage_label,
    },
    ideas::{
        AssumptionEditDraft, AssumptionMode, DecisionDraft, DetailDraft, IdeaAction,
        stage_tone_color,
    },
    views::ideas::{MatrixPoint, MatrixSpec, clean_math, scatter_matrix},
};
use rune::ScrollSpec;
use serde_json::json;

fn primary_btn(
    state: &State,
    key: &str,
    caption: &str,
    width: f32,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    theme::chrome_face(state.art.as_ref(), width, 36.0)
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .press_scale(0.965)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 3.0, strom().alpha(0.8))
        .on_press_tx(press)
        .child(label(caption, STRONG, on_chrome()))
}

pub fn view(state: &State, _look: Look, content_w: f32) -> El {
    let Some(num) = state.ideas.open else {
        return el();
    };
    let max_w = content_w.clamp(560.0, 1180.0);

    let bundle: &IdeaDetailBundle = match &state.ideas.detail {
        Some((n, Ok(b))) if *n == num => b,
        Some((n, Err(err))) if *n == num => {
            return wrap(
                max_w,
                col()
                    .w_full()
                    .gap(14.0)
                    .child(back_bar())
                    .child(
                        tile(col().key("idea-detail-error").w_full().padding(20.0).gap(10.0).radius(18.0))
                            .child(label("Diese Idee konnte nicht geladen werden.", TITLE, text_1()))
                            .child(label(err.one_line(), BODY, hex("#ffb59e")).wrap())
                            .child(row().gap(8.0).child(ghost(
                                "idea-detail-back",
                                "Zurück zu Ideen",
                                None,
                                |s, tx| s.close_idea_detail(tx),
                            ))),
                    ),
            );
        }
        _ => {
            return wrap(
                max_w,
                col()
                    .w_full()
                    .gap(12.0)
                    .child(back_bar())
                    .child(label("Lade Idee …", LEDE, text_2()).pt(16.0)),
            );
        }
    };

    let idea = &bundle.detail;
    let Some(draft) = state.ideas.detail_draft.as_ref().filter(|d| d.num == idea.num) else {
        return wrap(max_w, label("Lade Idee …", LEDE, text_2()));
    };

    let is_decided = matches!(idea.stage.as_str(), "bauen" | "geparkt" | "verworfen");
    let riskiest = idea.assumptions.iter().find(|a| a.is_riskiest);
    let two_col = content_w >= 860.0;
    let left_w = if two_col { (max_w - 356.0).max(460.0) } else { max_w };

    let mut page = col().key(format!("idea-detail-{}", idea.num)).w_full().gap(16.0);

    // 1. Editable title
    let header_dirty = draft.title.text.trim() != idea.title
        || draft.summary.text.trim() != idea.summary.as_deref().unwrap_or("");
    let mut title_row = row()
        .w_full()
        .gap(10.0)
        .items_start()
        .child(
            rune::auto_grow(
                well(
                    text_input(&draft.title, PANEL)
                        .key("idea-detail-title")
                        .label("Ideentitel")
                        .max_len(140)
                        .w_full()
                        .px(12.0)
                        .py(8.0)
                        .radius(14.0)
                        .color(text_1())
                        .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().title)
                        .on_input_key(|s: &mut State, event, tx| {
                            if event.key == rune::Key::Enter {
                                s.save_idea_header(tx);
                                true
                            } else {
                                false
                            }
                        }),
                ),
                1,
                3,
            )
            .grow(1.0)
            .min_w(0.0),
        );
    if header_dirty {
        title_row = title_row.child(primary(state, "idea-header-save", "Speichern", 112.0, |s, tx| {
            s.save_idea_header(tx);
        }));
    }
    page = page.child(title_row);

    // 2. Meta line: back, I-num, stage, agent, project, owner cycle, vote, Copy link, Archive
    let next_owner = next_human_owner(state, idea.owner.as_deref());
    let owner_label = idea
        .owner
        .as_deref()
        .and_then(|h| state.model.data.as_ref().and_then(|d| d.actor(None, Some(h))))
        .map(|a| a.name.clone())
        .or_else(|| idea.owner.clone())
        .unwrap_or_else(|| "Ohne Owner".into());
    let idea_num = idea.num;
    let my_vote = idea.votes.my_vote;
    let idea_title_for_arch = idea.title.clone();
    let copied = state.ideas.copied_until.is_some();

    let mut meta = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(back_bar())
        .child(label("/", META, text_3()))
        .child(label(format!("I-{idea_num}"), MONO, text_2()))
        .child(super::lists::capsule(stage_label(&idea.stage), stage_tone_color(&idea.stage)));
    if idea.draft {
        meta = meta.child(super::lists::capsule("Entwurf", bernstein()));
    }
    if idea.creator_kind.as_deref() == Some("agent") {
        meta = meta.child(
            row()
                .h(22.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(999.0)
                .fill(fill_1())
                .border(1.0, line())
                .child(icon(&icons::SPARK, 11.0, strom()))
                .child(label(idea.creator.as_deref().unwrap_or("agent"), MONO, text_2())),
        );
    }
    if let Some(proj) = &idea.project {
        let slug = proj.slug.clone();
        meta = meta.child(
            row()
                .key("idea-linked-project")
                .role("button")
                .label(format!("Projekt: {}", proj.name))
                .focusable(true)
                .press_on_return()
                .h(26.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .radius(999.0)
                .fill(minze().alpha(0.14))
                .border(1.0, minze().alpha(0.35))
                .on_press_tx(move |s: &mut State, tx| s.show_project(&slug, tx))
                .child(icon(&icons::LINK, 12.0, minze()))
                .child(label(format!("Projekt: {}", proj.name), META_STRONG, minze())),
        );
    }

    let round_known = state.ideas.round_known();
    let round_active = state.ideas.round_active();
    let round_expired = round_active && state.ideas.round_countdown().is_some_and(|(_, exp)| exp);
    let voted_in_round = round_active
        && state.ideas.round().is_some_and(|r| r.my_votes.contains(&idea_num));
    let is_voted = if !round_known {
        false
    } else if round_active {
        voted_in_round
    } else {
        my_vote
    };
    let can_vote = round_known && !round_expired;
    let vote_caption = if !round_known {
        "…".into()
    } else if round_active {
        if voted_in_round { "✓".into() } else { "+1".into() }
    } else {
        idea.votes.count.to_string()
    };
    let mut detail_vote_btn = row()
        .key("idea-detail-vote")
        .role("button")
        .label(if is_voted { "Stimme zurücknehmen" } else { "Idee unterstützen" })
        .focusable(can_vote)
        .press_on_return()
        .h(32.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(999.0)
        .fill(if is_voted { strom().alpha(0.26) } else { fill_1() })
        .border(1.0, if is_voted { strom().alpha(0.6) } else { line() })
        .child(icon(&icons::ARROW_UP, 13.0, if is_voted { text_1() } else { text_2() }))
        .child(label(vote_caption, MONO, if is_voted { text_1() } else { text_2() }));
    if can_vote {
        detail_vote_btn =
            detail_vote_btn.on_press_tx(move |s: &mut State, tx| s.toggle_idea_vote(idea_num, my_vote, tx));
    }
    let mut right_meta = row()
        .gap(6.0)
        .center_y()
        .flex_wrap()
        .child(ghost("idea-owner-cycle", &owner_label, Some(&icons::USER), move |s, tx| {
            s.submit_idea(
                "idea.update",
                json!({ "id": idea_num, "owner": next_owner }),
                Some("Verantwortliche Person geändert".into()),
                false,
                IdeaAction::Generic,
                tx,
            );
        }))
        .child(detail_vote_btn)
        .child(ghost(
            "idea-copy-link",
            if copied { "Kopiert" } else { "Link kopieren" },
            Some(&icons::COPY),
            move |s, tx| s.copy_idea_link(idea_num, tx),
        ));
    if idea.archived_at.is_none() {
        right_meta = right_meta.child(ghost(
            "idea-archive-btn",
            "Archivieren",
            Some(&icons::TRASH),
            move |s, _| {
                s.ideas.archive_confirm =
                    Some((crate::DraftId::default(), idea_num, idea_title_for_arch.clone()));
            },
        ));
    }
    meta = meta.child(el().grow(1.0)).child(right_meta);
    page = page.child(meta);

    // 3. Editable summary
    page = page.child(
        super::idea_dialogs::multiline_input(
            &draft.summary,
            "idea-detail-summary",
            "Kurzbeschreibung",
            "Kurzbeschreibung: Wer hat welches Problem? (1–2 Sätze)",
            54.0,
        )
        .max_len(600)
        .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().summary),
    );

    // 4. Draft approval banner (if draft)
    if idea.draft {
        page = page.child(
            tile(
                row()
                    .key("idea-draft-bar")
                    .w_full()
                    .padding(14.0)
                    .gap(12.0)
                    .center_y()
                    .radius(18.0),
            )
            .border(1.2, bernstein().alpha(0.55))
            .border_dash(4.0, 4.0)
            .child(
                label("Ideen-Entwurf wartet auf Freigabe für die Wand.", STRONG, text_1())
                    .grow(1.0)
                    .wrap(),
            )
            .child(ghost("idea-draft-reject", "Verwerfen", None, move |s, tx| {
                s.submit_idea(
                    "idea.reject",
                    json!({ "id": idea_num }),
                    Some("Ideen-Vorschlag verworfen".into()),
                    true,
                    IdeaAction::Generic,
                    tx,
                );
            }))
            .child(primary_btn(state, "idea-draft-approve", "Freigeben", 118.0, move |s, tx| {
                s.submit_idea(
                    "idea.approve",
                    json!({ "id": idea_num }),
                    Some("Idee übernommen (Funke)".into()),
                    true,
                    IdeaAction::Generic,
                    tx,
                );
            })),
        );
    }

    // 5. Decision bar OR Decision record
    page = page.child(if is_decided {
        decision_record(state, idea)
    } else {
        stage_and_decision_bar(idea)
    });

    // 6. Riskiest assumption + next step callout
    if !is_decided {
        page = page.child(next_step_callout(state, idea, riskiest));
    }

    // 7. Two-column main content
    let left_col = col()
        .w(if two_col { left_w } else { max_w })
        .grow(1.0)
        .min_w(0.0)
        .gap(16.0)
        .child(brief_section(idea, draft))
        .child(assumptions_section(idea, draft, left_w))
        .child(experiments_section(state, idea))
        .child(evidence_section(state, idea, draft))
        .child(notes_and_comments_section(state, idea, draft));

    let right_col = col()
        .w(if two_col { 336.0 } else { max_w })
        .min_w(0.0)
        .gap(16.0)
        .child(ratings_section(idea))
        .child(tasks_section(idea))
        .child(links_section(state, bundle, draft))
        .children(idea.source_quote.as_deref().map(|q| {
            tile(col().w_full().padding(14.0).gap(6.0).radius(18.0))
                .child(label("AUS EINEM TRANSKRIPT", EYEBROW, text_3()))
                .child(
                    row()
                        .gap(10.0)
                        .child(el().w(2.0).min_h(22.0).fill(line_strong()))
                        .child(label(format!("„{q}“"), META, text_2()).wrap().grow(1.0).min_w(0.0)),
                )
        }));

    let body = if two_col {
        row().w_full().gap(20.0).items_start().child(left_col).child(right_col)
    } else {
        col().w_full().gap(16.0).child(left_col).child(right_col)
    };

    wrap(max_w, page.child(body))
}

fn wrap(max_w: f32, content: El) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .pb(36.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(20.0)
        .child(col().w_full().max_w(max_w).child(content))
}

fn back_bar() -> El {
    row()
        .key("idea-back-btn")
        .role("button")
        .label("Zurück zu Ideen")
        .focusable(true)
        .press_on_return()
        .px(8.0)
        .h(28.0)
        .center_y()
        .radius(8.0)
        .hover_fill(fill_1())
        .on_press_tx(|s: &mut State, tx| s.close_idea_detail(tx))
        .child(label("← Ideen", META_STRONG, text_2()))
}

fn next_human_owner(state: &State, current: Option<&str>) -> Option<String> {
    let humans: Vec<String> = state
        .model
        .data
        .as_ref()
        .map(|d| {
            d.actors
                .iter()
                .filter(|a| !a.agent() && a.disabled_at.is_none())
                .map(|a| a.handle.clone())
                .collect()
        })
        .unwrap_or_default();
    if humans.is_empty() {
        return None;
    }
    match current {
        None => Some(humans[0].clone()),
        Some(h) => {
            let pos = humans.iter().position(|x| x == h);
            match pos {
                Some(i) if i + 1 < humans.len() => Some(humans[i + 1].clone()),
                _ => None,
            }
        }
    }
}

fn stage_and_decision_bar(idea: &IdeaDetail) -> El {
    let num = idea.num;
    let title = idea.title.clone();
    let mut stages = row().gap(6.0).flex_wrap();
    for st in ["funke", "auswahl", "validierung"] {
        let active = idea.stage == st;
        let mut btn = row()
            .key(format!("idea-stage-{st}"))
            .role("button")
            .label(stage_label(st))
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
            .on_press_tx(move |s: &mut State, tx| {
                s.submit_idea(
                    "idea.stage",
                    json!({ "id": num, "stage": st }),
                    Some(format!("Phase: {}", stage_label(st))),
                    true,
                    IdeaAction::Generic,
                    tx,
                );
            })
            .child(label(stage_label(st), META_STRONG, if active { text_1() } else { text_2() }));
        if active {
            btn = lit(btn.fill(Color::WHITE.alpha(0.09)));
        }
        stages = stages.child(btn);
    }

    let t1 = title.clone();
    let t2 = title.clone();
    let t3 = title;
    tile(
        row()
            .key("idea-decision-bar")
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .center_y()
            .flex_wrap()
            .radius(18.0),
    )
    .child(stages)
    .child(el().grow(1.0))
    .child(
        row()
            .gap(8.0)
            .center_y()
            .child(ghost("idea-decide-bauen", "Bauen", None, move |s, tx| {
                s.ideas.decision = Some(DecisionDraft::new(num, t1.clone(), "bauen"));
                tx.focus("decision-learning", true);
            }))
            .child(ghost("idea-decide-parken", "Parken", None, move |s, tx| {
                s.ideas.decision = Some(DecisionDraft::new(num, t2.clone(), "geparkt"));
                tx.focus("decision-learning", true);
            }))
            .child(
                row()
                    .key("idea-decide-verwerfen")
                    .role("button")
                    .label("Verwerfen")
                    .focusable(true)
                    .press_on_return()
                    .h(32.0)
                    .px(13.0)
                    .center_y()
                    .radius(999.0)
                    .fill(glut().alpha(0.18))
                    .border(1.0, glut().alpha(0.5))
                    .hover_fill(glut().alpha(0.28))
                    .on_press_tx(move |s: &mut State, tx| {
                        s.ideas.decision = Some(DecisionDraft::new(num, t3.clone(), "verworfen"));
                        tx.focus("decision-learning", true);
                    })
                    .child(label("Verwerfen", META_STRONG, hex("#ffb59e"))),
            ),
    )
}

fn decision_record(state: &State, idea: &IdeaDetail) -> El {
    let num = idea.num;
    let title = idea.title.clone();
    let edge_color = match idea.stage.as_str() {
        "bauen" => minze(),
        "geparkt" => bernstein(),
        _ => glut(),
    };
    let mut info = col().grow(1.0).min_w(0.0).gap(6.0).child(
        row()
            .gap(8.0)
            .center_y()
            .flex_wrap()
            .child(label(format!("Entschieden: {}", stage_label(&idea.stage)), TITLE, text_1()))
            .children(idea.decision_reason.as_deref().map(|r| {
                super::lists::capsule(decision_reason_label(r), text_2())
            }))
            .children(idea.decided_at.as_deref().map(|d| {
                let by = idea
                    .decided_by_handle
                    .as_deref()
                    .map(|h| format!(" · @{h}"))
                    .unwrap_or_default();
                label(format!("am {}{by}", format_short_date(d)), META, text_3())
            })),
    );
    if let Some(failed) = &idea.decision_failed_assumption {
        info = info.child(
            label(format!("Gescheiterte Annahme / Zahlen: {failed}"), META, text_2()).wrap(),
        );
    }
    if let Some(learn) = &idea.decision_learning {
        info = info.child(label(format!("Erkenntnis: {learn}"), BODY, text_1()).wrap());
    }
    if let Some(trigger) = &idea.revisit_trigger {
        let on = idea
            .revisit_on
            .as_deref()
            .map(|d| format!(" (Wiedervorlage {})", format_short_date(d)))
            .unwrap_or_default();
        info = info.child(label(format!("Wieder ansehen, wenn: {trigger}{on}"), META, bernstein()).wrap());
    }

    let mut actions = row().gap(8.0).center_y();
    if idea.stage == "bauen" && idea.project.is_none() {
        let t = title.clone();
        actions = actions.child(primary_btn(state, "idea-promote-project-btn", "Projekt anlegen", 142.0, move |s, tx| {
            s.ideas.decision = Some(DecisionDraft::new(num, t.clone(), "bauen"));
            tx.focus("dec-project-name", true);
        }));
    }
    actions = actions.child(ghost("idea-reopen-btn", "Wieder öffnen", None, move |s, tx| {
        s.submit_idea(
            "idea.reopen",
            json!({ "id": num }),
            Some(format!("I-{num} wieder geöffnet")),
            true,
            IdeaAction::Generic,
            tx,
        );
    }));

    tile(
        row()
            .key("idea-decision-record")
            .w_full()
            .padding(16.0)
            .gap(12.0)
            .items_start()
            .radius(18.0),
    )
    .child(el().w(3.0).h(52.0).radius(2.0).fill(edge_color))
    .child(info)
    .child(actions)
}

fn next_step_callout(
    state: &State,
    idea: &IdeaDetail,
    riskiest: Option<&crate::api::ideas::Assumption>,
) -> El {
    let running_exp = idea.experiments.iter().find(|e| e.state == "laeuft").cloned();
    let heading = if riskiest.is_some() { "RISKANTESTE ANNAHME" } else { "NÄCHSTER SCHRITT" };
    let main_line = riskiest
        .map(|a| a.statement.as_str())
        .unwrap_or(idea.suggested_next_step.label.as_str());
    let sub_line = if riskiest.is_some() {
        format!(
            "Empfohlener Schritt: {} — {}",
            idea.suggested_next_step.label, idea.suggested_next_step.reason
        )
    } else {
        idea.suggested_next_step.reason.clone()
    };

    let cta = if idea.suggested_next_step.playbook.is_none() && running_exp.is_some() {
        let exp = running_exp.unwrap();
        primary_btn(state, "idea-cta-conclude", "Experiment auswerten", 184.0, move |s, tx| {
            s.open_conclude_experiment(
                exp.id.clone(),
                exp.title.clone(),
                exp.hypothesis.clone(),
                exp.threshold.clone(),
                exp.initial_threshold.clone(),
                tx,
            );
        })
    } else {
        let pb = idea.suggested_next_step.playbook.clone();
        let caption = if pb.is_some() {
            let lbl = idea.suggested_next_step.label.trim_end_matches(" starten");
            format!("{lbl} starten")
        } else {
            "Experiment starten".into()
        };
        let w = (caption.chars().count() as f32 * 8.4 + 40.0).clamp(160.0, 340.0);
        primary_btn(state, "idea-cta-start", &caption, w, move |s, tx| {
            s.open_start_experiment(pb.clone(), tx);
        })
    };

    tile(
        row()
            .key("idea-next-step")
            .w_full()
            .padding(16.0)
            .gap(14.0)
            .center_y()
            .flex_wrap()
            .radius(20.0),
    )
    .child(el().w(3.0).h(48.0).radius(2.0).fill(if riskiest.is_some() { glut() } else { strom() }))
    .child(
        col()
            .grow(1.0)
            .min_w(220.0)
            .gap(4.0)
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(label(heading, EYEBROW, text_3()))
                    .children(riskiest.map(|a| super::lists::capsule(assumption_kind_label(&a.kind), glut()))),
            )
            .child(label(main_line, TITLE, text_1()).wrap())
            .child(label(sub_line, META, text_2()).wrap()),
    )
    .child(cta)
}

fn brief_section(_idea: &IdeaDetail, draft: &DetailDraft) -> El {
    let mut card = tile(col().key("idea-brief").w_full().padding(16.0).gap(10.0).radius(20.0))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("Steckbrief", TITLE, text_1()).grow(1.0))
                .child(ghost(
                    "idea-brief-toggle",
                    if draft.brief_open { "Einklappen" } else { "Ausfüllen" },
                    None,
                    |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.brief_open = !d.brief_open;
                        }
                    },
                )),
        );
    if !draft.brief_open {
        return card.child(
            label(
                "Optional: Für wen, welches Problem, heutiger Workaround, Lösung und Warum jetzt.",
                META,
                text_3(),
            )
            .wrap(),
        );
    }

    card = card
        .child(label("Für wen?", EYEBROW, text_3()))
        .child(
            super::idea_dialogs::multiline_input(&draft.brief_for_whom, "brief-for-whom", "Für wen?", "Konkrete Zielgruppe / Rolle", 42.0)
                .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().brief_for_whom),
        )
        .child(label("Welches Problem?", EYEBROW, text_3()))
        .child(
            super::idea_dialogs::multiline_input(&draft.brief_problem, "brief-problem", "Welches Problem?", "Wiederkehrender Schmerz im Alltag", 42.0)
                .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().brief_problem),
        )
        .child(label("Wie lösen sie es heute?", EYEBROW, text_3()))
        .child(
            super::idea_dialogs::multiline_input(&draft.brief_today, "brief-today", "Wie lösen sie es heute?", "Workaround, Excel, Agentur, Wettbewerber", 42.0)
                .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().brief_today),
        )
        .child(label("Unsere Lösung in einem Satz", EYEBROW, text_3()))
        .child(
            super::idea_dialogs::multiline_input(&draft.brief_solution, "brief-solution", "Lösung", "Was genau liefern wir?", 42.0)
                .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().brief_solution),
        )
        .child(label("Warum wir, warum jetzt?", EYEBROW, text_3()))
        .child(
            super::idea_dialogs::multiline_input(&draft.brief_why_now, "brief-why-now", "Warum jetzt", "Unser Vorteil oder aktueller Auslöser", 42.0)
                .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().brief_why_now),
        )
        .child(row().w_full().justify_end().child(ghost(
            "brief-save",
            "Steckbrief speichern",
            None,
            |s, tx| s.save_idea_brief(tx),
        )));
    card
}

fn assumptions_section(idea: &IdeaDetail, draft: &DetailDraft, left_w: f32) -> El {
    let seg = row()
        .padding(2.0)
        .gap(2.0)
        .radius(999.0)
        .fill(shade(0.32))
        .border(1.0, line())
        .child(mode_pill("ass-mode-list", "Liste", draft.assumption_mode == AssumptionMode::List, |s, _| {
            if let Some(d) = &mut s.ideas.detail_draft {
                d.assumption_mode = AssumptionMode::List;
            }
        }))
        .child(mode_pill("ass-mode-matrix", "Matrix", draft.assumption_mode == AssumptionMode::Matrix, |s, _| {
            if let Some(d) = &mut s.ideas.detail_draft {
                d.assumption_mode = AssumptionMode::Matrix;
            }
        }));

    let mut card = tile(col().key("idea-assumptions").w_full().padding(16.0).gap(12.0).radius(20.0))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(format!("Annahmen ({})", idea.assumptions.len()), TITLE, text_1()).grow(1.0))
                .child(seg),
        );

    if draft.assumption_mode == AssumptionMode::Matrix {
        let points: Vec<MatrixPoint> = idea
            .assumptions
            .iter()
            .filter(|a| a.state == "offen" || a.state == "wird_geprueft")
            .map(|a| {
                let (color, fill) = if a.is_riskiest {
                    (glut(), hex("#2d1514").alpha(0.92))
                } else if a.state == "wird_geprueft" {
                    (strom(), hex("#101c38").alpha(0.92))
                } else if a.importance == "hoch" && a.uncertainty == "hoch" {
                    (bernstein(), hex("#292011").alpha(0.92))
                } else {
                    (line_strong(), hex("#15192b").alpha(0.92))
                };
                MatrixPoint {
                    id: a.id.clone(),
                    badge: None,
                    label: a.statement.clone(),
                    sublabel: format!("{} · {}", assumption_kind_label(&a.kind), assumption_state_label(&a.state)),
                    x: if a.uncertainty == "hoch" { 2.0 } else { 1.0 },
                    y: if a.importance == "hoch" { 2.0 } else { 1.0 },
                    color,
                    fill,
                    strong: a.is_riskiest,
                    selected: draft.assumption_selected.as_deref() == Some(a.id.as_str()),
                }
            })
            .collect();
        if points.is_empty() {
            card = card.child(label("Keine offenen Annahmen für die Matrix.", META, text_3()).py(12.0));
        } else {
            let plot_w = (left_w - 76.0).clamp(360.0, 740.0);
            card = card.child(scatter_matrix(
                "assumptions-matrix",
                &points,
                MatrixSpec {
                    min_x: 1.0,
                    max_x: 2.0,
                    min_y: 1.0,
                    max_y: 2.0,
                    x_label: "UNSICHERHEIT",
                    x_low: "Niedrig",
                    x_high: "Hoch",
                    y_label: "WICHTIG",
                    y_low: "1",
                    y_high: "2",
                    top_left: "Wichtig · sicher",
                    top_right: "Riskanteste · zuerst testen",
                    bottom_left: "Später",
                    bottom_right: "Beobachten",
                    highlight_top_right: true,
                    height: 270.0,
                },
                plot_w,
                |s, id, _| {
                    if let Some(d) = &mut s.ideas.detail_draft {
                        d.assumption_selected = Some(id.to_owned());
                    }
                },
                Some(|s: &mut State, id: &str, x: i32, y: i32, tx: &mut Tx| {
                    s.submit_idea(
                        "assumption.update",
                        json!({
                            "id": id,
                            "uncertainty": if x >= 2 { "hoch" } else { "niedrig" },
                            "importance": if y >= 2 { "hoch" } else { "niedrig" },
                        }),
                        Some("Annahme neu eingeordnet".into()),
                        false,
                        IdeaAction::Generic,
                        tx,
                    );
                }),
                None::<fn(&mut State, Option<String>)>,
            ));
        }
    } else if idea.assumptions.is_empty() {
        card = card.child(
            label(
                "Noch keine Annahmen festgehalten. Was muss wahr sein, damit diese Idee funktioniert?",
                META,
                text_3(),
            )
            .wrap(),
        );
    } else {
        let mut list = col().w_full().gap(8.0);
        for a in &idea.assumptions {
            let aid = a.id.clone();
            let editing_this = draft
                .editing_assumption
                .as_ref()
                .filter(|e| e.id == a.id);
            if let Some(edit) = editing_this {
                let next_k = cycle_str(edit.kind, &["wollen", "zahlen", "bauen"]);
                let next_i = if edit.importance == "hoch" { "niedrig" } else { "hoch" };
                let next_u = if edit.uncertainty == "hoch" { "niedrig" } else { "hoch" };
                let next_s = cycle_str(edit.state, &["offen", "wird_geprueft", "bestaetigt", "widerlegt"]);
                list = list.child(
                    col()
                        .key(format!("ass-edit-{}", a.id))
                        .w_full()
                        .padding(12.0)
                        .gap(8.0)
                        .radius(14.0)
                        .fill(fill_2())
                        .border(1.0, strom().alpha(0.5))
                        .child(
                            input(&edit.statement, "ass-edit-statement", "Annahme", "Was muss wahr sein?")
                                .on_edit(|s: &mut State| {
                                    &mut s.ideas.detail_draft.as_mut().unwrap().editing_assumption.as_mut().unwrap().statement
                                })
                                .on_submit(|s: &mut State, tx| s.save_editing_assumption(tx)),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .flex_wrap()
                                .center_y()
                                .child(ghost("ass-edit-kind", assumption_kind_label(edit.kind), None, move |s, _| {
                                    if let Some(e) = s.ideas.detail_draft.as_mut().and_then(|d| d.editing_assumption.as_mut()) {
                                        e.kind = next_k;
                                    }
                                }))
                                .child(ghost("ass-edit-imp", &format!("Wichtigkeit {}", edit.importance), None, move |s, _| {
                                    if let Some(e) = s.ideas.detail_draft.as_mut().and_then(|d| d.editing_assumption.as_mut()) {
                                        e.importance = next_i;
                                    }
                                }))
                                .child(ghost("ass-edit-unc", &format!("Unsicherheit {}", edit.uncertainty), None, move |s, _| {
                                    if let Some(e) = s.ideas.detail_draft.as_mut().and_then(|d| d.editing_assumption.as_mut()) {
                                        e.uncertainty = next_u;
                                    }
                                }))
                                .child(ghost("ass-edit-state", assumption_state_label(edit.state), None, move |s, _| {
                                    if let Some(e) = s.ideas.detail_draft.as_mut().and_then(|d| d.editing_assumption.as_mut()) {
                                        e.state = next_s;
                                    }
                                }))
                                .child(el().grow(1.0))
                                .child(ghost("ass-edit-cancel", "Abbrechen", None, |s, _| {
                                    if let Some(d) = &mut s.ideas.detail_draft {
                                        d.editing_assumption = None;
                                    }
                                }))
                                .child(ghost("ass-edit-save", "Speichern", None, |s, tx| {
                                    s.save_editing_assumption(tx);
                                })),
                        ),
                );
                continue;
            }

            let next_state = cycle_str(&a.state, &["offen", "wird_geprueft", "bestaetigt", "widerlegt"]);
            let aid_state = aid.clone();
            let aid_del = aid.clone();
            let a_clone = a.clone();
            let mut row_el = col()
                .key(format!("assumption-{}", a.id))
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .radius(14.0)
                .fill(fill_1())
                .border(
                    1.0,
                    if a.is_riskiest { glut().alpha(0.45) } else { line() },
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_start()
                        .child(label(&a.statement, BODY, text_1()).wrap().grow(1.0).min_w(0.0))
                        .child(ghost(
                            &format!("ass-state-{}", a.id),
                            assumption_state_label(&a.state),
                            None,
                            move |s, tx| {
                                s.submit_idea(
                                    "assumption.update",
                                    json!({ "id": aid_state, "state": next_state }),
                                    None,
                                    false,
                                    IdeaAction::Generic,
                                    tx,
                                );
                            },
                        ).h(26.0).px(10.0)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .flex_wrap()
                        .child(label(assumption_kind_label(&a.kind), META, text_3()))
                        .child(label(format!("· Wichtigkeit {}", a.importance), META, text_3()))
                        .child(label(format!("· Unsicherheit {}", a.uncertainty), META, text_3()))
                        .children(a.is_riskiest.then(|| super::lists::capsule("Riskanteste", glut())))
                        .child(el().grow(1.0))
                        .child(ghost(&format!("ass-edit-btn-{}", a.id), "Bearbeiten", None, move |s, tx| {
                            if let Some(d) = &mut s.ideas.detail_draft {
                                let mut stmt = TextEdit::default();
                                stmt.text = a_clone.statement.clone();
                                d.editing_assumption = Some(AssumptionEditDraft {
                                    id: a_clone.id.clone(),
                                    statement: stmt,
                                    kind: match a_clone.kind.as_str() {
                                        "zahlen" => "zahlen",
                                        "bauen" => "bauen",
                                        _ => "wollen",
                                    },
                                    importance: if a_clone.importance == "niedrig" { "niedrig" } else { "hoch" },
                                    uncertainty: if a_clone.uncertainty == "niedrig" { "niedrig" } else { "hoch" },
                                    state: match a_clone.state.as_str() {
                                        "wird_geprueft" => "wird_geprueft",
                                        "bestaetigt" => "bestaetigt",
                                        "widerlegt" => "widerlegt",
                                        _ => "offen",
                                    },
                                });
                            }
                            tx.focus("ass-edit-statement", true);
                        }).h(24.0).px(9.0))
                        .child(round(&format!("ass-rm-{}", a.id), "Annahme entfernen", &icons::TRASH, move |s, tx| {
                            s.submit_idea(
                                "assumption.remove",
                                json!({ "id": aid_del }),
                                Some("Annahme entfernt".into()),
                                true,
                                IdeaAction::Generic,
                                tx,
                            );
                        })),
                );
            if a.is_riskiest {
                row_el = row_el.border_sides([1.0, 1.0, 1.0, 3.0], glut().alpha(0.65));
            }
            list = list.child(row_el);
        }
        card = card.child(list);
    }

    // Quick add assumption form
    let next_kind = cycle_str(draft.new_assumption_kind, &["wollen", "zahlen", "bauen"]);
    let next_imp = if draft.new_assumption_imp == "hoch" { "niedrig" } else { "hoch" };
    let next_unc = if draft.new_assumption_unc == "hoch" { "niedrig" } else { "hoch" };
    let _ = ASSUMPTION_KINDS;
    let _ = ASSUMPTION_STATES;
    card = card.child(
        col()
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .radius(14.0)
            .fill(fill_1())
            .child(
                input(
                    &draft.new_assumption,
                    "new-assumption-input",
                    "Neue Annahme",
                    "Neue Annahme: Was muss wahr sein?",
                )
                .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().new_assumption)
                .on_submit(|s: &mut State, tx| s.add_assumption(tx)),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .flex_wrap()
                    .center_y()
                    .child(ghost("new-ass-kind", assumption_kind_label(draft.new_assumption_kind), None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.new_assumption_kind = next_kind;
                        }
                    }))
                    .child(ghost("new-ass-imp", &format!("Wichtigkeit {}", draft.new_assumption_imp), None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.new_assumption_imp = next_imp;
                        }
                    }))
                    .child(ghost("new-ass-unc", &format!("Unsicherheit {}", draft.new_assumption_unc), None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.new_assumption_unc = next_unc;
                        }
                    }))
                    .child(el().grow(1.0))
                    .child(ghost("new-ass-submit", "Hinzufügen", Some(&icons::PLUS), |s, tx| {
                        s.add_assumption(tx);
                    })),
            ),
    );
    card
}

fn experiments_section(_state: &State, idea: &IdeaDetail) -> El {
    let mut card = tile(col().key("idea-experiments").w_full().padding(16.0).gap(12.0).radius(20.0))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(format!("Experimente ({})", idea.experiments.len()), TITLE, text_1()).grow(1.0))
                .child(ghost("idea-exp-new", "Aus Vorlage starten", Some(&icons::PLUS), |s, tx| {
                    s.open_start_experiment(None, tx);
                })),
        );

    if idea.experiments.is_empty() {
        return card.child(
            label(
                "Noch kein Experiment gelaufen. Starte in zwei Klicks einen Test aus einer Vorlage.",
                META,
                text_3(),
            )
            .wrap(),
        );
    }

    for exp in &idea.experiments {
        let exp_id = exp.id.clone();
        let exp_clone = exp.clone();
        let status_chip = if exp.state == "laeuft" {
            super::lists::capsule(
                if exp.is_overdue { "Überfällig" } else { "Läuft" },
                if exp.is_overdue { glut() } else { strom() },
            )
        } else if let Some(out) = exp.outcome.as_deref() {
            let c = match out {
                "bestanden" => minze(),
                "durchgefallen" => glut(),
                _ => bernstein(),
            };
            super::lists::capsule(outcome_label(out), c)
        } else {
            super::lists::capsule("Entwurf", text_3())
        };

        let mut actions = row().gap(6.0).center_y();
        if exp.state == "entwurf" {
            let id_start = exp_id.clone();
            let title_start = exp.title.clone();
            let slug_start = exp.playbook_slug.clone();
            let proto_warn = idea.prototype_warning;
            actions = actions.child(ghost(&format!("idea-exp-start-{exp_id}"), "Starten", None, move |s, tx| {
                s.start_draft_experiment(
                    id_start.clone(),
                    title_start.clone(),
                    slug_start.as_deref(),
                    Some(proto_warn),
                    tx,
                );
            }).h(28.0));
        }
        if exp.state != "beendet" {
            let e_edit = exp_clone.clone();
            actions = actions.child(ghost(&format!("idea-exp-edit-{exp_id}"), "Bearbeiten", None, move |s, tx| {
                s.open_edit_experiment(&e_edit, tx);
            }).h(28.0));
        }
        if exp.state == "laeuft" {
            let e_conc = exp_clone.clone();
            actions = actions.child(ghost(&format!("idea-exp-conclude-{exp_id}"), "Auswerten", None, move |s, tx| {
                s.open_conclude_experiment(
                    e_conc.id.clone(),
                    e_conc.title.clone(),
                    e_conc.hypothesis.clone(),
                    e_conc.threshold.clone(),
                    e_conc.initial_threshold.clone(),
                    tx,
                );
            }).h(28.0));
        }

        let mut box_el = col()
            .key(format!("idea-exp-{}", exp.id))
            .w_full()
            .padding(14.0)
            .gap(8.0)
            .radius(14.0)
            .fill(fill_1())
            .border(1.0, if exp.is_overdue { glut().alpha(0.45) } else { line() })
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_start()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .center_y()
                                    .flex_wrap()
                                    .child(label(&exp.title, STRONG, text_1()))
                                    .child(status_chip),
                            )
                            .child(label(clean_math(&exp.hypothesis), META, text_2()).wrap()),
                    )
                    .child(actions),
            );

        let mut meta_line = row()
            .gap(8.0)
            .flex_wrap()
            .child(label(format!("Schwelle: {}", clean_math(&exp.threshold)), META, text_3()));
        if let Some(init) = exp.initial_threshold.as_deref().filter(|i| *i != exp.threshold) {
            meta_line = meta_line.child(label(
                format!("(nach Start geändert · Start: {})", clean_math(init)),
                META,
                bernstein(),
            ));
        }
        if let Some(due) = &exp.due_on {
            meta_line = meta_line.child(label(format!("· bis {}", format_short_date(due)), META, text_3()));
        }
        box_el = box_el.child(meta_line);

        if let Some(res) = &exp.result {
            let mut rbox = col()
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(10.0)
                .fill(fill_1())
                .child(label(format!("Ergebnis: {res}"), META_STRONG, text_1()).wrap());
            if let Some(learn) = &exp.learning {
                rbox = rbox.child(label(learn, META, text_2()).wrap());
            }
            box_el = box_el.child(rbox);
        }

        if !exp.tasks.is_empty() {
            let mut tcol = col()
                .w_full()
                .pt(8.0)
                .gap(4.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], line())
                .child(label(format!("Aufgaben ({}/{})", exp.tasks_done, exp.tasks_total), EYEBROW, text_3()));
            for t in &exp.tasks {
                let tnum = t.num;
                let fake_task = crate::api::Task {
                    status: t.status,
                    assignee_kind: t.assignee_kind.clone(),
                    ..Default::default()
                };
                tcol = tcol.child(
                    row()
                        .key(format!("exp-task-{tnum}"))
                        .role("button")
                        .label(&t.title)
                        .focusable(true)
                        .press_on_return()
                        .w_full()
                        .h(30.0)
                        .px(8.0)
                        .gap(8.0)
                        .center_y()
                        .radius(8.0)
                        .hover_fill(fill_2())
                        .on_press_tx(move |s: &mut State, tx| s.open_task(tnum, tx))
                        .child(ring(&fake_task, 14.0, false))
                        .child(
                            label(
                                &t.title,
                                META,
                                if t.status == crate::api::Status::Done { text_3() } else { text_1() },
                            )
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                        )
                        .child(label(format!("Z-{tnum}"), MONO, text_3())),
                );
            }
            box_el = box_el.child(tcol);
        }
        card = card.child(box_el);
    }
    card
}

fn evidence_section(state: &State, idea: &IdeaDetail, draft: &DetailDraft) -> El {
    let mut card = tile(col().key("idea-evidence").w_full().padding(16.0).gap(12.0).radius(20.0))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(label(format!("Belege ({})", idea.evidence.len()), TITLE, text_1()))
                .child(super::lists::capsule(
                    &format!("{} Einsatz", idea.evidence_summary.einsatz),
                    if idea.evidence_summary.einsatz > 0 { minze() } else { text_2() },
                ))
                .child(super::lists::capsule(&format!("{} Meinung", idea.evidence_summary.meinung), text_3()))
                .child(el().grow(1.0))
                .child(ghost("idea-ev-toggle", "Beleg hinzufügen", Some(&icons::PLUS), |s, tx| {
                    if let Some(d) = &mut s.ideas.detail_draft {
                        d.evidence_open = !d.evidence_open;
                        d.editing_evidence_id = None;
                    }
                    tx.focus("evidence-text", true);
                })),
        );

    if draft.evidence_open {
        let next_verdict = cycle_str(draft.ev_verdict, &["stuetzt", "widerspricht", "neutral"]);
        let next_kind = cycle_str(
            draft.ev_kind,
            &["gespraech", "zahl", "zusage", "wettbewerber", "demo", "sonstiges"],
        );
        let _ = EVIDENCE_VERDICTS;
        let _ = EVIDENCE_KINDS;

        let strength_seg = row()
            .padding(2.0)
            .gap(2.0)
            .radius(999.0)
            .fill(shade(0.32))
            .border(1.0, line())
            .child(mode_pill("ev-str-einsatz", "Einsatz (stark)", draft.ev_strength == "einsatz", |s, _| {
                if let Some(d) = &mut s.ideas.detail_draft {
                    d.ev_strength = "einsatz";
                }
            }))
            .child(mode_pill("ev-str-meinung", "Meinung (schwach)", draft.ev_strength == "meinung", |s, _| {
                if let Some(d) = &mut s.ideas.detail_draft {
                    d.ev_strength = "meinung";
                }
            }));

        let placeholder = if draft.ev_strength == "einsatz" {
            "Was genau wurde eingesetzt? (Geld, Terminzeit, Intro, echte Daten)"
        } else {
            "Was wurde gesagt oder beobachtet?"
        };

        let mut form = col()
            .key("evidence-form")
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .radius(14.0)
            .fill(fill_1())
            .border(1.0, line_strong())
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .flex_wrap()
                    .center_y()
                    .child(strength_seg)
                    .child(ghost("ev-verdict-btn", evidence_verdict_label(draft.ev_verdict), None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.ev_verdict = next_verdict;
                        }
                    }))
                    .child(ghost("ev-kind-btn", evidence_kind_label(draft.ev_kind), None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.ev_kind = next_kind;
                        }
                    })),
            )
            .child(
                super::idea_dialogs::multiline_input(&draft.ev_text, "evidence-text", "Beobachtung", placeholder, 60.0)
                    .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().ev_text),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        input(&draft.ev_source, "evidence-source", "Quelle", "Von wem? (optional)")
                            .grow(1.0)
                            .min_w(0.0)
                            .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().ev_source),
                    )
                    .child(
                        input(&draft.ev_value, "evidence-value", "Zahl", "Zahl / Betrag (optional)")
                            .grow(1.0)
                            .min_w(0.0)
                            .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().ev_value),
                    )
                    .child(
                        input(&draft.ev_link, "evidence-link", "Link", "Link (optional)")
                            .grow(1.0)
                            .min_w(0.0)
                            .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().ev_link),
                    ),
            );

        if !idea.assumptions.is_empty() || !idea.experiments.is_empty() {
            let ass_ids: Vec<String> = idea.assumptions.iter().map(|a| a.id.clone()).collect();
            let exp_ids: Vec<String> = idea.experiments.iter().map(|e| e.id.clone()).collect();
            let ass_label = draft
                .ev_assumption
                .as_deref()
                .and_then(|id| idea.assumptions.iter().find(|a| a.id == id))
                .map(|a| format!("Annahme: {}", a.statement.chars().take(28).collect::<String>()))
                .unwrap_or_else(|| "Ohne Annahme".into());
            let exp_label = draft
                .ev_experiment
                .as_deref()
                .and_then(|id| idea.experiments.iter().find(|e| e.id == id))
                .map(|e| format!("Exp.: {}", e.title))
                .unwrap_or_else(|| "Ohne Experiment".into());
            form = form.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .flex_wrap()
                    .child(ghost("ev-pick-ass", &ass_label, None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.ev_assumption = cycle_opt(d.ev_assumption.as_deref(), &ass_ids);
                        }
                    }))
                    .child(ghost("ev-pick-exp", &exp_label, None, move |s, _| {
                        if let Some(d) = &mut s.ideas.detail_draft {
                            d.ev_experiment = cycle_opt(d.ev_experiment.as_deref(), &exp_ids);
                        }
                    })),
            );
        }

        form = form.child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .center_y()
                .child(ghost("ev-cancel", "Abbrechen", None, |s, _| {
                    if let Some(d) = &mut s.ideas.detail_draft {
                        d.evidence_open = false;
                        d.editing_evidence_id = None;
                    }
                }))
                .child(primary(
                    state,
                    "ev-submit",
                    if draft.editing_evidence_id.is_some() { "Beleg aktualisieren" } else { "Beleg speichern" },
                    164.0,
                    |s, tx| s.submit_evidence(tx),
                )),
        );
        card = card.child(form);
    }

    if idea.evidence.is_empty() {
        return card.child(
            label(
                "Noch keine Belege. Nur echter Einsatz (Geld, Termin, Intro, Daten) zählt stark – höfliches Lob bleibt Meinung.",
                META,
                text_3(),
            )
            .wrap(),
        );
    }

    for ev in &idea.evidence {
        let strong = ev.strength == "einsatz";
        let ev_id = ev.id.clone();
        let ev_clone = ev.clone();
        let verdict_color = match ev.verdict.as_str() {
            "stuetzt" => minze(),
            "widerspricht" => glut(),
            _ => text_2(),
        };
        let mut item = col()
            .key(format!("evidence-{}", ev.id))
            .w_full()
            .padding(13.0)
            .gap(6.0)
            .radius(14.0)
            .fill(if strong { fill_2() } else { fill_1() })
            .border(1.0, if strong { minze().alpha(0.35) } else { line_strong() });
        if !strong {
            item = item.border_dash(4.0, 4.0);
        }

        let mut head = row()
            .w_full()
            .gap(6.0)
            .center_y()
            .flex_wrap()
            .child(super::lists::capsule(evidence_strength_label(&ev.strength), if strong { minze() } else { text_3() }))
            .child(super::lists::capsule(evidence_verdict_label(&ev.verdict), verdict_color))
            .child(label(evidence_kind_label(&ev.kind), META, text_3()));
        if let Some(v) = &ev.value {
            head = head.child(label(v, MONO, text_1()));
        }
        head = head.child(el().grow(1.0));
        if ev.creator_kind.as_deref() == Some("agent") {
            head = head.child(
                row()
                    .gap(4.0)
                    .center_y()
                    .child(icon(&icons::SPARK, 11.0, strom()))
                    .child(label(ev.creator.as_deref().unwrap_or("agent"), MONO, text_3())),
            );
        }
        if let Some(d) = &ev.occurred_on {
            head = head.child(label(format_short_date(d), META, text_3()));
        }
        head = head
            .child(ghost(&format!("ev-edit-{}", ev.id), "Bearbeiten", None, move |s, tx| {
                s.open_edit_evidence(&ev_clone, tx);
            }).h(24.0).px(8.0))
            .child(round(&format!("ev-rm-{}", ev.id), "Beleg entfernen", &icons::TRASH, move |s, tx| {
                s.submit_idea(
                    "evidence.remove",
                    json!({ "id": ev_id }),
                    Some("Beleg entfernt".into()),
                    true,
                    IdeaAction::Generic,
                    tx,
                );
            }));

        item = item
            .child(head)
            .child(label(&ev.text, BODY, if strong { text_1() } else { text_2() }).wrap());

        if ev.source_label.is_some() || ev.link.is_some() || ev.assumption_statement.is_some() {
            let mut sub = row().w_full().gap(12.0).flex_wrap().center_y();
            if let Some(src) = &ev.source_label {
                sub = sub.child(label(format!("Quelle: {src}"), META, text_3()));
            }
            if let Some(astmt) = &ev.assumption_statement {
                sub = sub.child(label(format!("Annahme: {astmt}"), META, text_3()).max_w(320.0).truncate());
            }
            if let Some(url) = ev.link.clone() {
                sub = sub.child(
                    row()
                        .role("button")
                        .label("Link öffnen")
                        .focusable(true)
                        .press_on_return()
                        .on_press_tx(move |s: &mut State, tx| s.open_url(&url, tx))
                        .child(label("Link öffnen ↗", META_STRONG, strom())),
                );
            }
            item = item.child(sub);
        }
        card = card.child(item);
    }
    card
}

fn notes_and_comments_section(state: &State, idea: &IdeaDetail, draft: &DetailDraft) -> El {
    let data = state.model.data.as_ref();
    let notes_dirty = draft.notes.text.trim() != idea.notes_md.as_deref().unwrap_or("");
    let mut card = tile(col().key("idea-notes").w_full().padding(16.0).gap(12.0).radius(20.0))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("Notizen & Diskussion", TITLE, text_1()).grow(1.0))
                .children(notes_dirty.then(|| {
                    ghost("idea-notes-save", "Notizen speichern", None, |s, tx| {
                        s.save_idea_notes(tx);
                    })
                })),
        )
        .child(
            super::idea_dialogs::multiline_input(
                &draft.notes,
                "idea-notes-input",
                "Notizen",
                "Markdown-Notizen, Links, offene Fragen …",
                76.0,
            )
            .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().notes),
        );

    if !idea.comments.is_empty() {
        let mut list = col().w_full().gap(8.0);
        for c in &idea.comments {
            let author = c
                .author
                .as_deref()
                .and_then(|h| data.and_then(|d| d.actor(None, Some(h))));
            let is_agent = c.author_kind.as_deref() == Some("agent");
            let is_suggestion = c.kind == "suggestion" && c.resolved_at.is_none();
            let cid = c.id.clone();
            let cid_dismiss = c.id.clone();

            let mut item = col()
                .key(format!("idea-comment-{}", c.id))
                .w_full()
                .padding(12.0)
                .gap(6.0)
                .radius(14.0)
                .fill(fill_1())
                .border(1.0, if is_agent { strom().alpha(0.3) } else { line() })
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .children(author.map(|a| avatar(Some(a), 20.0)))
                        .child(label(
                            author.map(|a| a.display()).or(c.author.as_deref()).unwrap_or("Unbekannt"),
                            if is_agent { MONO } else { META_STRONG },
                            text_1(),
                        ))
                        .children(is_suggestion.then(|| super::lists::capsule("Vorschlag", bernstein())))
                        .child(el().grow(1.0))
                        .child(label(format_short_date(&c.created_at), META, text_3())),
                )
                .child(label(&c.body, META, text_2()).wrap());

            if is_suggestion {
                item = item.child(
                    row()
                        .gap(8.0)
                        .pt(4.0)
                        .child(primary_btn(state, &format!("idea-sug-apply-{}", c.id), "Übernehmen", 124.0, move |s, tx| {
                            s.submit_idea(
                                "idea.suggestion.apply",
                                json!({ "id": cid }),
                                Some("Vorschlag übernommen".into()),
                                true,
                                IdeaAction::Generic,
                                tx,
                            );
                        }))
                        .child(ghost(&format!("idea-sug-dismiss-{}", c.id), "Verwerfen", None, move |s, tx| {
                            s.submit_idea(
                                "idea.suggestion.dismiss",
                                json!({ "id": cid_dismiss }),
                                Some("Vorschlag verworfen".into()),
                                false,
                                IdeaAction::Generic,
                                tx,
                            );
                        })),
                );
            }
            list = list.child(item);
        }
        card = card.child(list);
    }

    card.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                input(&draft.comment, "idea-comment-input", "Kommentar", "Kommentar schreiben …")
                    .grow(1.0)
                    .min_w(0.0)
                    .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().comment)
                    .on_submit(|s: &mut State, tx| s.submit_idea_comment(tx)),
            )
            .child(ghost("idea-comment-send", "Senden", None, |s, tx| {
                s.submit_idea_comment(tx);
            })),
    )
}

fn ratings_section(idea: &IdeaDetail) -> El {
    let high_conf_no_proof =
        idea.ratings.averages.sicherheit.unwrap_or(0.0) >= 4.0 && idea.evidence_summary.einsatz == 0;
    let vote_word = if idea.ratings.count == 1 { "Stimme" } else { "Stimmen" };

    let mut card = tile(col().key("idea-ratings").w_full().padding(16.0).gap(12.0).radius(20.0))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("Bewertung", TITLE, text_1()).grow(1.0))
                .child(label(format!("{} {vote_word}", idea.ratings.count), META, text_3())),
        );

    for (field, caption, avg) in [
        ("wert", "Wert", idea.ratings.averages.wert),
        ("aufwand", "Aufwand", idea.ratings.averages.aufwand),
        ("sicherheit", "Sicherheit", idea.ratings.averages.sicherheit),
    ] {
        let mine = idea.ratings.my_rating.as_ref().map(|r| match field {
            "wert" => r.wert,
            "aufwand" => r.aufwand,
            _ => r.sicherheit,
        });
        let mut btns = row().w_full().gap(6.0);
        for n in 1u8..=5 {
            let active = mine == Some(n);
            btns = btns.child(
                el().key(format!("rate-{field}-{n}"))
                    .role("button")
                    .label(format!("{caption} {n}"))
                    .a11y_selected(active)
                    .focusable(true)
                    .press_on_return()
                    .grow(1.0)
                    .h(32.0)
                    .center()
                    .radius(10.0)
                    .fill(if active { strom().alpha(0.26) } else { fill_1() })
                    .border(1.0, if active { strom().alpha(0.6) } else { line() })
                    .hover_fill(fill_2())
                    .on_press_tx(move |s: &mut State, tx| s.set_idea_rating(field, n, tx))
                    .child(label(n.to_string(), MONO, if active { text_1() } else { text_2() })),
            );
        }
        card = card.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(label(caption, META_STRONG, text_1()).grow(1.0))
                        .child(label(avg.map_or("–".into(), |v| format!("Ø {v:.1}")), MONO, text_2())),
                )
                .child(btns),
        );
    }

    let mut proof_box = col()
        .w_full()
        .padding(12.0)
        .gap(4.0)
        .radius(14.0)
        .fill(if high_conf_no_proof { bernstein().alpha(0.13) } else { fill_1() })
        .border(1.0, if high_conf_no_proof { bernstein().alpha(0.4) } else { line() })
        .child(label("Was die Belege sagen", META_STRONG, text_1()))
        .child(
            row()
                .gap(6.0)
                .flex_wrap()
                .child(label(format!("{} Einsatz", idea.evidence_summary.einsatz), META_STRONG, minze()))
                .child(label(format!("· {} Meinung", idea.evidence_summary.meinung), META, text_2()))
                .child(label(format!("· {} stützen", idea.evidence_summary.supports), META, text_2()))
                .children((idea.evidence_summary.contradicts > 0).then(|| {
                    label(format!("· {} widersprechen", idea.evidence_summary.contradicts), META, hex("#ffb7a3"))
                })),
        );
    if high_conf_no_proof {
        proof_box = proof_box.child(
            label("Hohe gefühlte Sicherheit, aber noch kein Einsatz-Beleg.", META, bernstein()).wrap(),
        );
    }
    card.child(proof_box)
}

fn tasks_section(idea: &IdeaDetail) -> El {
    let num = idea.num;
    let mut card = tile(col().key("idea-tasks").w_full().padding(16.0).gap(10.0).radius(20.0))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(label(format!("Aufgaben ({})", idea.tasks.len()), TITLE, text_1()).grow(1.0))
                .child(ghost("idea-promote-task", "Aufgabe daraus machen", None, move |s, tx| {
                    s.submit_idea(
                        "idea.promote",
                        json!({ "id": num, "to": "task" }),
                        Some(format!("Aufgabe aus I-{num} angelegt")),
                        false,
                        IdeaAction::PromoteTask,
                        tx,
                    );
                })),
        );

    if idea.tasks.is_empty() {
        return card.child(
            label(
                "Noch keine Aufgaben verknüpft. Experimente legen ihre Schritte automatisch hier an.",
                META,
                text_3(),
            )
            .wrap(),
        );
    }

    for t in &idea.tasks {
        let tnum = t.num;
        let fake = crate::api::Task {
            status: t.status,
            assignee_kind: t.assignee_kind.clone(),
            ..Default::default()
        };
        card = card.child(
            row()
                .key(format!("idea-task-{tnum}"))
                .role("button")
                .label(&t.title)
                .focusable(true)
                .press_on_return()
                .w_full()
                .h(34.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(10.0)
                .hover_fill(fill_2())
                .on_press_tx(move |s: &mut State, tx| s.open_task(tnum, tx))
                .child(ring(&fake, 15.0, false))
                .child(label(&t.title, META, text_1()).grow(1.0).min_w(0.0).truncate())
                .child(label(format!("Z-{tnum} · {}", t.status.label()), MONO, text_3())),
        );
    }
    card
}

fn links_section(state: &State, bundle: &IdeaDetailBundle, draft: &DetailDraft) -> El {
    let self_ref = format!("idea:{}", bundle.detail.id);
    let mut card = tile(col().key("idea-links").w_full().padding(16.0).gap(10.0).radius(20.0))
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(format!("Verknüpfungen ({})", bundle.links.len()), TITLE, text_1()).grow(1.0))
                .child(ghost("idea-link-toggle", "Verknüpfen", Some(&icons::PLUS), |s, tx| {
                    if let Some(d) = &mut s.ideas.detail_draft {
                        d.link_open = !d.link_open;
                    }
                    tx.focus("idea-link-label", true);
                })),
        );

    if draft.link_open {
        let mut targets: Vec<(String, String)> = Vec::new();
        if let Some(data) = &state.model.data {
            for p in &data.projects {
                targets.push((format!("project:{}", p.slug), format!("Projekt: {}", p.name)));
            }
        }
        for other in state.ideas.active_ideas() {
            if other.id != bundle.detail.id {
                targets.push((
                    format!("idea:{}", other.id),
                    format!("I-{} · {}", other.num, other.title.chars().take(28).collect::<String>()),
                ));
            }
        }
        let target_ids: Vec<String> = targets.iter().map(|(id, _)| id.clone()).collect();
        let cur_label = draft
            .link_target
            .as_deref()
            .and_then(|t| targets.iter().find(|(id, _)| id == t))
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| "Ziel wählen …".into());

        card = card.child(
            col()
                .key("idea-link-form")
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .radius(14.0)
                .fill(fill_1())
                .border(1.0, line_strong())
                .child(ghost("idea-link-target", &cur_label, Some(&icons::LINK), move |s, _| {
                    if let Some(d) = &mut s.ideas.detail_draft {
                        d.link_target = cycle_opt(d.link_target.as_deref(), &target_ids);
                    }
                }))
                .child(
                    input(&draft.link_label, "idea-link-label", "Beziehung", "z. B. baut auf, teilt Zielgruppe")
                        .max_len(60)
                        .on_edit(|s: &mut State| &mut s.ideas.detail_draft.as_mut().unwrap().link_label)
                        .on_submit(|s: &mut State, tx| s.submit_idea_link(tx)),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .justify_end()
                        .child(ghost("idea-link-cancel", "Abbrechen", None, |s, _| {
                            if let Some(d) = &mut s.ideas.detail_draft {
                                d.link_open = false;
                            }
                        }))
                        .child(ghost("idea-link-submit", "Speichern", None, |s, tx| {
                            s.submit_idea_link(tx);
                        })),
                ),
        );
    }

    if bundle.links.is_empty() && !draft.link_open {
        return card.child(label("Noch keine Verbindungen zu Projekten oder anderen Ideen.", META, text_3()).wrap());
    }

    for link in &bundle.links {
        let other = if link.from == self_ref { &link.to } else { &link.from };
        let (other_label, open_project, open_idea_num) = resolve_portfolio_ref(state, other);
        let lid = link.id.clone();

        let mut row_btn = row()
            .grow(1.0)
            .min_w(0.0)
            .gap(6.0)
            .center_y()
            .child(icon(&icons::LINK, 13.0, text_3()))
            .child(label(&link.label, META, text_2()))
            .child(label(other_label, META_STRONG, text_1()).truncate());
        if let Some(slug) = open_project {
            row_btn = row_btn
                .role("button")
                .label(format!("Projekt {slug} öffnen"))
                .focusable(true)
                .press_on_return()
                .on_press_tx(move |s: &mut State, tx| s.show_project(&slug, tx));
        } else if let Some(num) = open_idea_num {
            row_btn = row_btn
                .role("button")
                .label(format!("Idee I-{num} öffnen"))
                .focusable(true)
                .press_on_return()
                .on_press_tx(move |s: &mut State, tx| s.open_idea(num, tx));
        }

        card = card.child(
            row()
                .key(format!("idea-link-{}", link.id))
                .w_full()
                .h(34.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(10.0)
                .hover_fill(fill_1())
                .child(row_btn)
                .child(round(&format!("idea-link-rm-{}", link.id), "Verbindung entfernen", &icons::CLOSE, move |s, tx| {
                    s.submit_idea(
                        "link.remove",
                        json!({ "id": lid }),
                        Some("Verbindung entfernt".into()),
                        true,
                        IdeaAction::Generic,
                        tx,
                    );
                })),
        );
    }
    card
}

fn resolve_portfolio_ref(state: &State, target: &str) -> (String, Option<String>, Option<u32>) {
    if let Some(slug) = target.strip_prefix("project:") {
        let name = state
            .model
            .data
            .as_ref()
            .and_then(|d| d.projects.iter().find(|p| p.slug == slug))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| slug.to_owned());
        return (name, Some(slug.to_owned()), None);
    }
    if let Some(id) = target.strip_prefix("idea:") {
        if let Some(item) = state.ideas.all_ideas().iter().find(|i| i.id == id) {
            return (format!("I-{} · {}", item.num, item.title), None, Some(item.num));
        }
    }
    (target.to_owned(), None, None)
}

fn mode_pill(
    key: &str,
    caption: &str,
    active: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut b = row()
        .key(key)
        .role("button")
        .label(caption)
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .h(26.0)
        .px(10.0)
        .center_y()
        .radius(999.0)
        .on_press_tx(press)
        .child(label(caption, META_STRONG, if active { text_1() } else { text_2() }));
    if active {
        b = lit(b.fill(Color::WHITE.alpha(0.08)));
    }
    b
}

fn cycle_str(cur: &str, list: &[&'static str]) -> &'static str {
    let idx = list.iter().position(|x| *x == cur).unwrap_or(0);
    list[(idx + 1) % list.len()]
}

fn cycle_opt(cur: Option<&str>, list: &[String]) -> Option<String> {
    if list.is_empty() {
        return None;
    }
    match cur {
        None => Some(list[0].clone()),
        Some(c) => {
            let idx = list.iter().position(|x| x == c);
            match idx {
                Some(i) if i + 1 < list.len() => Some(list[i + 1].clone()),
                _ => None,
            }
        }
    }
}
