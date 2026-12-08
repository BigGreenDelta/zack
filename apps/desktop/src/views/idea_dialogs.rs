use super::*;
use crate::{
    api::ideas::{
        DECISION_REASONS, decision_reason_label, find_similar, playbook_assignee_label,
        stage_label,
    },
    ideas::{
        ConcludeExpDraft, DecisionDraft, ExpDialogMode, PlaybookDraft, PlaybookStepDraft,
        QuickIdeaDraft, RoundDialogDraft, StartDraftConfirm, StartExpDraft,
        apply_playbook_to_draft, stage_tone_color,
    },
};
use rune::ScrollSpec;

pub fn overlays(state: &State, look: Look, size: (f32, f32)) -> Vec<El> {
    let mut out = Vec::new();
    if let Some(draft) = &state.ideas.quick {
        out.push(quick_idea_dialog(state, draft, look, size));
    }
    if let Some(draft) = &state.ideas.decision {
        out.push(decision_dialog(state, draft, look, size));
    }
    if let Some(draft) = &state.ideas.start_exp {
        out.push(start_experiment_dialog(state, draft, look, size));
    }
    if let Some(draft) = &state.ideas.start_draft_confirm {
        out.push(start_draft_confirm_dialog(state, draft, look, size));
    }
    if let Some(draft) = &state.ideas.conclude_exp {
        out.push(conclude_experiment_dialog(state, draft, look, size));
    }
    if let Some(draft) = &state.ideas.round_dialog {
        out.push(round_dialog(state, draft, look, size));
    }
    if let Some(draft) = &state.ideas.playbook_dialog {
        out.push(playbook_dialog(state, draft, look, size));
    }
    if let Some((_, num, title)) = &state.ideas.archive_confirm {
        out.push(archive_confirm_dialog(state, *num, title, look, size));
    }
    out
}

pub fn multiline_input(value: &TextEdit, key: &str, caption: &str, hint: &str, min_h: f32) -> El {
    well(
        text_input(value, BODY)
            .key(key)
            .label(caption)
            .return_inserts_newline(true)
            .w_full()
            .min_h(min_h)
            .px(13.0)
            .py(10.0)
            .radius(12.0)
            .color(text_1()),
    )
    .placeholder(hint, text_3())
}

pub fn dialog_shell(
    key: &str,
    title: &str,
    description: Option<&str>,
    width: f32,
    size: (f32, f32),
    look: Look,
    body: El,
) -> El {
    let w = (size.0 - 28.0).clamp(320.0, width);
    let max_h = (size.1 - 48.0).clamp(280.0, 740.0);
    let mut head = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(label(title, PANEL, text_1()).wrap());
    if let Some(desc) = description {
        head = head.child(label(desc, META, text_2()).wrap());
    }
    let sheet = theme::sheet(
        col()
            .key(key)
            .role("dialog")
            .label(title)
            .w(w)
            .max_h(max_h)
            .min_h(0.0)
            .padding(22.0)
            .gap(14.0)
            .radius(24.0)
            .modal_trap(),
        look.blur,
    )
    .child(
        row()
            .w_full()
            .gap(10.0)
            .items_start()
            .child(head)
            .child(round(
                &format!("{key}-close"),
                "Schließen",
                &icons::CLOSE,
                |s, tx| {
                    s.close_idea_dialogs(tx);
                },
            )),
    )
    .child(
        col()
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(ScrollSpec { stick_bottom: false })
            .child(body),
    );
    sheets::scrim(&format!("{key}-overlay"), look).child(
        col()
            .pin(Some(14.0), Some(20.0), Some(14.0), Some(20.0))
            .center()
            .child(sheets::rise(sheet, look, 18.0)),
    )
}

fn error_line(err: Option<&str>) -> Option<El> {
    let msg = err?;
    Some(
        row()
            .key("idea-dialog-error")
            .role("status")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(bead(glut(), 7.0))
            .child(label(msg, META, hex("#ffb59e")).wrap().grow(1.0).min_w(0.0)),
    )
}

fn segment_btn(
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
        .hover_fill(fill_1())
        .press_scale(0.97)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(press)
        .child(label(caption, META_STRONG, if active { text_1() } else { text_2() }));
    if active {
        btn = lit(btn.fill(Color::WHITE.alpha(0.08)));
    }
    btn
}

fn danger_btn(key: &str, caption: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .h(34.0)
        .px(14.0)
        .center_y()
        .radius(999.0)
        .fill(glut().alpha(0.18))
        .border(1.0, glut().alpha(0.55))
        .hover_fill(glut().alpha(0.28))
        .press_scale(0.965)
        .focus_ring(2.0, 2.0, glut().alpha(0.8))
        .on_press_tx(press)
        .child(label(caption, META_STRONG, hex("#ffb59e")))
}

fn quick_idea_dialog(state: &State, draft: &QuickIdeaDraft, look: Look, size: (f32, f32)) -> El {
    let similar = find_similar(&draft.title.text, state.ideas.all_ideas());
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            input(&draft.title, "quick-idea-title", "Idee", "Idee in einem Satz …")
                .max_len(140)
                .on_edit(|s: &mut State| &mut s.ideas.quick.as_mut().unwrap().title)
                .on_submit(|s: &mut State, tx| s.submit_quick_idea(true, tx)),
        )
        .child(
            multiline_input(
                &draft.summary,
                "quick-idea-summary",
                "Kurzbeschreibung",
                "Wer hat welches Problem? (optional, 1–2 Sätze)",
                72.0,
            )
            .max_len(600)
            .on_edit(|s: &mut State| &mut s.ideas.quick.as_mut().unwrap().summary),
        );
    if !similar.is_empty() {
        let mut list = col().w_full().gap(4.0);
        for item in similar {
            let num = item.num;
            let color = stage_tone_color(&item.stage);
            list = list.child(
                row()
                    .key(format!("quick-similar-{num}"))
                    .role("button")
                    .label(&item.title)
                    .focusable(true)
                    .press_on_return()
                    .w_full()
                    .h(32.0)
                    .px(10.0)
                    .gap(8.0)
                    .center_y()
                    .radius(10.0)
                    .hover_fill(fill_2())
                    .on_press_tx(move |s: &mut State, tx| {
                        s.ideas.quick = None;
                        s.open_idea(num, tx);
                    })
                    .child(label(format!("I-{num}"), MONO, text_3()))
                    .child(label(&item.title, META, text_1()).grow(1.0).min_w(0.0).truncate())
                    .child(super::lists::capsule(stage_label(&item.stage), color)),
            );
        }
        body = body.child(
            tile(col().w_full().padding(12.0).gap(6.0).radius(14.0))
                .child(label("Ähnliche Ideen bereits vorhanden", EYEBROW, text_3()))
                .child(list),
        );
    }
    body = body.children(error_line(draft.error.as_deref())).child(
        row()
            .w_full()
            .pt(4.0)
            .gap(8.0)
            .center_y()
            .child(shortcut(&format!("{} ↵", theme::mod_key()), "Nächste"))
            .child(el().grow(1.0))
            .child(ghost("quick-idea-cancel", "Abbrechen", None, |s, tx| {
                s.close_idea_dialogs(tx);
            }))
            .child(ghost("quick-idea-next", "Speichern & nächste", None, |s, tx| {
                s.submit_quick_idea(false, tx);
            }))
            .child(primary(state, "quick-idea-submit", "Festhalten", 122.0, |s, tx| {
                s.submit_quick_idea(true, tx);
            })),
    );
    dialog_shell(
        "quick-idea-dialog",
        "Idee festhalten",
        Some("Titel reicht für den Anfang. Alles Weitere füllst du später aus."),
        560.0,
        size,
        look,
        body,
    )
}

fn decision_dialog(state: &State, draft: &DecisionDraft, look: Look, size: (f32, f32)) -> El {
    let tabs = row()
        .padding(3.0)
        .gap(3.0)
        .radius(999.0)
        .fill(shade(0.32))
        .border(1.0, line())
        .child(segment_btn("dec-bauen", "Bauen", draft.decision == "bauen", |s, _| {
            if let Some(d) = &mut s.ideas.decision {
                d.decision = "bauen";
                d.reason = "anderes";
                d.error = None;
            }
        }))
        .child(segment_btn("dec-geparkt", "Parken", draft.decision == "geparkt", |s, _| {
            if let Some(d) = &mut s.ideas.decision {
                d.decision = "geparkt";
                if d.reason == "anderes" {
                    d.reason = "kein_akutes_problem";
                }
                d.error = None;
            }
        }))
        .child(segment_btn("dec-verworfen", "Verwerfen", draft.decision == "verworfen", |s, _| {
            if let Some(d) = &mut s.ideas.decision {
                d.decision = "verworfen";
                if d.reason == "anderes" {
                    d.reason = "kein_akutes_problem";
                }
                d.error = None;
            }
        }));

    let mut body = col().w_full().gap(12.0).child(row().child(tabs));

    // Reason chips
    let mut reasons = row().w_full().gap(6.0).flex_wrap();
    for &(code, caption) in DECISION_REASONS {
        let active = draft.reason == code;
        reasons = reasons.child(segment_btn(
            &format!("dec-reason-{code}"),
            caption,
            active,
            move |s, _| {
                if let Some(d) = &mut s.ideas.decision {
                    d.reason = code;
                }
            },
        ));
    }

    if draft.decision == "bauen" {
        let checked = draft.create_project;
        body = body.child(
            row()
                .key("dec-create-project")
                .role("button")
                .label("Direkt ein Projekt anlegen oder verknüpfen")
                .focusable(true)
                .press_on_return()
                .w_full()
                .gap(10.0)
                .center_y()
                .padding(8.0)
                .radius(12.0)
                .hover_fill(fill_1())
                .on_press_tx(|s: &mut State, _| {
                    if let Some(d) = &mut s.ideas.decision {
                        d.create_project = !d.create_project;
                    }
                })
                .child(
                    el().size(18.0, 18.0)
                        .radius(5.0)
                        .center()
                        .fill(if checked { strom().alpha(0.35) } else { fill_1() })
                        .border(1.2, if checked { strom() } else { line_strong() })
                        .children(checked.then(|| icon(&icons::CHECK, 12.0, text_1()))),
                )
                .child(
                    label(
                        "Direkt ein Projekt anlegen (oder verknüpfen) und offene Aufgaben übernehmen",
                        META,
                        text_1(),
                    )
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
                ),
        );
        if checked {
            let mut proj_chips = row().w_full().gap(6.0).flex_wrap().child(segment_btn(
                "dec-proj-new",
                "Neues Produkt-Projekt",
                draft.existing_project.is_none(),
                |s, _| {
                    if let Some(d) = &mut s.ideas.decision {
                        d.existing_project = None;
                    }
                },
            ));
            if let Some(data) = &state.model.data {
                for p in &data.projects {
                    let slug = p.slug.clone();
                    let active = draft.existing_project.as_deref() == Some(p.slug.as_str());
                    proj_chips = proj_chips.child(segment_btn(
                        &format!("dec-proj-{}", p.slug),
                        &p.name,
                        active,
                        move |s, _| {
                            if let Some(d) = &mut s.ideas.decision {
                                d.existing_project = Some(slug.clone());
                            }
                        },
                    ));
                }
            }
            let mut box_el = tile(col().w_full().padding(12.0).gap(10.0).radius(14.0))
                .child(label("Projekt zuordnen", EYEBROW, text_3()))
                .child(proj_chips);
            if draft.existing_project.is_none() {
                box_el = box_el
                    .child(label("Projektname", EYEBROW, text_3()))
                    .child(
                        input(&draft.project_name, "dec-project-name", "Projektname", "Name des Projekts")
                            .on_edit(|s: &mut State| &mut s.ideas.decision.as_mut().unwrap().project_name),
                    );
            }
            body = body.child(box_el);
        }
        body = body
            .child(label("Grund", EYEBROW, text_3()))
            .child(reasons)
            .child(label("Notiz zur Entscheidung (optional)", EYEBROW, text_3()))
            .child(
                multiline_input(
                    &draft.learning,
                    "decision-learning",
                    "Notiz zur Entscheidung",
                    "Welche Belege haben den Ausschlag gegeben?",
                    64.0,
                )
                .on_edit(|s: &mut State| &mut s.ideas.decision.as_mut().unwrap().learning),
            );
    } else {
        body = body
            .child(
                label(
                    "Das Entscheidungsprotokoll bewahrt euer Wissen, damit tote Ideen nicht in sechs Monaten neu diskutiert werden.",
                    META,
                    text_2(),
                )
                .wrap(),
            )
            .child(label(format!("Grund · {}", decision_reason_label(draft.reason)), EYEBROW, text_3()))
            .child(reasons)
            .child(label("Welche Annahme ist gescheitert + Zahlen (optional)", EYEBROW, text_3()))
            .child(
                multiline_input(
                    &draft.failed_assumption,
                    "decision-failed",
                    "Gescheiterte Annahme",
                    "z. B. 0 von 12 Kanzleien wollten 200 €/Monat zahlen; CTR lag bei 0,8 %.",
                    60.0,
                )
                .on_edit(|s: &mut State| &mut s.ideas.decision.as_mut().unwrap().failed_assumption),
            )
            .child(label("Was haben wir gelernt / was lässt sich wiederverwenden? *", EYEBROW, text_3()))
            .child(
                multiline_input(
                    &draft.learning,
                    "decision-learning",
                    "Erkenntnis",
                    "Kurz und ehrlich in 1–2 Sätzen.",
                    68.0,
                )
                .on_edit(|s: &mut State| &mut s.ideas.decision.as_mut().unwrap().learning),
            );
        if draft.decision == "geparkt" {
            body = body.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(6.0)
                            .child(label("Wieder ansehen, wenn … *", EYEBROW, text_3()))
                            .child(
                                input(
                                    &draft.revisit_trigger,
                                    "decision-revisit-trigger",
                                    "Auslöser",
                                    "z. B. die Schnittstelle öffentlich ist",
                                )
                                .on_edit(|s: &mut State| {
                                    &mut s.ideas.decision.as_mut().unwrap().revisit_trigger
                                }),
                            ),
                    )
                    .child(
                        col()
                            .w(165.0)
                            .gap(6.0)
                            .child(label("Wiedervorlage (optional)", EYEBROW, text_3()))
                            .child(
                                input(
                                    &draft.revisit_on,
                                    "decision-revisit-on",
                                    "Datum",
                                    "JJJJ-MM-TT",
                                )
                                .on_edit(|s: &mut State| {
                                    &mut s.ideas.decision.as_mut().unwrap().revisit_on
                                }),
                            ),
                    ),
            );
        }
    }

    let submit_el = match draft.decision {
        "bauen" => primary(
            state,
            "decision-submit",
            if draft.create_project { "Bauen & Projekt starten" } else { "Auf Bauen setzen" },
            if draft.create_project { 210.0 } else { 156.0 },
            |s, tx| s.submit_decision(tx),
        ),
        "verworfen" => danger_btn("decision-submit", "Idee verwerfen", |s, tx| s.submit_decision(tx)),
        _ => primary(state, "decision-submit", "Idee parken", 128.0, |s, tx| s.submit_decision(tx)),
    };

    body = body.children(error_line(draft.error.as_deref())).child(
        row()
            .w_full()
            .pt(6.0)
            .gap(8.0)
            .justify_end()
            .center_y()
            .child(ghost("decision-cancel", "Abbrechen", None, |s, tx| {
                s.close_idea_dialogs(tx);
            }))
            .child(submit_el),
    );

    dialog_shell(
        "decision-dialog",
        &format!("I-{} entscheiden", draft.num),
        Some(&draft.title),
        580.0,
        size,
        look,
        body,
    )
}

fn start_experiment_dialog(state: &State, draft: &StartExpDraft, look: Look, size: (f32, f32)) -> El {
    let dialog_title = match &draft.mode {
        ExpDialogMode::EditExisting { .. } => "Experiment bearbeiten",
        ExpDialogMode::CreateDraft => "Eigenes Experiment anlegen",
        _ => "Experiment aus Vorlage starten",
    };
    let desc = format!("I-{} · {}", draft.idea_num, draft.idea_title);

    if matches!(draft.mode, ExpDialogMode::PickPlaybook) {
        let suggested_slug = state
            .ideas
            .current_detail()
            .and_then(|b| b.detail.suggested_next_step.playbook.as_deref());
        let mut list = col().w_full().gap(8.0);
        for pb in state.ideas.playbooks() {
            let picked = pb.clone();
            let is_suggested = suggested_slug == Some(pb.slug.as_str());
            let mut card = tile(
                col()
                    .key(format!("pick-pb-{}", pb.slug))
                    .role("button")
                    .label(&pb.name)
                    .focusable(true)
                    .press_on_return()
                    .w_full()
                    .padding(13.0)
                    .gap(6.0)
                    .radius(14.0),
            )
            .hover_border(line_strong())
            .press_scale(0.985)
            .on_press_tx(move |s: &mut State, tx| {
                if let Some(d) = &mut s.ideas.start_exp {
                    apply_playbook_to_draft(d, picked.clone());
                }
                tx.focus("exp-hypothesis", true);
            })
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(label(&pb.name, STRONG, text_1()).grow(1.0).min_w(0.0).truncate())
                    .child(label(&pb.duration_label, MONO, text_3())),
            )
            .child(label(&pb.when_to_use, META, text_2()).wrap())
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(label(format!("{} Schritte", pb.steps.len()), META, text_3()))
                    .children(is_suggested.then(|| super::lists::capsule("Empfohlen", minze())))
                    .children(pb.notice.as_ref().map(|_| super::lists::capsule("UWG-Hinweis", bernstein()))),
            );
            if is_suggested {
                card = card.border(1.0, strom().alpha(0.55));
            }
            list = list.child(card);
        }
        let body = col()
            .w_full()
            .gap(12.0)
            .child(
                label(
                    "Schritt 1 von 2: Vorlage wählen. Jede Vorlage legt konkrete Aufgaben mit Fälligkeiten an.",
                    META,
                    text_2(),
                )
                .wrap(),
            )
            .child(list)
            .child(
                row()
                    .w_full()
                    .pt(6.0)
                    .gap(8.0)
                    .center_y()
                    .child(ghost("exp-custom-draft", "Ohne Vorlage (Entwurf)", None, |s, tx| {
                        if let Some(d) = &mut s.ideas.start_exp {
                            d.mode = ExpDialogMode::CreateDraft;
                            d.error = None;
                        }
                        tx.focus("exp-title", true);
                    }))
                    .child(el().grow(1.0))
                    .child(ghost("exp-pick-close", "Schließen", None, |s, tx| {
                        s.close_idea_dialogs(tx);
                    })),
            );
        return dialog_shell("start-exp-dialog", dialog_title, Some(&desc), 660.0, size, look, body);
    }

    let mut body = col().w_full().gap(12.0);
    if let ExpDialogMode::StartPlaybook(pb) = &draft.mode {
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(super::lists::capsule(&pb.name, text_1()))
                .child(label(&pb.duration_label, MONO, text_3()))
                .child(el().grow(1.0))
                .child(ghost("exp-other-pb", "Andere Vorlage", None, |s, _| {
                    if let Some(d) = &mut s.ideas.start_exp {
                        d.mode = ExpDialogMode::PickPlaybook;
                    }
                })),
        );
        if pb.slug == "prototyp-48h" && draft.prototype_warning {
            let checked = draft.override_warning;
            body = body.child(
                col()
                    .w_full()
                    .padding(14.0)
                    .gap(8.0)
                    .radius(14.0)
                    .fill(bernstein().alpha(0.12))
                    .border(1.0, bernstein().alpha(0.45))
                    .child(label("Erst prüfen, ob es jemand will?", STRONG, bernstein()))
                    .child(
                        label(
                            "Für diese Idee gibt es noch keinen stützenden Beleg zu einer „Wollen sie es?“-Annahme und die riskanteste Annahme ist nicht technisch. Ein 48-Stunden-Prototyp ist schnell gebaut – aber oft teurer als 5 Gespräche.",
                            META,
                            text_2(),
                        )
                        .wrap(),
                    )
                    .child(
                        row()
                            .key("exp-override-warning")
                            .role("button")
                            .label("Verstanden, trotzdem mit dem Prototyp starten")
                            .focusable(true)
                            .press_on_return()
                            .gap(8.0)
                            .center_y()
                            .on_press_tx(|s: &mut State, _| {
                                if let Some(d) = &mut s.ideas.start_exp {
                                    d.override_warning = !d.override_warning;
                                }
                            })
                            .child(
                                el().size(18.0, 18.0)
                                    .radius(5.0)
                                    .center()
                                    .fill(if checked { bernstein().alpha(0.35) } else { fill_1() })
                                    .border(1.2, bernstein())
                                    .children(checked.then(|| icon(&icons::CHECK, 12.0, text_1()))),
                            )
                            .child(label("Verstanden, trotzdem mit dem Prototyp starten", META_STRONG, text_1())),
                    ),
            );
        }
        if let Some(notice) = &pb.notice {
            body = body.child(
                el().w_full()
                    .padding(12.0)
                    .radius(12.0)
                    .fill(fill_1())
                    .border(1.0, bernstein().alpha(0.3))
                    .child(label(notice, META, text_2()).wrap()),
            );
        }
    }

    if matches!(draft.mode, ExpDialogMode::CreateDraft | ExpDialogMode::EditExisting { .. }) {
        body = body
            .child(label("Titel", EYEBROW, text_3()))
            .child(
                input(&draft.title, "exp-title", "Titel", "Name des Experiments")
                    .on_edit(|s: &mut State| &mut s.ideas.start_exp.as_mut().unwrap().title),
            );
    }

    body = body
        .child(label("Hypothese („Mindestens X % von Y tun Z“)", EYEBROW, text_3()))
        .child(
            multiline_input(&draft.hypothesis, "exp-hypothesis", "Hypothese", "Mindestens X % von Y tun Z", 62.0)
                .on_edit(|s: &mut State| &mut s.ideas.start_exp.as_mut().unwrap().hypothesis),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(label("Messgröße", EYEBROW, text_3()))
                        .child(
                            input(&draft.metric, "exp-metric", "Messgröße", "Was wird gemessen?")
                                .on_edit(|s: &mut State| &mut s.ideas.start_exp.as_mut().unwrap().metric),
                        ),
                )
                .child(
                    col()
                        .w(165.0)
                        .gap(6.0)
                        .child(label("Zeitbox bis", EYEBROW, text_3()))
                        .child(
                            input(&draft.due_on, "exp-due", "Zeitbox bis", "JJJJ-MM-TT")
                                .on_edit(|s: &mut State| &mut s.ideas.start_exp.as_mut().unwrap().due_on),
                        ),
                ),
        )
        .child(label("Erfolgsschwelle (wird beim Start festgeschrieben)", EYEBROW, text_3()))
        .child(
            input(&draft.threshold, "exp-threshold", "Erfolgsschwelle", "z. B. >= 5 % bei 250 Besuchern")
                .on_edit(|s: &mut State| &mut s.ideas.start_exp.as_mut().unwrap().threshold),
        );

    if let ExpDialogMode::EditExisting { running: true, initial_threshold, .. } = &draft.mode {
        if draft.threshold.text.trim() != initial_threshold {
            body = body
                .child(label("Grund für Schwellenänderung (wird protokolliert)", EYEBROW, bernstein()))
                .child(
                    input(
                        &draft.threshold_reason,
                        "exp-threshold-reason",
                        "Änderungsgrund",
                        "Warum wird die Schwelle nach Start angepasst?",
                    )
                    .on_edit(|s: &mut State| &mut s.ideas.start_exp.as_mut().unwrap().threshold_reason),
                );
        }
    }

    // Open assumptions checklist
    if let Some(bundle) = state.ideas.current_detail() {
        let open_ass: Vec<_> = bundle
            .detail
            .assumptions
            .iter()
            .filter(|a| a.state == "offen" || a.state == "wird_geprueft")
            .collect();
        if !open_ass.is_empty() {
            let mut list = col().w_full().gap(6.0);
            for a in open_ass {
                let aid = a.id.clone();
                let checked = draft.assumption_ids.contains(&a.id);
                list = list.child(
                    tile(
                        row()
                            .key(format!("exp-ass-{}", a.id))
                            .role("button")
                            .label(&a.statement)
                            .focusable(true)
                            .press_on_return()
                            .w_full()
                            .padding(10.0)
                            .gap(10.0)
                            .center_y()
                            .radius(12.0),
                    )
                    .on_press_tx(move |s: &mut State, _| {
                        if let Some(d) = &mut s.ideas.start_exp {
                            if let Some(pos) = d.assumption_ids.iter().position(|id| id == &aid) {
                                d.assumption_ids.remove(pos);
                            } else {
                                d.assumption_ids.push(aid.clone());
                            }
                        }
                    })
                    .child(
                        el().size(18.0, 18.0)
                            .radius(5.0)
                            .center()
                            .fill(if checked { strom().alpha(0.35) } else { fill_1() })
                            .border(1.2, if checked { strom() } else { line_strong() })
                            .children(checked.then(|| icon(&icons::CHECK, 12.0, text_1()))),
                    )
                    .child(label(&a.statement, META, text_1()).wrap().grow(1.0).min_w(0.0))
                    .children(a.is_riskiest.then(|| super::lists::capsule("Riskanteste", glut()))),
                );
            }
            body = body
                .child(label("Geprüfte Annahmen", EYEBROW, text_3()))
                .child(list);
        }
    }

    if let ExpDialogMode::StartPlaybook(pb) = &draft.mode {
        let mut steps_el = col().w_full().gap(4.0);
        for s in &pb.steps {
            steps_el = steps_el.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(label(format!("+{}T", s.day_offset), MONO, text_3()))
                    .child(label(&s.title, META, text_1()).grow(1.0).min_w(0.0).wrap())
                    .child(label(playbook_assignee_label(&s.default_assignee), META, text_3())),
            );
        }
        body = body.child(
            tile(col().w_full().padding(12.0).gap(6.0).radius(14.0))
                .child(label(format!("Aufgaben, die angelegt werden ({})", pb.steps.len()), EYEBROW, text_3()))
                .child(steps_el),
        );
    }

    body = body.children(error_line(draft.error.as_deref()));

    let footer = match &draft.mode {
        ExpDialogMode::EditExisting { .. } => row()
            .w_full()
            .pt(6.0)
            .gap(8.0)
            .justify_end()
            .center_y()
            .child(ghost("exp-cancel", "Abbrechen", None, |s, tx| {
                s.close_idea_dialogs(tx);
            }))
            .child(primary(state, "exp-save", "Speichern", 120.0, |s, tx| {
                s.submit_experiment_dialog(false, tx);
            })),
        _ => row()
            .w_full()
            .pt(6.0)
            .gap(8.0)
            .justify_end()
            .center_y()
            .child(ghost("exp-cancel", "Abbrechen", None, |s, tx| {
                s.close_idea_dialogs(tx);
            }))
            .child(ghost("exp-draft-save", "Als Entwurf speichern", None, |s, tx| {
                s.submit_experiment_dialog(false, tx);
            }))
            .child(primary(state, "exp-start-submit", "Experiment starten", 168.0, |s, tx| {
                s.submit_experiment_dialog(true, tx);
            })),
    };
    body = body.child(footer);

    dialog_shell("start-exp-dialog", dialog_title, Some(&desc), 660.0, size, look, body)
}

fn conclude_experiment_dialog(
    state: &State,
    draft: &ConcludeExpDraft,
    look: Look,
    size: (f32, f32),
) -> El {
    let mut summary_card = tile(col().w_full().padding(12.0).gap(6.0).radius(14.0))
        .child(label(&draft.hypothesis, META, text_2()).wrap())
        .child(label(format!("Schwelle: {}", draft.threshold), META_STRONG, text_1()).wrap());
    if let Some(init) = &draft.initial_threshold {
        if init != &draft.threshold {
            summary_card = summary_card.child(
                label(format!("Ursprüngliche Schwelle beim Start: {init}"), META, bernstein()).wrap(),
            );
        }
    }
    let outcomes = row()
        .padding(3.0)
        .gap(3.0)
        .radius(999.0)
        .fill(shade(0.32))
        .border(1.0, line())
        .child(segment_btn("out-bestanden", "Bestanden", draft.outcome == "bestanden", |s, _| {
            if let Some(c) = &mut s.ideas.conclude_exp {
                c.outcome = "bestanden";
            }
        }))
        .child(segment_btn(
            "out-durchgefallen",
            "Durchgefallen",
            draft.outcome == "durchgefallen",
            |s, _| {
                if let Some(c) = &mut s.ideas.conclude_exp {
                    c.outcome = "durchgefallen";
                }
            },
        ))
        .child(segment_btn("out-unklar", "Unklar", draft.outcome == "unklar", |s, _| {
            if let Some(c) = &mut s.ideas.conclude_exp {
                c.outcome = "unklar";
            }
        }));

    let body = col()
        .w_full()
        .gap(12.0)
        .child(summary_card)
        .child(label("Ergebnis (Zahl / Beobachtung)", EYEBROW, text_3()))
        .child(
            input(
                &draft.result,
                "conclude-result",
                "Ergebnis",
                "z. B. 6,4 % (18 von 280), 5 Rückmeldungen",
            )
            .on_edit(|s: &mut State| &mut s.ideas.conclude_exp.as_mut().unwrap().result),
        )
        .child(label("Urteil", EYEBROW, text_3()))
        .child(row().child(outcomes))
        .child(label("Ein Satz: Was haben wir gelernt?", EYEBROW, text_3()))
        .child(
            multiline_input(
                &draft.learning,
                "conclude-learning",
                "Erkenntnis",
                "Was bedeutet das Ergebnis für den nächsten Schritt?",
                68.0,
            )
            .on_edit(|s: &mut State| &mut s.ideas.conclude_exp.as_mut().unwrap().learning),
        )
        .children(error_line(draft.error.as_deref()))
        .child(
            row()
                .w_full()
                .pt(6.0)
                .gap(8.0)
                .justify_end()
                .center_y()
                .child(ghost("conclude-cancel", "Abbrechen", None, |s, tx| {
                    s.close_idea_dialogs(tx);
                }))
                .child(primary(state, "conclude-submit", "Auswertung speichern", 188.0, |s, tx| {
                    s.submit_conclude_experiment(tx);
                })),
        );

    dialog_shell(
        "conclude-exp-dialog",
        "Experiment auswerten",
        Some(&draft.title),
        540.0,
        size,
        look,
        body,
    )
}

fn round_dialog(state: &State, draft: &RoundDialogDraft, look: Look, size: (f32, f32)) -> El {
    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(label("Dauer (Minuten)", EYEBROW, text_3()))
                        .child(
                            input(&draft.minutes, "round-minutes", "Dauer", "5")
                                .on_edit(|s: &mut State| &mut s.ideas.round_dialog.as_mut().unwrap().minutes),
                        ),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(label("Stimmen pro Person", EYEBROW, text_3()))
                        .child(
                            input(&draft.votes_each, "round-votes", "Stimmen", "3")
                                .on_edit(|s: &mut State| &mut s.ideas.round_dialog.as_mut().unwrap().votes_each),
                        ),
                ),
        )
        .children(error_line(draft.error.as_deref()))
        .child(
            row()
                .w_full()
                .pt(6.0)
                .gap(8.0)
                .justify_end()
                .center_y()
                .child(ghost("round-cancel", "Abbrechen", None, |s, tx| {
                    s.close_idea_dialogs(tx);
                }))
                .child(primary(state, "round-start-submit", "Runde starten", 136.0, |s, tx| {
                    s.start_blind_round(tx);
                })),
        );
    dialog_shell(
        "round-dialog",
        "Verdeckte Abstimmung starten",
        Some("Alle stimmen gleichzeitig ab. Niemand sieht die Stimmen der anderen, bis die Runde aufgedeckt wird."),
        450.0,
        size,
        look,
        body,
    )
}

fn playbook_dialog(state: &State, draft: &PlaybookDraft, look: Look, size: (f32, f32)) -> El {
    let title = match &draft.editing_slug {
        Some(_) => format!("Vorlage bearbeiten: {}", draft.name.text),
        None => "Neue Vorlage anlegen".into(),
    };
    let mut steps_col = col().w_full().gap(8.0);
    for (idx, step) in draft.steps.iter().enumerate() {
        let next_assignee = match step.default_assignee {
            "owner" => "agent",
            "agent" => "nobody",
            _ => "owner",
        };
        let next_weight = match step.weight {
            "easy" => "hard",
            "hard" => "big",
            _ => "easy",
        };
        let weight_label = match step.weight {
            "easy" => "Leicht",
            "hard" => "Anspruchsvoll",
            _ => "Groß",
        };
        steps_col = steps_col.child(
            tile(col().w_full().padding(10.0).gap(8.0).radius(12.0))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            input(&step.title, &format!("pb-step-title-{idx}"), "Aufgabentitel", "Aufgabentitel")
                                .grow(1.0)
                                .min_w(0.0)
                                .on_edit(move |s: &mut State| {
                                    &mut s.ideas.playbook_dialog.as_mut().unwrap().steps[idx].title
                                }),
                        )
                        .child(round(
                            &format!("pb-step-rm-{idx}"),
                            "Schritt entfernen",
                            &icons::TRASH,
                            move |s, _| {
                                if let Some(pb) = &mut s.ideas.playbook_dialog {
                                    if pb.steps.len() > 1 && idx < pb.steps.len() {
                                        pb.steps.remove(idx);
                                    }
                                }
                            },
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(ghost(
                            &format!("pb-step-asg-{idx}"),
                            playbook_assignee_label(step.default_assignee),
                            None,
                            move |s, _| {
                                if let Some(pb) = &mut s.ideas.playbook_dialog {
                                    pb.steps[idx].default_assignee = next_assignee;
                                }
                            },
                        ))
                        .child(ghost(
                            &format!("pb-step-w-{idx}"),
                            weight_label,
                            None,
                            move |s, _| {
                                if let Some(pb) = &mut s.ideas.playbook_dialog {
                                    pb.steps[idx].weight = next_weight;
                                }
                            },
                        ))
                        .child(label("Tag +", META, text_3()))
                        .child(
                            input(&step.day_offset, &format!("pb-step-day-{idx}"), "Tag-Offset", "0")
                                .w(64.0)
                                .on_edit(move |s: &mut State| {
                                    &mut s.ideas.playbook_dialog.as_mut().unwrap().steps[idx].day_offset
                                }),
                        ),
                ),
        );
    }

    let top_right = if draft.editing_slug.is_none() {
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(6.0)
            .child(label("Slug (für CLI)", EYEBROW, text_3()))
            .child(
                input(&draft.slug, "pb-slug", "Slug", "z. b. partner-check")
                    .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().slug),
            )
    } else {
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(6.0)
            .child(label("Dauer (Anzeige)", EYEBROW, text_3()))
            .child(
                input(&draft.duration_label, "pb-duration-label", "Dauer", "7 Tage")
                    .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().duration_label),
            )
    };

    let body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(label("Name", EYEBROW, text_3()))
                        .child(
                            input(&draft.name, "pb-name", "Name", "Name der Vorlage")
                                .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().name),
                        ),
                )
                .child(top_right),
        )
        .child(label("Wann sinnvoll?", EYEBROW, text_3()))
        .child(
            multiline_input(&draft.when_to_use, "pb-when", "Wann sinnvoll", "Wann nutzt ihr diese Vorlage?", 56.0)
                .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().when_to_use),
        )
        .child(label("Hypothesen-Vorlage", EYEBROW, text_3()))
        .child(
            multiline_input(
                &draft.hypothesis_template,
                "pb-hyp",
                "Hypothesen-Vorlage",
                "Mindestens X % von Y tun Z.",
                56.0,
            )
            .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().hypothesis_template),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(label("Messgröße", EYEBROW, text_3()))
                        .child(
                            input(&draft.metric, "pb-metric", "Messgröße", "z. B. Rückmeldungen")
                                .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().metric),
                        ),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(6.0)
                        .child(label("Standard-Schwelle", EYEBROW, text_3()))
                        .child(
                            input(&draft.default_threshold, "pb-threshold", "Standard-Schwelle", "z. B. >= 5 %")
                                .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().default_threshold),
                        ),
                )
                .child(
                    col()
                        .w(88.0)
                        .gap(6.0)
                        .child(label("Tage", EYEBROW, text_3()))
                        .child(
                            input(&draft.typical_duration_days, "pb-days", "Tage", "7")
                                .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().typical_duration_days),
                        ),
                ),
        )
        .child(label("Hinweis (optional, z. B. rechtliche Hinweise)", EYEBROW, text_3()))
        .child(
            multiline_input(&draft.notice, "pb-notice", "Hinweis", "Optionaler Hinweis auf der Vorlage", 48.0)
                .on_edit(|s: &mut State| &mut s.ideas.playbook_dialog.as_mut().unwrap().notice),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(format!("Schritte ({})", draft.steps.len()), EYEBROW, text_3()).grow(1.0))
                .child(ghost("pb-add-step", "Schritt hinzufügen", Some(&icons::PLUS), |s, _| {
                    if let Some(pb) = &mut s.ideas.playbook_dialog {
                        let day = pb.steps.len().to_string();
                        let mut day_offset = TextEdit::default();
                        day_offset.text = day;
                        pb.steps.push(PlaybookStepDraft {
                            title: TextEdit::default(),
                            weight: "easy",
                            default_assignee: "agent",
                            day_offset,
                        });
                    }
                })),
        )
        .child(steps_col)
        .children(error_line(draft.error.as_deref()))
        .child(
            row()
                .w_full()
                .pt(8.0)
                .gap(8.0)
                .center_y()
                .children((draft.editing_slug.is_some() && !draft.built_in).then(|| {
                    danger_btn("pb-archive", "Archivieren", |s, tx| s.archive_playbook(tx))
                }))
                .child(el().grow(1.0))
                .child(ghost("pb-cancel", "Abbrechen", None, |s, tx| {
                    s.close_idea_dialogs(tx);
                }))
                .child(primary(state, "pb-save", "Speichern", 118.0, |s, tx| {
                    s.submit_playbook(tx);
                })),
        );

    dialog_shell("playbook-dialog", &title, None, 680.0, size, look, body)
}

fn archive_confirm_dialog(
    _state: &State,
    num: u32,
    title: &str,
    look: Look,
    size: (f32, f32),
) -> El {
    let body = col()
        .w_full()
        .gap(14.0)
        .child(
            label(
                format!("„I-{num} · {title}“ wird archiviert und verschwindet aus Wand, Pipeline und Matrix. Im Archiv bleibt sie auffindbar."),
                BODY,
                text_2(),
            )
            .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .center_y()
                .child(ghost("archive-idea-cancel", "Abbrechen", None, |s, tx| {
                    s.close_idea_dialogs(tx);
                }))
                .child(danger_btn("archive-idea-confirm", "Archivieren", |s, tx| {
                    s.confirm_archive_idea(tx);
                })),
        );
    dialog_shell("archive-idea-dialog", "Idee archivieren?", None, 460.0, size, look, body)
}

fn start_draft_confirm_dialog(
    state: &State,
    draft: &StartDraftConfirm,
    look: Look,
    size: (f32, f32),
) -> El {
    let mut body = col()
        .w_full()
        .gap(14.0)
        .child(
            label(
                format!(
                    "„{}“ nutzt die Vorlage 48h-Prototyp. Erst prüfen, ob es jemand will? Wenn noch kein stützender Beleg zu „Wollen sie es?“ vorliegt, solltest du zuerst die Nachfrage prüfen — oder den Prototyp bewusst trotzdem starten.",
                    draft.title
                ),
                BODY,
                text_2(),
            )
            .wrap(),
        );
    if let Some(err) = &draft.error {
        body = body.child(label(err, META, glut()).wrap());
    }
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .center_y()
            .child(ghost("start-draft-cancel", "Abbrechen", None, |s, tx| {
                s.close_idea_dialogs(tx);
            }))
            .child(primary(state, "start-draft-confirm", "Trotzdem starten", 160.0, |s, tx| {
                s.confirm_start_draft_experiment(tx);
            })),
    );
    dialog_shell(
        "start-draft-dialog",
        "48h-Prototyp trotzdem starten?",
        None,
        480.0,
        size,
        look,
        body,
    )
}
