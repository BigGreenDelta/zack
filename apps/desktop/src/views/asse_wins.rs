use super::asse::*;
use super::*;
use crate::api::asse::{AsseEdit, Win, format_day, win_kind_label};
use serde_json::json;

impl State {
    fn save_win_form(&mut self, tx: &mut Tx) {
        let Some(form) = &mut self.asse.win_capture else {
            return;
        };
        let sentence = form.sentence.text.trim().to_string();
        if sentence.is_empty() {
            form.error = Some("Bitte schreib einen Satz zum Erfolg.".into());
            return;
        }
        let at_text = form.at.text.trim().to_string();
        if !at_text.is_empty() && !super::asse_detail::is_iso_date(&at_text) {
            form.error = Some("Datum bitte im Format JJJJ-MM-TT eingeben.".into());
            return;
        }
        let mut payload = json!({
            "sentence": sentence,
            "kind": form.kind,
            "of": form.of,
            "contactId": form.contact_id,
        });
        if !at_text.is_empty() {
            payload["at"] = json!(at_text);
        }
        form.error = None;
        let rev = form.rev();
        let (edit, action) = if let Some(id) = &form.id {
            payload["id"] = json!(id);
            (AsseEdit::UpdateWin(payload), Action::WinUpdated(Some(rev)))
        } else {
            (AsseEdit::AddWin(payload), Action::WinAdded(rev))
        };
        self.submit_asse(edit, action, tx);
    }
}

pub fn win_card(
    state: &State,
    win: &Win,
    hero: bool,
    belongs: Option<&str>,
    actions: Option<El>,
) -> El {
    let quote = win.kind == "lob";
    let body_text = if quote {
        let trimmed = win
            .sentence
            .trim()
            .trim_start_matches(['„', '“', '"', '»'])
            .trim_end_matches(['“', '”', '"', '«']);
        format!("„{trimmed}“")
    } else {
        win.sentence.clone()
    };
    let long = win.sentence.chars().count() > 165;
    let body_font = if hero {
        if long {
            TextStyle::new(24.0, 550.0).lh(29.0).tracking(-0.5)
        } else {
            TextStyle::new(30.0, 550.0).lh(34.0).tracking(-0.9)
        }
    } else {
        TextStyle::new(17.5, 550.0).lh(23.0).tracking(-0.2)
    };

    let mut kicker_left = row().gap(6.0).center_y();
    if win.pinned {
        kicker_left = kicker_left.child(icon(&icons::PIN, 13.0, strom()));
    }
    kicker_left = kicker_left.child(label(win_kind_label(&win.kind), META_STRONG, text_2()));

    let mut byline_parts: Vec<El> = Vec::new();
    let push_sep = |parts: &mut Vec<El>| {
        if !parts.is_empty() {
            parts.push(label("·", META, text_3()));
        }
    };
    if let Some(contact) = win.contact.as_deref().filter(|s| !s.is_empty()) {
        byline_parts.push(label(contact, META_STRONG, text_2()));
    }
    if let Some(belongs) = belongs.filter(|s| !s.is_empty()) {
        push_sep(&mut byline_parts);
        byline_parts.push(label(belongs, META, text_3()));
    }
    push_sep(&mut byline_parts);
    byline_parts.push(label(format_day(&win.at), META, text_3()));
    if win.agent_written {
        byline_parts.push(agent_mark("Agent"));
    }

    let mut card = tile(
        col()
            .key(format!("asse-win-{}", win.id))
            .w_full()
            .padding(if hero { 24.0 } else { 18.0 })
            .gap(if hero { 16.0 } else { 12.0 })
            .radius(if hero { 26.0 } else { 22.0 }),
    )
    .child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(kicker_left.grow(1.0))
            .children(actions),
    )
    .child(label(body_text, body_font, text_1()).w_full().wrap())
    .child(
        row()
            .w_full()
            .gap(7.0)
            .center_y()
            .flex_wrap()
            .children(byline_parts),
    );

    if let Some(ev) = win.evidence.as_deref().filter(|s| !s.is_empty() && !hero) {
        let wid = win.id.clone();
        let open = state.asse.expanded_evidence.contains(&wid);
        let toggle = row()
            .key(format!("asse-win-ev-{}", win.id))
            .role("button")
            .label("Beleg aus dem Transkript")
            .focusable(true)
            .press_on_return()
            .gap(6.0)
            .center_y()
            .py(4.0)
            .on_press_tx(move |s: &mut State, _| {
                if !s.asse.expanded_evidence.remove(&wid) {
                    s.asse.expanded_evidence.insert(wid.clone());
                }
            })
            .child(icon(&icons::CHEVRON, 12.0, text_2()))
            .child(label("Beleg aus dem Transkript", META, text_2()));
        card = card.child(toggle);
        if open {
            card = card.child(label(ev, META, text_2()).w_full().wrap());
        }
    }

    card
}

pub fn wall_view(state: &State, wide: bool) -> El {
    let map = state.asse.map.as_ref();
    let kind_caption = state
        .asse
        .win_kind_filter
        .as_deref()
        .map(win_kind_label)
        .unwrap_or("Alle Arten");
    let of_caption = node_title(map, state.asse.win_of_filter.as_deref())
        .unwrap_or_else(|| "Alle Asse".into());

    let filters = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            ghost("asse-wins-filter-kind", kind_caption, None, |s, _| {
                s.asse.pick = Some(AssePick::WinFilterKind);
            })
            .h(38.0),
        )
        .child(
            ghost("asse-wins-filter-of", &of_caption, None, |s, _| {
                s.asse.pick = Some(AssePick::WinFilterOf);
            })
            .h(38.0),
        );

    let root = col().key("asse-wins-wall").w_full().gap(14.0).child(filters);

    let wins = match state.asse.wins.as_ref().map(|(_, res)| res) {
        Some(Ok(list)) => list,
        Some(Err(_)) => {
            return root
                .child(
                    label(
                        "Die Erfolge konnten nicht geladen werden. Lade die Seite neu.",
                        BODY,
                        glut(),
                    )
                    .role("alert")
                    .wrap(),
                )
                .child(row().child(ghost("asse-wins-retry", "Erneut versuchen", None, |s, _| {
                    s.load_asse_wins();
                })));
        }
        None => {
            return root.child(label("Erfolge werden geladen …", BODY, text_2()).role("status"));
        }
    };

    let has_filter = state.asse.win_kind_filter.is_some() || state.asse.win_of_filter.is_some();
    if wins.is_empty() {
        let action = if has_filter {
            ghost("asse-wins-reset", "Filter zurücksetzen", None, |s, _| {
                s.asse.win_kind_filter = None;
                s.asse.win_of_filter = None;
                s.load_asse_wins();
            })
        } else {
            ghost(
                "asse-wins-first",
                "Erfolg festhalten",
                Some(&icons::PLUS),
                |s, tx| s.open_win_capture(None, None, tx),
            )
        };
        return root.child(empty_tile(
            "asse-wins-empty",
            if has_filter {
                "Zu diesen Filtern gibt es keine Erfolge."
            } else {
                "Hier ist Platz für Kunden, Zusagen und Sätze, die du behalten willst."
            },
            Some(action),
        ));
    }

    let mut cards: Vec<El> = Vec::with_capacity(wins.len());
    for win in wins {
        let belongs = node_title(map, win.of.as_deref());
        let wid = win.id.clone();
        let pinned = win.pinned;
        let edit_win = win.clone();
        let focused = state.asse.win_focus.as_deref() == Some(win.id.as_str());
        let actions = row()
            .gap(4.0)
            .center_y()
            .child(
                round(
                    &format!("asse-win-pin-{}", win.id),
                    if pinned {
                        "Anheftung lösen"
                    } else {
                        "Erfolg anheften"
                    },
                    &icons::PIN,
                    move |s, tx| {
                        s.submit_asse(
                            AsseEdit::UpdateWin(json!({ "id": wid.clone(), "pinned": !pinned })),
                            Action::WinUpdated(None),
                            tx,
                        );
                    },
                )
                .disabled(state.pending.is_some()),
            )
            .child(ghost(
                &format!("asse-win-edit-{}", win.id),
                "Bearbeiten",
                None,
                move |s, tx| s.open_win_capture(Some(edit_win.clone()), None, tx),
            ));
        let mut card = win_card(state, win, false, belongs.as_deref(), Some(actions));
        if focused {
            card = card.border(1.5, strom());
        }
        cards.push(card);
    }

    if wide && cards.len() > 1 {
        let mut left = col().grow(1.0).w(0.0).min_w(0.0).gap(12.0);
        let mut right = col().grow(1.0).w(0.0).min_w(0.0).gap(12.0);
        for (idx, card) in cards.into_iter().enumerate() {
            if idx % 2 == 0 {
                left = left.child(card);
            } else {
                right = right.child(card);
            }
        }
        root.child(row().w_full().gap(12.0).items_start().child(left).child(right))
    } else {
        let mut stack = col().w_full().gap(12.0);
        for card in cards {
            stack = stack.child(card);
        }
        root.child(stack)
    }
}

pub fn capture_dialog(state: &State, look: Look) -> El {
    let Some(form) = &state.asse.win_capture else {
        return el();
    };
    let map = state.asse.map.as_ref();
    let title = if form.id.is_some() {
        "Erfolg bearbeiten"
    } else {
        "Erfolg festhalten"
    };
    let of_label = form
        .of
        .as_deref()
        .map(|id| node_title(map, Some(id)).unwrap_or_else(|| "Bisherige Zuordnung".into()))
        .unwrap_or_else(|| "Ohne Zuordnung".into());
    let contact_label = form
        .contact_id
        .as_deref()
        .map(|cid| {
            node_title(map, Some(&format!("asset:{cid}")))
                .or_else(|| form.contact_fallback.clone())
                .unwrap_or_else(|| "Bisheriger Kontakt".into())
        })
        .unwrap_or_else(|| "Ohne Kontakt".into());

    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(label("Was hat geklappt?", META_STRONG, text_2()))
                .child(
                    input(
                        &form.sentence,
                        "asse-win-sentence",
                        "Was hat geklappt?",
                        "Ein Satz, der bleibt",
                    )
                    .max_len(400)
                    .on_edit(|s: &mut State| &mut s.asse.win_capture.as_mut().unwrap().sentence)
                    .on_submit(State::save_win_form),
                ),
        )
        .child(
            row()
                .key("asse-win-toggle-details")
                .role("button")
                .label("Art, Zuordnung und Datum")
                .focusable(true)
                .press_on_return()
                .gap(6.0)
                .center_y()
                .py(4.0)
                .on_press_tx(|s: &mut State, _| {
                    if let Some(f) = &mut s.asse.win_capture {
                        f.show_details = !f.show_details;
                    }
                })
                .child(icon(&icons::CHEVRON, 13.0, text_2()))
                .child(label("Art, Zuordnung und Datum", META_STRONG, text_2())),
        );

    if form.show_details {
        body = body
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .child(
                        col()
                            .grow(1.0)
                            .w(0.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(label("Art", META_STRONG, text_2()))
                            .child(select_field(
                                "asse-win-kind",
                                "Art",
                                win_kind_label(&form.kind),
                                AssePick::WinKind,
                            )),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .w(0.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(label("Datum", META_STRONG, text_2()))
                            .child(
                                input(&form.at, "asse-win-date", "Datum", "JJJJ-MM-TT")
                                    .max_len(10)
                                    .on_edit(|s: &mut State| {
                                        &mut s.asse.win_capture.as_mut().unwrap().at
                                    }),
                            ),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .child(
                        col()
                            .grow(1.0)
                            .w(0.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(label("Gehört zu", META_STRONG, text_2()))
                            .child(select_field(
                                "asse-win-of",
                                "Gehört zu",
                                &of_label,
                                AssePick::WinOf,
                            )),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .w(0.0)
                            .min_w(0.0)
                            .gap(4.0)
                            .child(label("Von wem?", META_STRONG, text_2()))
                            .child(select_field(
                                "asse-win-contact",
                                "Von wem?",
                                &contact_label,
                                AssePick::WinContact,
                            )),
                    ),
            );
    }

    if let Some(err) = &form.error {
        body = body.child(label(err, META, glut()).wrap().role("status"));
    }

    let mut actions = row().w_full().gap(8.0).center_y();
    if let Some(id) = form.id.clone() {
        actions = actions.child(
            row()
                .key("asse-win-remove")
                .role("button")
                .label("Entfernen")
                .focusable(true)
                .press_on_return()
                .h(36.0)
                .px(12.0)
                .center_y()
                .radius(999.0)
                .hover_fill(glut().alpha(0.14))
                .disabled(state.pending.is_some())
                .on_press_tx(move |s: &mut State, tx| {
                    let Some(form) = s.asse.win_capture.as_ref().map(WinForm::rev) else {
                        return;
                    };
                    s.submit_asse(
                        AsseEdit::RemoveWin(id.clone()),
                        Action::WinRemoved { form },
                        tx,
                    );
                })
                .child(label("Entfernen", META_STRONG, glut())),
        );
    }
    actions = actions
        .child(el().grow(1.0))
        .child(ghost("asse-win-cancel", "Abbrechen", None, |s, tx| {
            s.asse.win_capture = None;
            tx.blur();
        }))
        .child(
            primary(state, "asse-win-save", "Speichern", 112.0, State::save_win_form)
                .disabled(state.pending.is_some()),
        );

    let dialog = super::sheets::rise(
        theme::sheet(
            col()
                .key("asse-win-dialog")
                .role("dialog")
                .label(title)
                .w(520.0)
                .padding(20.0)
                .gap(14.0)
                .radius(24.0)
                .modal_tx(true, |s: &mut State, tx| {
                    s.asse.win_capture = None;
                    tx.blur();
                }),
            look.blur,
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(title, PANEL, text_1()).grow(1.0))
                .child(round("asse-win-close", "Schließen", &icons::CLOSE, |s, tx| {
                    s.asse.win_capture = None;
                    tx.blur();
                })),
        )
        .child(body)
        .child(actions),
        look,
        16.0,
    );

    super::sheets::scrim("asse-win-overlay", look).child(
        col()
            .pin(Some(0.0), Some(80.0), Some(0.0), None)
            .items_center()
            .child(dialog),
    )
}
