use super::*;
use crate::{Submitted, api::Edit};

pub fn view(state: &State, data: &crate::Snapshot, show_title: bool) -> El {
    let owner = data.me.kind == "human" && data.me.role == "owner";
    let mut section = col()
        .key("workspace-areas")
        .w_full()
        .gap(4.0)
        .children(show_title.then(|| label("Bereiche", EYEBROW, text_2())))
        .child(label(
            if owner {
                "Gilt für alle im Workspace. Beim Ausschalten bleiben alle Daten erhalten."
            } else {
                "Ein Owner kann die Bereiche für den Workspace ändern."
            },
            META,
            text_2(),
        ).wrap());
    for area in &data.areas {
        let id = area.id.clone();
        let name = area.name.clone();
        let enabled = !area.enabled;
        section = section.child(super::settings::toggle(
            &format!("area-{id}"),
            &area.name,
            &format!("{}\n{}", area.description, area.hides),
            area.enabled,
            move |state, tx| {
                state.submit(Edit::Area(id.clone(), name.clone(), enabled), Submitted::None, tx);
            },
        ).disabled(!owner || state.pending.is_some()));
    }
    section
}


fn setup_path(state: &State) -> Option<std::path::PathBuf> {
    let owner = &state.model.data.as_ref()?.me;
    if owner.id.is_empty() || !owner.id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return None;
    }
    Some(crate::config::dir().ok()?.join(format!("areas-{}.seen", owner.id)))
}

pub fn remember_setup(state: &State) {
    if let Some(path) = setup_path(state) {
        let _ = std::fs::write(path, []);
    }
}

impl State {
    pub fn offer_area_setup(&mut self, tx: &mut Tx) {
        let Some(data) = self.model.data.as_ref() else { return };
        if data.me.role != "owner" || data.areas.is_empty() || !data.tasks.is_empty()
            || !data.done.is_empty() || !data.projects.is_empty()
            || setup_path(self).is_none_or(|path| path.exists())
        {
            return;
        }
        self.open_settings(tx);
        if let Some(settings) = &mut self.settings {
            settings.choose_areas = true;
        }
        tx.focus("area-time", true);
    }
}
