use crate::i18n::messages;
use super::*;
use crate::update::Status;

/// "0.5.0 · abc1234", the web's build label: the product version and the commit this build
/// was made from, or just the number when there is no commit.
pub fn build_label() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("ZACK_DESKTOP_COMMIT").and_then(|sha| sha.get(..7)) {
        Some(sha) => format!("{version} · {}", sha.to_lowercase()),
        None => version.to_string(),
    }
}

/// Keep the signed build number in the copied diagnostic text.
pub fn version_line(state: &State) -> El {
    let version = if state.mock.is_some() { crate::mock::MOCK_VERSION.into() } else { build_label() };
    let text = format!("Zack {version}");
    let mut copy = text.clone();
    if let Some(release) = option_env!("ZACK_DESKTOP_VERSION").filter(|_| state.mock.is_none()) {
        copy.push_str(&messages::desktop_update_desktop_version_suffix(release));
    }
    row()
        .key("settings-version")
        .role("button")
        .label(&text)
        .help(messages::settings_version_copy())
        .focusable(true)
        .press_on_return()
        .self_center()
        .px(8.0)
        .py(4.0)
        .radius(8.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(move |_: &mut State, tx: &mut Tx| {
            tx.copy_then(copy.clone(), |s: &mut State, result, _| {
                if result.is_ok() {
                    s.play_user_sound(crate::preferences::Sound::Copy);
                    s.notice(messages::settings_version_copied(), false);
                } else {
                    s.play_user_sound(crate::preferences::Sound::Error);
                    s.error = Some(messages::desktop_app_clipboard_failed().into());
                }
            });
        })
        .child(label(&text, META, text_3()))
}

pub fn notice(state: &State) -> Option<El> {
    let update = &state.update;
    // In the settings it is a line of the dialog, elsewhere a card of its own.
    let group = col().key("desktop-update").gap(6.0).items_center();
    let mut group = if state.settings.is_some() { group.w_full() } else { overlay_sheet(group.padding(10.0).radius(14.0)) };
    let action = match update.status {
        Status::Idle | Status::Current if state.settings.is_some() => {
            if update.status == Status::Current {
                group = group.child(label(messages::desktop_update_current(), META, text_2()).role("status"));
            }
            ghost("update-check", messages::desktop_update_check(), None, State::check_for_updates)
        }
        Status::Idle | Status::Current if update.error.is_none() => return None,
        Status::Idle | Status::Current => ghost("update-retry", messages::desktop_update_check(), None, State::check_for_updates),
        Status::Checking => label(messages::desktop_update_checking(), META, text_2()).role("status"),
        Status::Ready => ghost("update-restart", messages::desktop_update_install_and_restart(), None, State::restart_for_update),
        Status::Manual => ghost("update-download", messages::desktop_update_open_installer(), None, State::download_page),
        Status::Preparing => label(messages::desktop_update_downloading(), META, text_2()).role("status"),
        Status::Restarting => label(messages::desktop_update_updating(), META, text_1()).role("status"),
    };
    group = group.child(action);
    if let Some(error) = update.error {
        group = group
            .child(label(error, META, glut()).wrap().role("status"))
            .child(ghost(
                "update-fallback",
                messages::desktop_update_download_page(),
                None,
                State::download_page,
            ));
    }
    Some(group)
}
