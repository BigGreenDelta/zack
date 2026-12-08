use super::*;
use crate::update::{Status, VERSION};

pub fn settings_line(state: &State) -> El {
    let caption = match (&state.update.version, state.update.status == Status::Idle) {
        (Some(version), false) => format!("Version {VERSION} · Update verfügbar ({version})"),
        _ if state.update.error.is_some() => {
            format!("Version {VERSION} · Updateprüfung fehlgeschlagen")
        }
        _ => format!("Version {VERSION}, aktuell"),
    };
    col()
        .gap(6.0)
        .child(label(&caption, META, text_2()))
        .children(notice(state))
}

pub fn notice(state: &State) -> Option<El> {
    let update = &state.update;
    let mut group = overlay_sheet(col().key("desktop-update").gap(6.0).padding(10.0).radius(14.0));
    if let Some(version) = &update.version {
        let caption = format!("Update verfügbar · {version}");
        group = match update.status {
            Status::Ready => group.child(
                ghost("update-restart", &caption, None, State::restart_for_update)
                    .help("Update installieren und Zack neu starten"),
            ),
            Status::Manual => group.child(
                ghost("update-download", &caption, None, State::download_page)
                    .help("Installer öffnen"),
            ),
            Status::Preparing => group
                .child(label(&caption, META_STRONG, text_1()))
                .child(label("Wird im Hintergrund geladen …", META, text_3()).role("status")),
            Status::Restarting => {
                group.child(label("Zack wird aktualisiert …", META, text_1()).role("status"))
            }
            Status::Idle => group,
        };
    }
    if let Some(error) = update.error {
        group = group
            .child(label(error, META, glut()).wrap().role("status"))
            .child(ghost(
                "update-fallback",
                "Download-Seite öffnen",
                None,
                State::download_page,
            ));
    }
    (update.status != Status::Idle || update.error.is_some()).then_some(group)
}
