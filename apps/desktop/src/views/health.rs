//! A project's health, as the web's `projects/ProjectHealth.tsx`: quiet in the project list
//! unless something is wrong, one click to change on the project's page.
use super::{popup, projects::Action, *};
use crate::{
    Submitted,
    api::{
        Edit, Project,
        health::{Health, HealthEdit},
        projects::ProjectEdit,
    },
};
use rune::{Align, Key, KeyEvent, Side};

const TRIGGER: &str = "project-health";
const NOTE: &str = "health-note";
const STOPS: [&str; 5] = ["health-on-track", "health-at-risk", "health-off-track", "health-auto", NOTE];

/// The open picker on the project's page, with the line typed into it.
#[derive(Default)]
pub struct Picker {
    note: Option<TextEdit>,
}

impl Picker {
    pub fn is_open(&self) -> bool {
        self.note.is_some()
    }

    pub fn close(&mut self) {
        self.note = None;
    }
}

impl State {
    fn open_health(&mut self, tx: &mut Tx) {
        self.health.note = Some(TextEdit::default());
        tx.focus_when_shown(STOPS[0], false);
    }

    fn close_health(&mut self, tx: &mut Tx) {
        self.health.close();
        tx.focus(TRIGGER, false);
    }

    /// The arrows walk the choices; every other key belongs to what has focus.
    pub fn health_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.health.is_open() || !matches!(event.key, Key::Up | Key::Down) {
            return false;
        }
        let at = STOPS.iter().position(|stop| tx.focused() == Some(stop)).unwrap_or(0);
        let next = if event.key == Key::Up { at.saturating_sub(1) } else { (at + 1).min(STOPS.len() - 1) };
        tx.focus(STOPS[next], true);
        true
    }

    /// Saves at once. `None` sends the typed line alone and leaves the health as it is, so one
    /// set meanwhile by someone else is never overwritten; `Some(None)` goes back to automatic.
    fn save_health(&mut self, health: Option<Option<Health>>, tx: &mut Tx) {
        if self.pending.is_some() {
            return;
        }
        let note = self.health.note.as_ref().map(|note| note.text.trim().to_string()).filter(|note| !note.is_empty());
        let Some(project) = self.model.current_project() else { return };
        if health.is_none() && note.is_none() {
            return;
        }
        let named = match health {
            Some(None) => messages::web_projects_health_auto(),
            Some(Some(health)) => health.label(),
            None => project.standing.known().map_or(messages::web_projects_health_auto(), Health::label),
        };
        let caption = messages::web_projects_health_saved(named, &project.name);
        let edit = HealthEdit { slug: project.slug.clone(), health, text: note };
        self.close_health(tx);
        self.submit(Edit::Project(ProjectEdit::Health(edit)), Submitted::Project(Action::Health(caption)), tx);
    }
}

fn dot(health: Health) -> El {
    let light = match health {
        Health::AtRisk => bernstein(),
        Health::OffTrack => glut(),
        _ => minze(),
    };
    el().size(8.0, 8.0).radius(4.0).fill(light)
}

/// The health in a list row: on track carries no light, only the exceptions do; what drives
/// them follows.
pub(super) fn pill(project: &Project) -> Option<El> {
    let standing = &project.standing;
    let health = standing.known()?;
    let hints = [
        (standing.blocked_count > 0).then(|| messages::web_projects_health_blocked(standing.blocked_count)),
        (standing.overdue_count > 0).then(|| messages::web_projects_health_overdue(standing.overdue_count)),
    ];
    let hints: Vec<String> = hints.into_iter().flatten().collect();
    let spoken = std::iter::once(health.label().to_string()).chain(hints.iter().cloned()).collect::<Vec<_>>().join(" · ");
    let mut pill = row().key(format!("health-{}", project.slug)).role("img").label(&spoken).gap(7.0).center_y();
    if health != Health::OnTrack {
        pill = pill.child(dot(health)).child(label(health.label(), META, text_2()));
    }
    if !hints.is_empty() {
        pill = pill.child(label(hints.join(" · "), META, text_3()));
    }
    Some(pill)
}

/// The line under the project's name: what is open, and the health to press.
pub(super) fn meta(state: &State, project: &Project, open: &str) -> El {
    let line = row().gap(4.0).center_y().min_h(28.0).child(label(open, LEDE, text_2()));
    let Some(health) = project.standing.known() else { return line };
    line.child(label("·", LEDE, text_3()).px(4.0)).child(
        row()
            .key(TRIGGER)
            .role("button")
            .label(messages::web_projects_health_change(health.label(), &project.name))
            .expanded(state.health.is_open())
            .focusable(true)
            .press_on_return()
            .h(28.0)
            .px(8.0)
            .gap(7.0)
            .center_y()
            .radius(999.0)
            .fill(if state.health.is_open() { fill_2() } else { Color::TRANSPARENT })
            .hover_fill(fill_2())
            .focus_ring(2.0, 1.0, strom().alpha(0.7))
            .on_press_tx(State::open_health)
            .child(dot(health))
            .child(label(health.label(), LEDE, text_2())),
    )
}

pub(super) fn menu(state: &State) -> Option<El> {
    let note = state.health.note.as_ref()?;
    let standing = &state.model.current_project()?.standing;
    let check = |on: bool| on.then(|| icon(&icons::CHECK, 14.0, text_2())).into_iter().collect::<Vec<_>>();
    let lead = |mark: El| Some(row().w(16.0).justify_center().child(mark));
    let mut content: Vec<El> = Health::ALL
        .into_iter()
        .zip(STOPS)
        .map(|(health, key)| {
            let current = standing.manual() && standing.known() == Some(health);
            popup::choice(key, health.label(), None, lead(dot(health)), check(current), move |state, tx| state.save_health(Some(Some(health)), tx)).checked(current)
        })
        .collect();
    let auto = !standing.manual();
    content.push(
        popup::choice("health-auto", messages::web_projects_health_auto(), Some(messages::web_projects_health_auto_hint()), lead(el().size(8.0, 8.0).radius(4.0).border(1.0, contrast().alpha(0.4))), check(auto), |state, tx| {
            state.save_health(Some(None), tx)
        })
        .checked(auto),
    );
    content.push(popup::below(
        popup::field(note, NOTE, messages::web_projects_health_note_placeholder(), messages::web_projects_health_note_placeholder())
            .on_edit(|state: &mut State| state.health.note.as_mut().unwrap())
            .on_submit(|state: &mut State, tx| state.save_health(None, tx)),
    ));
    Some(popup::surface("health-menu", messages::web_projects_health_title(), 336.0, (TRIGGER, Side::Bottom, Align::Start), State::close_health, content))
}

/// The project page with its health open.
pub fn scene(state: &mut State) {
    let tx = &mut Tx::default();
    state.show_project("farnquadrat", tx);
    state.open_health(tx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Api, mock::Mock};

    #[test]
    fn picking_a_health_saves_it_a_line_alone_keeps_it_and_automatic_reads_the_tasks() {
        let mut state = State::new();
        let mut mock = Mock::new();
        state.model.data = mock.snapshot().ok();
        state.mock = Some(mock);
        let mut tx = Tx::default();
        state.show_project("glutbogen", &mut tx);
        let standing = |state: &State| {
            let project = state.model.current_project().unwrap();
            (project.standing.known().unwrap(), project.standing.manual(), project.status_text.clone())
        };
        // One blocked task: at risk by itself.
        assert_eq!(standing(&state).0, Health::AtRisk);
        assert!(!standing(&state).1);
        state.open_health(&mut tx);
        state.save_health(Some(Some(Health::OffTrack)), &mut tx);
        assert!(!state.health.is_open());
        assert_eq!(standing(&state), (Health::OffTrack, true, None));
        state.open_health(&mut tx);
        state.save_health(None, &mut tx);
        assert!(state.health.is_open(), "nothing typed, nothing sent");
        state.health.note.as_mut().unwrap().insert("Wartet auf Lea");
        state.save_health(None, &mut tx);
        assert_eq!(standing(&state), (Health::OffTrack, true, Some("Wartet auf Lea".into())));
        state.open_health(&mut tx);
        state.save_health(Some(None), &mut tx);
        assert_eq!(standing(&state), (Health::AtRisk, false, Some("Wartet auf Lea".into())));
    }
}
