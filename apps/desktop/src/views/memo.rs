use super::*;
use crate::memo_audio::Player;
use crate::{api::Task, voice::Playback};

fn time(seconds: usize) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn player_caption(player: Option<&Player>) -> String {
    let Some(player) = player else {
        return "0:00".into();
    };
    if player.failed() {
        return "Nicht abspielbar".into();
    }
    let position = time(player.time() as usize);
    player.duration().map_or_else(
        || position.clone(),
        |length| format!("{position} / {}", time(length as usize)),
    )
}

fn position(key: &str, player: &Player) -> Option<El> {
    let duration = player
        .duration()
        .filter(|duration| duration.is_finite() && *duration > 0.0)?;
    let seconds = player.time().clamp(0.0, duration);
    let click = player.clone();
    let keyboard = player.clone();
    Some(
        el().key(key)
            .role("slider")
            .label("Position")
            .range_value(seconds, 0.0, duration)
            .w(84.0)
            .h(24.0)
            .center()
            .focusable(true)
            .focus_ring(2.0, 2.0, strom())
            .on_press_tx_any(move |tx| {
                if let Some(point) = tx.press_point().filter(|point| point.w > 0.0) {
                    click.seek(f64::from((point.x / point.w).clamp(0.0, 1.0)) * duration);
                }
            })
            .on_key_any(move |event, _| {
                let time = keyboard.time();
                let next = match event.key {
                    rune::Key::Left | rune::Key::Down => time - 5.0,
                    rune::Key::Right | rune::Key::Up => time + 5.0,
                    rune::Key::Home => 0.0,
                    rune::Key::End => duration,
                    _ => return false,
                };
                keyboard.seek(next.clamp(0.0, duration));
                true
            })
            .child(
                well(el().w(84.0).h(4.0).radius(2.0)).child(
                    el().w(84.0 * (seconds / duration) as f32)
                        .h(4.0)
                        .radius(2.0)
                        .fill(strom()),
                ),
            ),
    )
}

pub fn controls(state: &State) -> El {
    let mut row = row().w_full().gap(10.0).center_y();
    if let Some(recording) = &state.voice.recording {
        if let Some((elapsed, level)) = recording.meter {
            row = row
                .child(ghost(
                    "record-voice",
                    "Aufnahme stoppen",
                    None,
                    State::record_voice,
                ))
                .child(label(format!("{} / 5:00", time(elapsed)), MONO, text_2()))
                .child(well(
                    el().w(80.0)
                        .h(6.0)
                        .radius(3.0)
                        .label("Mikrofonpegel")
                        .child(el().w(80.0 * level).h(6.0).radius(3.0).fill(glut())),
                ));
        } else {
            row = row.child(label("Warte auf Mikrofon …", META, text_2()).role("status"));
        }
    } else if let Some(attachment) = &state.voice.attachment {
        let playing = attachment.player.as_ref().is_some_and(Player::is_playing);
        row = row
            .child(round(
                "preview-voice",
                if playing {
                    "Pausieren"
                } else {
                    "Vorschau der Sprachnotiz"
                },
                if playing { &icons::PAUSE } else { &icons::PLAY },
                State::preview_voice,
            ))
            .child(
                label(&attachment.name, META, text_1())
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0),
            )
            .children(
                attachment
                    .player
                    .as_ref()
                    .and_then(|player| position("preview-position", player)),
            )
            .child(label(
                player_caption(attachment.player.as_ref()),
                MONO,
                text_2(),
            ))
            .children((!state.voice.busy() && state.pending.is_none()).then(|| {
                ghost("discard-voice", "Verwerfen", None, |state, _| {
                    state.discard_voice()
                })
            }));
    } else {
        row = row
            .child(ghost(
                "record-voice",
                "Sprachnotiz aufnehmen",
                Some(&icons::MIC),
                State::record_voice,
            ))
            .child(ghost(
                "pick-voice",
                "Datei wählen",
                None,
                State::choose_source_file,
            ));
    }
    col().gap(6.0).w_full().child(row).children(
        state
            .voice
            .error
            .as_ref()
            .map(|message| label(message, META, glut()).wrap().role("status")),
    )
}

pub fn player(state: &State, task: &Task, context: &str) -> Option<El> {
    let file = task.voice_file_id.clone()?;
    let key = format!("memo-{context}-{}", task.id);
    let playback = state
        .voice
        .playback
        .as_ref()
        .filter(|played| played.id() == file);
    let playing = matches!(playback, Some(Playback::Ready { player, .. }) if player.is_playing());
    let caption = match playback {
        Some(Playback::Loading(..)) => "Wird geladen …".into(),
        Some(Playback::Failed(_)) => "Nicht abspielbar".into(),
        Some(Playback::Ready { player, .. }) => player_caption(Some(player)),
        None => "Sprachnotiz".into(),
    };
    Some(well(
        row()
            .gap(8.0)
            .center_y()
            .pl(4.0)
            .pr(14.0)
            .radius(999.0)
            .child(round(
                &key,
                if playing {
                    "Pausieren"
                } else {
                    "Sprachnotiz abspielen"
                },
                if playing { &icons::PAUSE } else { &icons::PLAY },
                move |state, tx| state.play_memo(&file, tx),
            ))
            .children(playback.and_then(|playback| match playback {
                Playback::Ready { player, .. } => position(&format!("position-{key}"), player),
                _ => None,
            }))
            .child(label(caption, META, text_2()).role("status")),
    ))
}

pub fn detail(state: &State, task: &Task) -> Option<El> {
    let audio = player(state, task, "panel")?;
    let mut card = tile(
        col()
            .label("Sprachnotiz")
            .w_full()
            .padding(12.0)
            .radius(18.0)
            .gap(8.0),
    )
    .child(audio);
    if let Some(result) = task
        .source_id
        .as_ref()
        .and_then(|id| state.voice.sources.get(id))
    {
        match result {
            Ok(memo) => {
                let text = memo.text.as_deref().filter(|text| !text.is_empty());
                if let Some(text) = text {
                    card = card.child(ghost(
                        "memo-transcript",
                        "Transkript",
                        Some(&icons::CHEVRON),
                        |state, _| {
                            state.voice.collapsed = !state.voice.collapsed;
                        },
                    ));
                    if !state.voice.collapsed {
                        card = card.child(
                            label(text, BODY, text_2())
                                .w_full()
                                .wrap()
                                .selectable(true)
                                .pl(10.0),
                        );
                    }
                }
                let status = match memo.status.as_str() {
                    "processing" if text.is_some() => "Aufgabentext wird erstellt …",
                    "processing" => "Sprachnotiz wird transkribiert …",
                    "ready" => "Titel und Beschreibung kannst du direkt bearbeiten.",
                    "untranscribed" => "Transkription nicht eingerichtet.",
                    _ => memo.reason(true),
                };
                card = card.child(label(status, META, text_2()).wrap().role("status"));
                let can_retry = state.model.data.as_ref().is_some_and(|data| {
                    memo.created_by.as_ref() == Some(&data.me.id)
                        || data.me.role == "owner"
                });
                if can_retry && matches!(memo.status.as_str(), "untranscribed" | "failed") {
                    let id = memo.id.clone();
                    card = card.child(ghost(
                        "retry-memo",
                        "Erneut versuchen",
                        None,
                        move |state, tx| {
                            state.retry_source(id.clone(), false, tx);
                        },
                    ));
                }
            }
            Err(_) => {
                card = card
                    .child(label("Transkript konnte nicht geladen werden.", META, text_2()).wrap())
            }
        }
    }
    Some(card)
}

pub fn created(state: &State, look: Look) -> Option<El> {
    let num = state.voice.created?;
    Some(float(
        row()
            .key("created-task-toast")
            .role("status")
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .radius(16.0)
            .child(label(format!("Angelegt · Z-{num}"), META_STRONG, text_1()))
            .child(ghost(
                "open-created-task",
                "Öffnen",
                None,
                move |state, tx| {
                    state.voice.created = None;
                    state.open_task(num, tx);
                },
            )),
        look.blur,
    ))
}
