use crate::{
    Pick, Picker, Screen, State, Submitted,
    api::{Edit, Status, Task},
};
use rune::{TextEdit, Tx};

pub const NAVIGATION: &[(char, Screen)] = &[
    ('h', Screen::Today),
    ('n', Screen::Pinnwand),
    ('i', Screen::Inbox),
    ('b', Screen::Backlog),
    ('p', Screen::Projects),
    ('u', Screen::Project),
    ('m', Screen::Agents),
    ('a', Screen::Alle),
    ('t', Screen::Team),
    ('w', Screen::Wiki),
    ('v', Screen::Verlauf),
    ('z', Screen::Zeit),
];

pub type Shortcut = (&'static str, &'static str);
pub const SHORTCUTS: &[(&str, &[Shortcut])] = &[
    (
        "Allgemein",
        &[
            ("Mod+K oder /", "Befehle und Suche"),
            ("C oder Mod+N / Mod+T", "Neue Aufgabe"),
            ("T", "Transkript ablegen"),
            ("Z", "Rückgängig"),
            ("[", "Seitenleiste ein/aus"),
            ("?", "Tastenkürzel"),
            ("Esc", "Schließen"),
            ("Mod+Umschalt+O", "Im Browser öffnen"),
        ],
    ),
    (
        "Navigation",
        &[
            ("G H · G N · G I · G B", "Heute, Pinnwand, Inbox, Backlog"),
            ("G P · G U · G A · G T", "Projekte, aktuelles Projekt, Alle, Team"),
            ("G V · G W · G M", "Verlauf, Wiki, Agents"),
            ("G L · G O · G E · G R", "Liste, Board, Tabelle, Graph"),
            ("Mod+1–9", "Über die Seitenleiste springen"),
        ],
    ),
    (
        "Administration",
        &[
            ("G S", "Einstellungen öffnen"),
            ("N", "Neuer Agent unter Agents"),
            ("Umschalt+N", "Neues Projekt unter Projekte"),
            ("1–3", "Projektaufgaben, Timeline und Graph"),
            ("+ / −", "Timeline-Zeitraum ändern"),
        ],
    ),
    (
        "Liste und Aufgabe",
        &[
            ("J/K oder ↑/↓", "Nächste / vorige Aufgabe"),
            ("←/→", "Vorige / nächste Spalte"),
            ("Umschalt+←/→", "Aufgabe im Board verschieben"),
            ("Enter", "Details öffnen"),
            ("X", "Erledigt / Entwurf verwerfen"),
            ("S", "Starten / pausieren"),
            ("B", "In den Backlog"),
            ("A", "Zuweisen / freigeben"),
            ("P / #", "Priorität / Projekt"),
            ("D", "Für Tag einplanen"),
            ("N", "Aufgabe von der Pinnwand nehmen"),
            ("H / V / W", "In Heute holen / verlängern / weg damit"),
            ("1–4", "Antwortoption wählen"),
            ("Mod+Enter", "Weitere Aufgabe / Kommentar senden"),
        ],
    ),
    ("Wiki", crate::wiki::SHORTCUTS),
    (
        "Inbox",
        &[
            ("1–4", "Option der Karte wählen"),
            ("→ / ←", "Ja (→) oder Nein / nicht jetzt (←)"),
            ("↓ / J / ↑ / K", "Nächste / vorige Karte"),
            ("Enter / D / R / O", "Karte: Details (Enter, D), eigene Antwort (R), öffnen (O)"),
        ],
    ),
    (
        "Zeit",
        &[
            ("Umschalt+T", "Timer starten oder stoppen"),
            ("G Z", "Zeit"),
        ],
    ),
];

#[derive(Default)]
pub struct Shell {
    pub help: bool,
    pub compact: bool,
    navigate_until: Option<f64>,
    pub clock: f64,
}

impl Shell {
    pub fn cancel_navigation(&mut self) {
        self.navigate_until = None;
    }

    /// A G sequence was started and waits for its second key.
    pub fn navigating(&self) -> bool {
        self.navigate_until.is_some_and(|until| self.clock <= until)
    }
}

#[derive(Clone, Copy)]
pub enum TaskCommand {
    Status(Status),
    Assign,
    Priority,
    Project,
    Block,
    Open,
}

pub fn context_task(state: &State) -> Option<Task> {
    state
        .panel
        .as_ref()
        .map(|panel| panel.task.clone())
        .or_else(|| {
            if state.model.screen == Screen::Alle && state.model.board {
                state
                    .model
                    .tasks()
                    .into_iter()
                    .find(|task| Some(task.num) == state.lists.board_selected)
                    .cloned()
            } else {
                state.model.selected_task()
            }
        })
}

pub fn task_commands(task: &Task, panel_open: bool) -> Vec<(&'static str, TaskCommand)> {
    use TaskCommand as Command;
    let mut list = Vec::new();
    if task.status == Status::Draft {
        list.push(("Entwurf freigeben", Command::Status(Status::Todo)));
        list.push(("Entwurf verwerfen", Command::Status(Status::Done)));
    } else if task.status == Status::Done {
        list.push(("Wieder öffnen", Command::Status(Status::Todo)));
    } else if task.status != Status::Trash {
        list.push(("Als erledigt markieren", Command::Status(Status::Done)));
        list.push(if task.status == Status::Doing {
            ("Pausieren", Command::Status(Status::Todo))
        } else {
            ("Starten", Command::Status(Status::Doing))
        });
        if task.status != Status::Backlog {
            list.push(("In den Backlog", Command::Status(Status::Backlog)));
        }
    }
    list.extend([
        ("Zuweisen …", Command::Assign),
        ("Priorität ändern …", Command::Priority),
        ("In anderes Projekt …", Command::Project),
        (
            if task.blocker.is_some() {
                "Blocker aufheben"
            } else {
                "Blocker setzen …"
            },
            Command::Block,
        ),
    ]);
    if !panel_open {
        list.push(("Details öffnen", Command::Open));
    }
    if !matches!(task.status, Status::Trash | Status::Draft) {
        list.push(("In den Papierkorb", Command::Status(Status::Trash)));
    }
    list
}

impl State {
    pub fn toggle_rail(&mut self, _: &mut Tx) {
        self.shell.compact = !self.shell.compact;
    }

    pub fn open_help(&mut self, tx: &mut Tx) {
        self.palette = None;
        self.shell.help = true;
        tx.focus("help-close", true);
    }

    pub fn alle_view(&mut self, key: char, tx: &mut Tx) {
        self.model.graph = key == 'r';
        self.model.board = key == 'o';
        self.model.table = key == 'e';
        self.show(Screen::Alle, tx);
    }

    pub fn sequence_key(&mut self, key: char, tx: &mut Tx) -> bool {
        if self
            .shell
            .navigate_until
            .take()
            .is_some_and(|until| self.shell.clock <= until)
        {
            if let Some((_, screen)) = NAVIGATION.iter().find(|(letter, screen)| *letter == key && self.screen_visible(*screen)) {
                if *screen == Screen::Project {
                    let slug = self.model.project.clone().or_else(|| {
                        self.model
                            .data
                            .as_ref()?
                            .projects
                            .first()
                            .map(|project| project.slug.clone())
                    });
                    if let Some(slug) = slug {
                        self.show_project(&slug, tx);
                    }
                } else {
                    self.show(*screen, tx);
                }
                return true;
            }
            if matches!(key, 'l' | 'o' | 'e' | 'r') {
                self.alle_view(key, tx);
                return true;
            }
            if key == 's' {
                self.open_settings(tx);
                return true;
            }
        }
        if key == 'g' && !tx.key_repeat() {
            self.shell.navigate_until = Some(self.shell.clock + 1.0);
            return true;
        }
        false
    }

    pub fn run_task_command(&mut self, num: u32, action: TaskCommand, tx: &mut Tx) {
        let Some(task) = context_task(self).filter(|task| task.num == num) else {
            return;
        };
        let pick = match action {
            TaskCommand::Status(status) => return self.task_status(task, status, tx),
            TaskCommand::Open => return self.open_task(num, tx),
            TaskCommand::Block if task.blocker.is_some() => {
                return self.submit(Edit::Unblock(task), Submitted::None, tx);
            }
            TaskCommand::Block => {
                self.open_task(num, tx);
                if let Some(panel) = &mut self.panel {
                    panel.blocking = Some(TextEdit::default());
                }
                tx.focus("block-text", true);
                return;
            }
            TaskCommand::Assign => Pick::Assign(task),
            TaskCommand::Priority => Pick::Priority(task),
            TaskCommand::Project => Pick::Project(task),
        };
        self.picker = Some(Picker { pick, selected: 0 });
    }
}
