use super::*;
use crate::{
    Submitted,
    api::{Edit, Project, Snapshot, Status, Task, Undo, projects::ProjectEdit},
};
use chrono::Utc;

pub const SHORTCUTS: &[(&str, &str)] = &[
    ("G P", "Projekte"),
    ("Shift+N", "Neues Projekt"),
    ("1–3", "Aufgaben, Timeline, Graph"),
];

const TIERS: [(&str, &str); 3] = [
    ("firma", "Firma"),
    ("produkt", "Produkte"),
    ("beratung", "Beratung"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Tasks,
    Timeline,
    Graph,
}

struct NewProject {
    name: TextEdit,
    tier: &'static str,
    parent: Option<(String, String)>,
}

#[derive(Default)]
pub struct Projects {
    pub tab: Tab,
    create: Option<NewProject>,
    menu: Option<String>,
    selected: Option<String>,
    stand: Option<TextEdit>,
    error: Option<String>,
    pub task_side: Option<&'static str>,
}

pub enum Action {
    Created(String),
    Stand,
    Focus,
    Archive(String),
    TimelineAdded(u8),
    TimelineRemoved(String),
    Undo,
}

pub struct AdminUndo {
    pub message: String,
    pub undo: Undo,
    pub until: f64,
}

impl State {
    pub fn reset_project_view(&mut self) {
        self.projects.tab = Tab::Tasks;
        self.projects.task_side = None;
        self.timeline.reset_view();
    }

    pub fn close_project_forms(&mut self) {
        self.projects.create = None;
        self.projects.stand = None;
        self.projects.menu = None;
        self.projects.error = None;
    }

    pub fn new_project(&mut self, tx: &mut Tx) {
        let tier = self
            .projects
            .selected
            .as_ref()
            .and_then(|slug| {
                self.model
                    .data
                    .as_ref()?
                    .projects
                    .iter()
                    .find(|p| &p.slug == slug)
            })
            .map(project_tier)
            .unwrap_or("firma");
        self.project_create_form(tier, None, tx);
    }

    fn project_create_form(
        &mut self,
        tier: &'static str,
        parent: Option<(String, String)>,
        tx: &mut Tx,
    ) {
        self.projects.create = Some(NewProject {
            name: TextEdit::default(),
            tier,
            parent,
        });
        self.projects.menu = None;
        self.projects.error = None;
        tx.focus("project-name", true);
    }

    fn create_project(&mut self, tx: &mut Tx) {
        let Some(form) = &self.projects.create else {
            return;
        };
        let name = form.name.text.trim();
        if name.is_empty() {
            self.close_project_form(tx);
            return;
        }
        let Some(data) = self.model.data.as_ref() else {
            return;
        };
        let slug =
            super::agents::slugify(name, |slug| data.projects.iter().any(|p| p.slug == slug));
        let edit = ProjectEdit::Create {
            slug: slug.clone(),
            name: name.into(),
            tier: form.tier.into(),
            parent: form.parent.as_ref().map(|(slug, _)| slug.clone()),
        };
        self.projects.error = None;
        self.submit(
            Edit::Project(edit),
            Submitted::Project(Action::Created(slug)),
            tx,
        );
    }

    fn edit_stand(&mut self, tx: &mut Tx) {
        let mut stand = TextEdit::default();
        stand.text = self
            .model
            .current_project()
            .and_then(|p| p.status_text.clone())
            .unwrap_or_default();
        self.projects.stand = Some(stand);
        self.projects.error = None;
        tx.focus("project-stand-text", true);
    }

    fn save_stand(&mut self, tx: &mut Tx) {
        let Some((project, stand)) = self
            .model
            .current_project()
            .zip(self.projects.stand.as_ref())
        else {
            return;
        };
        let text = stand.text.trim();
        if text == project.status_text.as_deref().unwrap_or("") {
            self.close_project_form(tx);
            return;
        }
        if stand.text.encode_utf16().count() > 600 {
            self.projects.error = Some("Höchstens 600 Zeichen.".into());
            return;
        }
        self.submit(
            Edit::Project(ProjectEdit::Status {
                slug: project.slug.clone(),
                text: text.into(),
            }),
            Submitted::Project(Action::Stand),
            tx,
        );
    }

    pub fn close_project_form(&mut self, tx: &mut Tx) -> bool {
        if self.projects.stand.take().is_some() {
            self.projects.error = None;
            tx.focus("project-stand-edit", true);
            return true;
        }
        if let Some(form) = self.projects.create.take() {
            self.projects.error = None;
            let key = form
                .parent
                .map(|(slug, _)| format!("project-menu-{slug}"))
                .unwrap_or_else(|| format!("create-{}", form.tier));
            tx.focus(key, true);
            return true;
        }
        self.projects.menu.take().is_some()
    }

    pub fn project_edited(&mut self, action: Action, undo: Option<Undo>, tx: &mut Tx) {
        match action {
            Action::Created(slug) => {
                self.projects.create = None;
                self.projects.selected = Some(slug.clone());
                tx.focus(format!("project-open-{slug}"), true);
            }
            Action::Stand => {
                self.projects.stand = None;
                tx.focus("project-stand-edit", true);
            }
            Action::Focus => {}
            Action::Archive(name) => {
                self.projects.menu = None;
                self.offer_admin_undo(format!("„{name}“ archiviert"), undo, tx);
            }
            Action::TimelineAdded(level) => {
                self.timeline.entry_added(level);
                tx.focus("timeline-title", true);
            }
            Action::TimelineRemoved(title) => {
                self.offer_admin_undo(format!("„{title}“ entfernt"), undo, tx);
            }
            Action::Undo => {
                self.notice("Rückgängig gemacht.".into(), tx);
            }
        }
        self.projects.error = None;
    }

    pub fn project_edit_failed(&mut self, error: String) {
        self.projects.error = Some(error);
    }

    pub fn offer_admin_undo(&mut self, message: String, undo: Option<Undo>, tx: &mut Tx) {
        if let Some(undo) = undo {
            let until = tx.clock() + 6.0;
            self.admin_undo = Some(AdminUndo {
                message,
                undo,
                until,
            });
            tx.wake_at_key(rune::WakeKey::new(34), until);
        } else {
            self.notice(message, tx);
        }
    }

    pub fn do_admin_undo(&mut self, tx: &mut Tx) {
        if self.pending.is_some() {
            return;
        }
        if let Some(undo) = self.admin_undo.take() {
            self.submit(Edit::Undo(undo.undo), Submitted::Project(Action::Undo), tx);
        }
    }

    pub fn load_project_tasks(&mut self) {
        if let Some(project) = self.model.current_project() {
            self.load(crate::api::Page::ProjectTasks(project.slug.clone()));
        }
    }

    pub fn show_project_tab(&mut self, tab: Tab, tx: &mut Tx) {
        if self.projects.tab != tab {
            self.projects.tab = tab;
            match tab {
                Tab::Timeline => self.load_timeline(),
                Tab::Graph => self.load_graph(),
                Tab::Tasks => self.load_project_tasks(),
            }
            tx.scroll_to_instant("project-page-scroll", 0.0, 0.0);
        }
    }

    pub fn project_column(&mut self, side: &'static str, tx: &mut Tx) {
        let tasks = self.model.tasks();
        if let Some(index) = tasks
            .iter()
            .position(|t| t.side.as_deref().unwrap_or("produkt") == side)
        {
            let key = tasks[index].row_key();
            self.model.selected = index;
            tx.blur();
            tx.scroll_into_view(key);
        }
    }

    pub fn select_project_task(&mut self, delta: isize, tx: &mut Tx) {
        let tasks = self.model.tasks();
        let Some(current) = tasks.get(self.model.selected) else {
            return;
        };
        let side = current.side.as_deref().unwrap_or("produkt");
        let indices: Vec<_> = tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.side.as_deref().unwrap_or("produkt") == side)
            .map(|(index, _)| index)
            .collect();
        let index = indices
            .iter()
            .position(|i| *i == self.model.selected)
            .unwrap_or(0);
        let next = indices[index.saturating_add_signed(delta).min(indices.len() - 1)];
        let key = tasks[next].row_key();
        self.model.selected = next;
        tx.scroll_into_view(key);
    }

    pub fn move_project_row(&mut self, delta: isize, tx: &mut Tx) {
        let Some(data) = &self.model.data else { return };
        let rows: Vec<_> = TIERS
            .into_iter()
            .flat_map(|(tier, _)| roots(data, tier))
            .flat_map(|project| std::iter::once(project).chain(children(data, project)))
            .collect();
        if rows.is_empty() {
            return;
        }
        let current = rows
            .iter()
            .position(|p| Some(&p.slug) == self.projects.selected.as_ref());
        let index = current.map_or_else(
            || if delta > 0 { 0 } else { rows.len() - 1 },
            |index| index.saturating_add_signed(delta).min(rows.len() - 1),
        );
        self.projects.selected = Some(rows[index].slug.clone());
        let key = format!("project-open-{}", rows[index].slug);
        tx.focus(&key, true);
        tx.scroll_into_view(key);
    }
}

fn project_tier(project: &Project) -> &'static str {
    match project.tier.as_deref() {
        Some("produkt") => "produkt",
        Some("beratung") => "beratung",
        _ => "firma",
    }
}

fn tier_caption(tier: &str) -> &'static str {
    match tier {
        "produkt" => "Produkt",
        "beratung" => "Beratung",
        _ => "Firma",
    }
}

pub(super) fn is_root(data: &Snapshot, project: &Project) -> bool {
    !data
        .projects
        .iter()
        .any(|parent| Some(&parent.id) == project.parent_id.as_ref())
}

fn roots<'a>(data: &'a Snapshot, tier: &'a str) -> impl Iterator<Item = &'a Project> {
    data.projects
        .iter()
        .filter(move |p| project_tier(p) == tier && is_root(data, p))
}

pub fn children<'a>(data: &'a Snapshot, project: &'a Project) -> impl Iterator<Item = &'a Project> {
    data.projects
        .iter()
        .filter(move |p| p.parent_id.as_ref() == Some(&project.id))
}

fn open_count(data: &Snapshot, project: &Project, side: Option<&str>) -> usize {
    if let Some(open) = &project.open {
        return match side {
            Some("sales") => open.sales,
            Some("produkt") => open.produkt,
            _ => open.total,
        };
    }
    data.tasks
        .iter()
        .filter(|task| {
            data.project(task).is_some_and(|p| p.id == project.id)
                && side.is_none_or(|side| task.side.as_deref() == Some(side))
                && matches!(
                    task.status,
                    Status::Backlog | Status::Todo | Status::Doing | Status::Review
                )
        })
        .count()
}

fn age_days(project: &Project) -> Option<i64> {
    project
        .status_at
        .as_deref()
        .and_then(crate::api::parse_time)
        .map(|at| (Utc::now() - at).num_days().max(0))
}

fn project_row(state: &State, data: &Snapshot, project: &Project, nested: bool) -> El {
    let count = open_count(data, project, None);
    let menu_open = state.projects.menu.as_ref() == Some(&project.slug);
    let slug = project.slug.clone();
    let nav_slug = slug.clone();
    let menu_slug = slug.clone();
    let focused = slug.clone();
    let selected = state.projects.selected.as_ref() == Some(&slug);
    let mut button = row()
        .key(format!("project-open-{slug}"))
        .role("button")
        .label(&project.name)
        .focusable(true)
        .press_on_return()
        .grow(1.0)
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .radius(12.0)
        .center_y()
        .hover_fill(fill_1())
        .a11y_selected(selected)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_focus_change(move |s: &mut State, focus, _| {
            if focus {
                s.projects.selected = Some(focused.clone());
            }
        })
        .on_press_tx(move |s: &mut State, tx| s.show_project(&nav_slug, tx))
        .child(bead(project_hue(Some(data), project), 8.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(label(&project.name, STRONG, text_1()).wrap())
                .child(
                    label(
                        project
                            .status_text
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Noch kein Stand"),
                        META,
                        if age_days(project).is_some_and(|d| d < 7) {
                            text_2()
                        } else {
                            text_3()
                        },
                    )
                    .wrap()
                    .max_lines(2),
                ),
        )
        .child(label(
            if count == 0 {
                "Nichts offen".into()
            } else {
                format!("{count} offen")
            },
            META,
            text_2(),
        ));
    if selected {
        button = lit(button);
    }
    let mut row_item = col()
        .w_full()
        .gap(4.0)
        .pl(if nested { 22.0 } else { 0.0 })
        .child(
            row().w_full().center_y().gap(6.0).child(button).child(
                ghost(
                    &format!("project-menu-{slug}"),
                    "···",
                    None,
                    move |s, _| {
                        s.projects.menu = (!menu_open).then(|| menu_slug.clone());
                    },
                )
                .label("Projektaktionen")
                .help("Projektaktionen"),
            ),
        );
    if menu_open {
        let archive_slug = slug.clone();
        let name = project.name.clone();
        let mut actions = row().gap(7.0).pl(14.0);
        if project.parent_id.is_none() {
            let parent = (slug.clone(), project.name.clone());
            let tier = project_tier(project);
            actions = actions.child(ghost(
                &format!("project-child-{slug}"),
                "Unterprojekt anlegen",
                Some(&icons::PLUS),
                move |s, tx| s.project_create_form(tier, Some(parent.clone()), tx),
            ));
        }
        row_item = row_item.child(
            actions.child(
                ghost(
                    &format!("project-archive-{slug}"),
                    "Archivieren",
                    None,
                    move |s, tx| {
                        s.submit(
                            Edit::Project(ProjectEdit::Archive(archive_slug.clone())),
                            Submitted::Project(Action::Archive(name.clone())),
                            tx,
                        )
                    },
                )
                .disabled(state.pending.is_some()),
            ),
        );
    }
    row_item
}

fn new_project_row(state: &State, form: &NewProject) -> El {
    tile(col().w_full().padding(10.0).gap(6.0).radius(14.0))
        .child(
            label(
                form.parent.as_ref().map_or_else(
                    || format!("Projekt in {}", tier_caption(form.tier)),
                    |(_, name)| format!("Unterprojekt von {name}"),
                ),
                META_STRONG,
                text_2(),
            )
            .wrap(),
        )
        .child(
            input(
                &form.name,
                "project-name",
                "Name",
                if form.parent.is_some() {
                    "Name des Unterprojekts"
                } else {
                    "Name des Projekts"
                },
            )
            .max_len(120)
            .on_edit(|s: &mut State| &mut s.projects.create.as_mut().unwrap().name)
            .on_submit(State::create_project),
        )
        .children(
            state
                .projects
                .error
                .as_ref()
                .map(|text| label(text, META, glut()).wrap().role("status")),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.0)
                .child(ghost("project-cancel", "Abbrechen", None, |s, tx| {
                    s.close_project_form(tx);
                }))
                .child(
                    ghost("create-project", "Anlegen", None, State::create_project)
                        .disabled(state.pending.is_some()),
                ),
        )
}

pub fn index(state: &State, _look: Look) -> El {
    let data = state.model.data.as_ref().unwrap();
    let mut list = super::pages::scroller("projects-list").gap(20.0);
    for (tier, caption) in TIERS {
        let roots: Vec<_> = roots(data, tier).collect();
        let count = roots
            .iter()
            .map(|p| 1 + children(data, p).count())
            .sum::<usize>();
        let mut group = col().w_full().gap(4.0).child(section(caption, Some(count)));
        for project in roots {
            group = group.child(project_row(state, data, project, false));
            for child in children(data, project) {
                group = group.child(project_row(state, data, child, true));
            }
            if let Some(form) = state.projects.create.as_ref().filter(|form| {
                form.parent
                    .as_ref()
                    .is_some_and(|(slug, _)| slug == &project.slug)
            }) {
                group = group.child(col().w_full().pl(22.0).child(new_project_row(state, form)));
            }
        }
        group = group.child(
            match state
                .projects
                .create
                .as_ref()
                .filter(|form| form.tier == tier && form.parent.is_none())
            {
                Some(form) => new_project_row(state, form),
                None => row().pl(8.0).child(ghost(
                    &format!("create-{tier}"),
                    &format!("Projekt in {}", tier_caption(tier)),
                    Some(&icons::PLUS),
                    move |s, tx| s.project_create_form(tier, None, tx),
                )),
            },
        );
        list = list.child(group);
    }
    let missing = data
        .projects
        .iter()
        .filter(|p| age_days(p).is_none_or(|days| days >= 30))
        .count();
    let count = data.projects.len();
    let hint = format!(
        "{count} {}{}",
        if count == 1 { "Projekt" } else { "Projekte" },
        if missing > 0 {
            format!(" · {missing} ohne aktuellen Stand")
        } else {
            String::new()
        }
    );
    super::pages::page(
        "projects",
        COLUMN + 32.0,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header(
                "Projekte",
                Some(hint),
                Some(
                    ghost(
                        "new-project",
                        "Neues Projekt",
                        Some(&icons::PLUS),
                        State::new_project,
                    )
                    .help(SHORTCUTS[1].0),
                ),
            ))
            .child(list),
    )
}

fn stand(state: &State, data: &Snapshot, project: &Project) -> El {
    let has_status = project
        .status_text
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let mut card = tile(
        col()
            .key("project-stand")
            .w_full()
            .padding(14.0)
            .gap(8.0)
            .radius(18.0),
    )
    .child(
        row()
            .w_full()
            .center_y()
            .gap(6.0)
            .child(bead(project_hue(Some(data), project), 7.0))
            .child(label("Stand", TITLE, text_1()).grow(1.0))
            .children(state.projects.stand.is_none().then(|| {
                ghost(
                    "project-stand-edit",
                    if has_status {
                        "Aktualisieren"
                    } else {
                        "Stand setzen"
                    },
                    None,
                    State::edit_stand,
                )
            })),
    );
    if let Some(edit) = &state.projects.stand {
        let count = edit.text.encode_utf16().count();
        let field = well(
            text_input(edit, BODY)
                .key("project-stand-text")
                .label("Stand des Projekts")
                .w_full()
                .min_h(76.0)
                .padding(10.0)
                .radius(12.0)
                .color(text_1())
                .return_inserts_newline(true)
                .on_edit(|s: &mut State| s.projects.stand.as_mut().unwrap())
                .on_input_key(|s: &mut State, event, tx| {
                    if event.key == rune::Key::Enter && !event.mods.shift {
                        s.save_stand(tx);
                        true
                    } else {
                        false
                    }
                }),
        )
        .placeholder(
            "Was ist gerade der Stand? Kurz, für Menschen und Agents.",
            text_3(),
        );
        return card
            .child(rune::auto_grow(field, 3, 7))
            .children(
                state
                    .projects
                    .error
                    .as_ref()
                    .map(|e| label(e, META, glut()).wrap().role("status")),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(label(
                        format!("{count}/600"),
                        META,
                        if count > 600 { glut() } else { text_3() },
                    ))
                    .child(
                        label("Enter speichert · Shift+Enter neue Zeile", META, text_3())
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(ghost("stand-cancel", "Abbrechen", None, |s, tx| {
                        s.close_project_form(tx);
                    }))
                    .child(
                        ghost("stand-save", "Speichern", None, State::save_stand)
                            .disabled(state.pending.is_some() || count > 600),
                    ),
            );
    }
    if let Some(text) = project.status_text.as_deref().filter(|_| has_status) {
        let date = ago(project.status_at.as_deref()).unwrap_or_default();
        let by = data.actor(project.status_by.as_deref(), None);
        let mut meta = Vec::new();
        if let Some(actor) = by {
            meta.push(actor.display().to_owned());
        }
        if !date.is_empty() {
            meta.push(date);
        }
        if let Some(days) = age_days(project).filter(|days| *days >= 30) {
            meta.push(format!("Seit {days} Tagen nicht aktualisiert"));
        }
        card = card
            .child(
                label(
                    text,
                    LEDE,
                    if age_days(project).is_some_and(|days| days < 7) {
                        text_1()
                    } else {
                        text_2()
                    },
                )
                .wrap(),
            )
            .child(label(meta.join(" · "), META, text_3()).wrap());
    } else {
        card = card.child(
            label(
                "Noch kein Stand. Ein, zwei Sätze, was gerade läuft, helfen jedem Agent.",
                BODY,
                text_2(),
            )
            .wrap(),
        );
    }
    card
}

pub(super) fn selected_button(button: El, active: bool) -> El {
    button
        .a11y_selected(active)
        .fill(if active {
            strom().alpha(0.16)
        } else {
            fill_1()
        })
        .border(1.0, if active { strom().alpha(0.55) } else { line() })
}

fn focus_switch(state: &State, project: &Project) -> El {
    let mut group = row()
        .gap(4.0)
        .center_y()
        .child(label("Fokus", META, text_2()).pr(4.0));
    for (side, caption) in [("sales", "Sales"), ("produkt", "Produkt")] {
        let active = project.focus.as_deref() == Some(side);
        let slug = project.slug.clone();
        group = group.child(selected_button(
            ghost(
                &format!("project-focus-{side}"),
                caption,
                None,
                move |s, tx| {
                    s.submit(
                        Edit::Project(ProjectEdit::Focus {
                            slug: slug.clone(),
                            focus: (!active).then(|| side.into()),
                        }),
                        Submitted::Project(Action::Focus),
                        tx,
                    );
                },
            )
            .disabled(state.pending.is_some()),
            active,
        ));
    }
    group
}

fn project_task_groups(
    state: &State,
    data: &Snapshot,
    project: &Project,
    all: &[&Task],
    side: Option<&'static str>,
    look: Look,
) -> El {
    let mut content = col().w_full().min_w(0.0).gap(4.0);
    let mut shown = false;
    for (index, group) in std::iter::once(project)
        .chain(children(data, project))
        .enumerate()
    {
        let tasks = all
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                side.is_none_or(|side| {
                    t.side.as_deref() == Some(side) || (side == "produkt" && t.side.is_none())
                }) && data.project(t).is_some_and(|p| p.id == group.id)
            })
            .collect::<Vec<_>>();
        if tasks.is_empty() {
            continue;
        }
        shown = true;
        if index > 0 {
            content = content.child(section(&group.name, Some(tasks.len())));
        }
        for (index, task) in tasks {
            content = content.child(super::lists::task_row(state, task, index, look));
        }
    }
    if !shown {
        content = content.child(empty(
            if side.is_some() {
                "Nichts offen."
            } else {
                "Nichts offen in diesem Projekt."
            },
            &format!("project-empty-{}", side.unwrap_or("tasks")),
        ));
    }
    if let Some(side) = side {
        let caption = if side == "sales" { "Sales" } else { "Produkt" };
        content = content.child(row().child(ghost(
            &format!("project-add-{side}"),
            &format!("Aufgabe für {caption}"),
            Some(&icons::PLUS),
            move |s, tx| {
                s.open_composer(tx);
                s.projects.task_side = Some(side);
            },
        )));
    }
    content
}

pub fn view(state: &State, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else {
        return el();
    };
    let Some(project) = state.model.current_project() else {
        return col()
            .w_full()
            .items_center()
            .gap(8.0)
            .child(empty(
                "Dieses Projekt gibt es nicht oder es ist archiviert.",
                "project-unavailable",
            ))
            .child(ghost("projects-back", "Alle Projekte", None, |s, tx| {
                s.show(Screen::Projects, tx)
            }));
    };
    let product = project_tier(project) == "produkt";
    let count = open_count(data, project, None)
        + children(data, project)
            .map(|p| open_count(data, p, None))
            .sum::<usize>();
    let caption = if count == 0 {
        "Nichts offen".into()
    } else {
        format!("{count} offen")
    };
    let mut crumbs = row().w_full().gap(6.0).px(12.0).child(ghost(
        "projects-back",
        tier_caption(project_tier(project)),
        None,
        |s, tx| s.show(Screen::Projects, tx),
    ));
    if let Some(parent) = data
        .projects
        .iter()
        .find(|p| Some(&p.id) == project.parent_id.as_ref())
    {
        let slug = parent.slug.clone();
        crumbs = crumbs.child(ghost(
            "project-parent",
            &parent.name,
            Some(&icons::CHEVRON),
            move |s, tx| s.show_project(&slug, tx),
        ));
    }
    let mut tabs = row().key("project-tabs").role("tablist").gap(5.0);
    for (tab, text, key) in [
        (Tab::Tasks, "Aufgaben", "project-tab-tasks"),
        (Tab::Timeline, "Timeline", "project-tab-timeline"),
        (Tab::Graph, "Graph", "project-tab-graph"),
    ] {
        tabs = tabs.child(selected_button(
            ghost(key, text, None, move |s, tx| s.show_project_tab(tab, tx)).role("tab"),
            state.projects.tab == tab,
        ));
    }
    let body = match state.projects.tab {
        Tab::Timeline => super::timeline::view(state, data),
        Tab::Graph => super::graph::view(state, data),
        Tab::Tasks if product => {
            let all = state.model.tasks();
            let mut columns = row()
                .key("product-columns")
                .w_full()
                .flex_wrap()
                .gap(16.0)
                .items_start();
            for (side, caption) in [("sales", "Sales"), ("produkt", "Produkt")] {
                let count = open_count(data, project, Some(side))
                    + children(data, project)
                        .map(|p| open_count(data, p, Some(side)))
                        .sum::<usize>();
                let mut title = row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(label(caption, TITLE, text_1()))
                    .child(label(count.to_string(), META, text_3()));
                if project.focus.as_deref() == Some(side) {
                    title = title.child(chip(label("Fokus", META, strom())));
                }
                columns = columns.child(
                    col()
                        .w(320.0)
                        .grow(1.0)
                        .min_w(320.0)
                        .gap(5.0)
                        .child(title)
                        .child(project_task_groups(
                            state,
                            data,
                            project,
                            &all,
                            Some(side),
                            look,
                        )),
                );
            }
            columns
        }
        Tab::Tasks => project_task_groups(state, data, project, &state.model.tasks(), None, look),
    };
    let mut surface = super::pages::scroller("project-page-scroll");
    if state.projects.tab == Tab::Tasks {
        surface = surface.scroll_fade(super::lists::under_pill());
    }
    super::pages::page(
        "project-page",
        if product { 1100.0 } else { COLUMN + 32.0 },
        surface
            .gap(12.0)
            .child(crumbs)
            .child(header(&project.name, Some(caption), Some(browser_button())))
            .children(product.then(|| focus_switch(state, project)))
            .child(stand(state, data, project))
            .child(tabs)
            .child(body),
    )
}
