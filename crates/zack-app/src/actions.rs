//! Every action once. The keys, Cmd K, a right-click and the shortcut sheet read this list.
use crate::icons;
use crate::model::*;
use crate::platform::context::{self, Entry};
use crate::state::contacts::ContactAct;
use crate::state::lists::By;
use crate::state::wiki::Do;
use crate::state::{Act, Glyph, PTab, Prop, Screen, State};
use crate::state::{plan, props, templates};
use rune::{El, Icon};
use zack_i18n::Choice;
use zack_i18n::worded;

/// What an action is about.
#[derive(Clone, Debug, PartialEq)]
pub enum On {
    Issues(Vec<String>),
    Project(String),
    Milestone(String),
    Cycle(String),
    Page(String),
    Contact(String),
    App,
}
impl On {
    pub fn title(&self) -> &'static str {
        match self {
            On::Issues(ids) if ids.len() > 1 => "Selected issues",
            On::Issues(_) => "This issue",
            On::Project(_) => "This project",
            On::Milestone(_) => t!("linear-edit.this_milestone"),
            On::Cycle(_) => t!("linear-edit.this_cycle"),
            On::Page(_) => "This page",
            On::Contact(_) => "This contact",
            On::App => "Commands",
        }
    }
}

/// One action. One that cannot run now has no row.
pub struct Row {
    pub glyph: Glyph,
    pub name: String,
    /// As the screen shows it: "S", "G I", "ret".
    pub keys: &'static str,
    /// What else finds it in Cmd K.
    pub also: &'static str,
    /// A line stands between two groups of a menu. [`AWAY`] takes something away.
    pub group: u8,
    pub act: Act,
}
const AWAY: u8 = 9;

fn row(icon: &'static Icon, name: &str, keys: &'static str, group: u8, act: Act) -> Row {
    Row {
        glyph: Glyph::Icon(icon),
        name: name.into(),
        keys,
        also: "",
        group,
        act,
    }
}

fn away(name: &str, act: Act) -> Row {
    Row {
        also: t!("actions.delete_remove"),
        ..row(&icons::X, name, "", AWAY, act)
    }
}

/// The first row of a thing opens it.
pub fn rows(s: &State, on: &On) -> Vec<Row> {
    match on {
        On::Issues(ids) => issues(s, ids),
        On::Project(id) => {
            let open = Act::OpenProject(id.clone());
            let mut out = vec![row(&icons::PROJECT, t!("actions.open"), "", 0, open)];
            out.extend(plan::rows(s, on));
            let keep = Act::Template(templates::Do::SaveProject(id.clone()));
            out.push(row(
                &icons::PAGE,
                t!("linear-edit.save_as_template"),
                "",
                2,
                keep,
            ));
            out.push(away(
                t!("actions.archive_project"),
                Act::ArchiveProject(id.clone()),
            ));
            out
        }
        On::Milestone(_) | On::Cycle(_) => plan::rows(s, on),
        On::Page(id) => page(s, id),
        On::Contact(id) => contact(s, id),
        On::App => app(s),
    }
}

fn lasting<'a>(all: impl Iterator<Item = &'a &'a Issue>) -> Vec<String> {
    all.map(|i| i.lasting().into()).collect()
}
fn issues(s: &State, ids: &[String]) -> Vec<Row> {
    let found: Vec<&Issue> = ids.iter().filter_map(|i| s.db.issue(i)).collect();
    let mut out = vec![];
    if let [i] = found[..] {
        let id = i.lasting().to_string();
        out.push(row(
            &icons::RIGHT,
            t!("actions.open"),
            "ret",
            0,
            Act::Open(id.clone()),
        ));
        if s.open.is_none() {
            let peek = Act::Peek(id.clone());
            out.push(row(
                &icons::SEARCH,
                t!("actions.peek"),
                t!("actions.space"),
                0,
                peek,
            ));
            out.push(row(
                &icons::CHECK,
                t!("actions.select"),
                "X",
                0,
                Act::Pick(id.clone()),
            ));
        }
        if i.draft {
            let yes = Act::Approve(id.clone());
            out.push(row(&icons::CHECK, t!("actions.approve"), "", 1, yes));
            out.push(away(t!("actions.discard_draft"), Act::Discard(id)));
        }
        let link = Act::CopyLink(i.id.clone());
        out.push(row(&icons::LINK, t!("actions.copy_link"), "", 2, link));
    }
    // A draft only waits for a yes or a no.
    let ids = lasting(found.iter().filter(|i| !i.draft));
    if !ids.is_empty() {
        let prop = |glyph, name, keys, p| Row {
            glyph,
            ..row(&icons::X, name, keys, 1, Act::PropMenu(p, ids.clone()))
        };
        out.extend([
            prop(
                Glyph::Ring(St::Working),
                t!("actions.status"),
                "S",
                Prop::Status,
            ),
            prop(Glyph::Prio(3), t!("actions.priority"), "P", Prop::Priority),
            prop(
                Glyph::Icon(&icons::USER),
                t!("actions.assign_to"),
                "A",
                Prop::Who,
            ),
            prop(
                Glyph::Icon(&icons::CALENDAR),
                t!("actions.due_date"),
                "D",
                Prop::Due,
            ),
            prop(
                Glyph::Icon(&icons::PROJECT),
                t!("actions.project"),
                "",
                Prop::Project,
            ),
        ]);
        out.extend(props::rows(s, &ids));
    }
    if let [i] = found[..]
        && !i.draft
    {
        let keep = templates::Do::SaveIssue(i.lasting().into());
        let keep = Act::Template(keep);
        out.push(row(
            &icons::PAGE,
            t!("linear-edit.save_as_template"),
            "",
            2,
            keep,
        ));
        out.push(away(
            t!("actions.archive_issue"),
            Act::Archive(i.id.clone()),
        ));
    }
    let running = |i: &&&Issue| s.db.takes(i, Stored::Canceled);
    let ids = lasting(found.iter().filter(running));
    if !ids.is_empty() {
        let name = match ids.len() {
            1 => t!("actions.cancel_issue").into(),
            n => t!("actions.cancel_issues", n = n),
        };
        out.push(away(&name, Act::Cancel(ids)));
    }
    out.sort_by_key(|r| r.group);
    out
}

fn page(s: &State, id: &str) -> Vec<Row> {
    let Some(p) = s.db.page(id) else {
        return vec![];
    };
    let act = |name, icon, group, act| row(icon, name, "", group, Act::Wiki(act));
    let id = || id.to_string();
    let mut out = vec![
        row(&icons::PAGE, t!("actions.open"), "", 0, Act::OpenPage(id())),
        act(
            t!("actions.new_page_inside"),
            &icons::PLUS,
            1,
            Do::New(Some(id()), p.private),
        ),
        act(t!("actions.rename"), &icons::PAGE, 1, Do::Rename(id())),
    ];
    if p.parent.is_some() && p.part_of.is_none() {
        let top = Do::Move(id(), None);
        out.push(act(t!("actions.move_to_the_top"), &icons::PAGE, 1, top));
    }
    out.push(away(t!("actions.archive"), Act::Wiki(Do::Archive(id()))));
    out
}

fn contact(s: &State, id: &str) -> Vec<Row> {
    use ContactAct::*;
    let Some(c) = s.db.contact(id) else {
        return vec![];
    };
    let id = || id.to_string();
    let act = |name, icon, keys, group, act| row(icon, name, keys, group, Act::Contact(act));
    let mut out = vec![
        act(t!("actions.open"), &icons::RIGHT, "ret", 0, Open(id())),
        act(t!("actions.stage"), &icons::SIGNAL, "S", 1, StageMenu(id())),
        act(t!("actions.owner"), &icons::USER, "A", 1, OwnerMenu(id())),
    ];
    // Private means whoever added it alone, so nobody else may look after it.
    let mine = c.private || c.owner.is_empty() || s.db.is_mine(&c.owner);
    if mine && s.db.is_mine(&c.creator) {
        let name = if c.private {
            t!("actions.share_with_everyone")
        } else {
            t!("actions.make_private")
        };
        out.push(act(name, &icons::LOCK, "", 2, Private(id(), !c.private)));
    }
    out.push(away(
        t!("actions.remove_from_project"),
        Act::Contact(Archive(id())),
    ));
    out
}

fn app(s: &State) -> Vec<Row> {
    use Screen::*;
    let c = |icon, name: &str, keys, act| row(icon, name, keys, 0, act);
    let go =
        |icon, name: &str, keys, to| c(icon, &t!("actions.go_to", name = name), keys, Act::Go(to));
    let roadmap = Act::ProjectTab(PTab::Roadmap);
    let mut v = vec![
        c(
            &icons::PLUS,
            t!("actions.new_issue"),
            "C",
            Act::New(String::new()),
        ),
        Row {
            also: t!("linear-edit.todo_note_notiz_private"),
            ..c(
                &icons::BOLT,
                t!("linear-edit.quick_capture"),
                "Q",
                Act::Capture,
            )
        },
        Row {
            also: t!("linear-edit.ticktick_csv_todo_backup_tasks_importieren"),
            ..c(
                &icons::ARROWDOWN,
                t!("linear-edit.import_from_ticktick"),
                "",
                Act::PickImport,
            )
        },
        go(&icons::INBOX, t!("actions.inbox"), "G I", Inbox),
        go(&icons::USER, t!("actions.my_issues"), "G M", My),
        go(&icons::ISSUES, t!("actions.all_issues"), "G A", Issues),
        go(&icons::PROJECT, t!("actions.projects"), "G P", Projects),
        go(&icons::VIEWS, t!("actions.views"), "G V", Views),
        go(&icons::WIKI, t!("actions.wiki_memory"), "G W", Wiki),
        go(&icons::KEY, t!("actions.agents_vault"), "G K", Agents),
        c(&icons::CAL2, t!("actions.open_roadmap"), "", roadmap),
        c(
            &icons::PROJECT,
            t!("actions.new_project"),
            "",
            Act::NewProject,
        ),
        Row {
            also: t!("linear-edit.sprint_zyklus"),
            ..c(
                &icons::CYCLE,
                t!("linear-edit.new_cycle"),
                "",
                plan::Do::NewCycle(String::new()).into(),
            )
        },
    ];
    if s.proj.is_some() {
        let keys = if s.on_contacts() { "N" } else { "" };
        let act = Act::Contact(ContactAct::Start);
        v.push(c(&icons::USERS, t!("actions.add_contact"), keys, act));
    }
    if s.screen == Issues {
        v.push(c(
            &icons::FILTER,
            t!("actions.filter"),
            "F",
            Act::FilterMenu,
        ));
    }
    let layout = match (s.screen, s.on_contacts()) {
        (_, true) => {
            let on = s.contacts.board;
            Some((on, Act::Contact(ContactAct::Board(!on))))
        }
        (Issues | My, _) => Some((s.board, Act::Board(!s.board))),
        _ => None,
    };
    if let Some((board, act)) = layout {
        let (icon, name) = if board {
            (&icons::LIST, t!("actions.show_as_list"))
        } else {
            (&icons::BOARD, t!("actions.show_as_board"))
        };
        v.push(c(icon, name, "V", act));
    }
    if matches!(s.screen, Issues | My) {
        let by = |icon, verb, act: fn(By) -> Act| {
            By::ALL.map(|(by, name)| {
                c(
                    icon,
                    &t!(
                        "actions.by",
                        verb = verb,
                        what = zack_i18n::lower(&worded(name))
                    ),
                    "",
                    act(by),
                )
            })
        };
        v.extend(by(&icons::LIST, t!("actions.group"), Act::GroupBy));
        v.extend(by(&icons::ARROWDOWN, t!("actions.sort"), Act::SortBy));
    }
    let theme = Act::ThemePicker;
    let sounds = t!(
        "actions.turn_sounds",
        t = if s.sounds {
            t!("actions.off")
        } else {
            t!("actions.on")
        }
    );
    if s.shell.away.is_none() {
        v.push(c(
            &icons::COPY,
            t!("actions.copy_connect_prompt"),
            "",
            Act::CopyPrompt,
        ));
    }
    v.extend([
        Row {
            also: t!("actions.light_dark_color"),
            ..c(
                &icons::PALETTE,
                t!("actions.theme_and_accent"),
                t!("actions.shift_v"),
                theme,
            )
        },
        c(&icons::PALETTE, &sounds, "", Act::Sounds),
    ]);
    // Each language is named in itself, so it is found from either side.
    v.extend(
        [
            (t!("actions.language_of_the_system_sprache"), Choice::System),
            (t!("actions.language_english"), Choice::English),
            (t!("actions.sprache_deutsch"), Choice::German),
        ]
        .map(|(name, to)| c(&icons::PALETTE, name, "", Act::Language(to))),
    );
    if s.demo {
        v.push(c(&icons::PLUG, t!("actions.sign_in"), "", Act::SignIn));
    }
    v.extend([
        c(
            &icons::UNDO,
            t!("actions.undo"),
            "Z",
            Act::Undo { sure: false },
        ),
        c(&icons::PANEL, t!("actions.sidebar"), "[", Act::Mini),
        c(
            &icons::CMD,
            t!("actions.keyboard_shortcuts"),
            "?",
            Act::Shortcuts,
        ),
        c(
            &icons::CYCLE,
            t!("actions.check_for_updates"),
            "",
            Act::CheckUpdates,
        ),
    ]);
    if s.live.is_none() {
        let (offline, reset) = (Act::ToggleOffline, Act::ResetDemo);
        v.extend([
            c(
                &icons::OFF,
                t!("actions.demo_toggle_offline_state"),
                "",
                offline,
            ),
            c(
                &icons::UNDO,
                t!("actions.demo_reset_the_sample_data"),
                "",
                reset,
            ),
        ]);
    }
    v
}

pub fn by_key(s: &State, on: &On, keys: &str) -> Option<Act> {
    let row = rows(s, on).into_iter().find(|r| r.keys == keys);
    row.map(|r| r.act)
}

/// The issue or contact that is open or under the cursor.
pub fn one(s: &State) -> On {
    let id = s.meant();
    if s.open.is_none() && s.on_contacts() {
        On::Contact(id)
    } else {
        On::Issues(vec![id])
    }
}
/// The same, or what is selected. On a page of its own it is what the page shows.
pub fn current(s: &State) -> On {
    if s.open.is_none() && s.is_list() && !s.sel.is_empty() {
        return On::Issues(s.sel.iter().cloned().collect());
    }
    if s.open.is_some() || s.on_contacts() || s.is_list() && s.db.issue(&s.cur).is_some() {
        return one(s);
    }
    match (s.screen, &s.proj) {
        (Screen::Projects, Some(p)) => On::Project(p.clone()),
        (Screen::Wiki, _) => On::Page(s.page.clone()),
        _ => On::App,
    }
}

/// A right-click on `e` offers the actions of what it stands for, or of everything selected with it.
pub fn menu(e: El, on: On) -> El {
    context::menu(e, move |s| {
        let marked = |id: &String| s.sel.contains(id);
        match &on {
            On::Issues(ids) if ids.iter().all(marked) => {
                entries(s, &On::Issues(s.sel.iter().cloned().collect()))
            }
            on => entries(s, on),
        }
    })
}
fn entries(s: &State, on: &On) -> Vec<Entry> {
    let mut out = vec![];
    let mut group = 0;
    for r in rows(s, on) {
        if std::mem::replace(&mut group, r.group) != r.group {
            out.push(Entry::Line);
        }
        let more = s.choices(&r.act);
        out.push(if !more.is_empty() {
            let more = more.into_iter();
            let more = more.map(|m| Entry::act(m.text, m.act).checked(m.on));
            Entry::more(r.name, more.collect())
        } else {
            let e = Entry::act(r.name, r.act).keys(r.keys);
            if r.group == AWAY { e.danger() } else { e }
        });
    }
    out
}
