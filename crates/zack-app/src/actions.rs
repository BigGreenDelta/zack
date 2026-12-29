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
            On::Milestone(_) => "This milestone",
            On::Cycle(_) => "This cycle",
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
        also: "delete remove",
        ..row(&icons::X, name, "", AWAY, act)
    }
}

/// The first row of a thing opens it.
pub fn rows(s: &State, on: &On) -> Vec<Row> {
    match on {
        On::Issues(ids) => issues(s, ids),
        On::Project(id) => {
            let open = Act::OpenProject(id.clone());
            let mut out = vec![row(&icons::PROJECT, "Open", "", 0, open)];
            out.extend(plan::rows(s, on));
            let keep = Act::Template(templates::Do::SaveProject(id.clone()));
            out.push(row(&icons::PAGE, "Save as template", "", 2, keep));
            out.push(away("Archive project", Act::ArchiveProject(id.clone())));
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
        out.push(row(&icons::RIGHT, "Open", "ret", 0, Act::Open(id.clone())));
        if s.open.is_none() {
            let peek = Act::Peek(id.clone());
            out.push(row(&icons::SEARCH, "Peek", "Space", 0, peek));
            out.push(row(&icons::CHECK, "Select", "X", 0, Act::Pick(id.clone())));
        }
        if i.draft {
            let yes = Act::Approve(id.clone());
            out.push(row(&icons::CHECK, "Approve", "", 1, yes));
            out.push(away("Discard draft", Act::Discard(id)));
        }
        let link = Act::CopyLink(i.id.clone());
        out.push(row(&icons::LINK, "Copy link", "", 2, link));
    }
    // A draft only waits for a yes or a no.
    let ids = lasting(found.iter().filter(|i| !i.draft));
    if !ids.is_empty() {
        let prop = |glyph, name, keys, p| Row {
            glyph,
            ..row(&icons::X, name, keys, 1, Act::PropMenu(p, ids.clone()))
        };
        out.extend([
            prop(Glyph::Ring(St::Working), "Status", "S", Prop::Status),
            prop(Glyph::Prio(3), "Priority", "P", Prop::Priority),
            prop(Glyph::Icon(&icons::USER), "Assign to", "A", Prop::Who),
            prop(Glyph::Icon(&icons::CALENDAR), "Due date", "D", Prop::Due),
            prop(Glyph::Icon(&icons::PROJECT), "Project", "", Prop::Project),
        ]);
        out.extend(props::rows(s, &ids));
    }
    if let [i] = found[..]
        && !i.draft
    {
        let keep = templates::Do::SaveIssue(i.lasting().into());
        let keep = Act::Template(keep);
        out.push(row(&icons::PAGE, "Save as template", "", 2, keep));
        out.push(away("Archive issue", Act::Archive(i.id.clone())));
    }
    let running = |i: &&&Issue| s.db.takes(i, Stored::Canceled);
    let ids = lasting(found.iter().filter(running));
    if !ids.is_empty() {
        let name = match ids.len() {
            1 => "Cancel issue".into(),
            n => format!("Cancel {n} issues"),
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
        row(&icons::PAGE, "Open", "", 0, Act::OpenPage(id())),
        act(
            "New page inside",
            &icons::PLUS,
            1,
            Do::New(Some(id()), p.private),
        ),
        act("Rename", &icons::PAGE, 1, Do::Rename(id())),
    ];
    if p.parent.is_some() && p.part_of.is_none() {
        let top = Do::Move(id(), None);
        out.push(act("Move to the top", &icons::PAGE, 1, top));
    }
    out.push(away("Archive", Act::Wiki(Do::Archive(id()))));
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
        act("Open", &icons::RIGHT, "ret", 0, Open(id())),
        act("Stage", &icons::SIGNAL, "S", 1, StageMenu(id())),
        act("Owner", &icons::USER, "A", 1, OwnerMenu(id())),
    ];
    // Private means whoever added it alone, so nobody else may look after it.
    let mine = c.private || c.owner.is_empty() || s.db.is_mine(&c.owner);
    if mine && s.db.is_mine(&c.creator) {
        let name = if c.private {
            "Share with everyone"
        } else {
            "Make private"
        };
        out.push(act(name, &icons::LOCK, "", 2, Private(id(), !c.private)));
    }
    out.push(away("Remove from project", Act::Contact(Archive(id()))));
    out
}

fn app(s: &State) -> Vec<Row> {
    use Screen::*;
    let c = |icon, name: &str, keys, act| row(icon, name, keys, 0, act);
    let go = |icon, name: &str, keys, to| c(icon, &format!("Go to {name}"), keys, Act::Go(to));
    let roadmap = Act::ProjectTab(PTab::Roadmap);
    let mut v = vec![
        c(&icons::PLUS, "New issue", "C", Act::New(String::new())),
        Row {
            also: "todo note notiz private",
            ..c(&icons::BOLT, "Quick capture", "Q", Act::Capture)
        },
        Row {
            also: "ticktick csv todo backup tasks importieren",
            ..c(&icons::ARROWDOWN, "Import from TickTick", "", Act::PickImport)
        },
        go(&icons::INBOX, "Inbox", "G I", Inbox),
        go(&icons::USER, "My Issues", "G M", My),
        go(&icons::ISSUES, "All Issues", "G A", Issues),
        go(&icons::PROJECT, "Projects", "G P", Projects),
        go(&icons::VIEWS, "Views", "G V", Views),
        go(&icons::WIKI, "Wiki & Memory", "G W", Wiki),
        go(&icons::KEY, "Agents & Vault", "G K", Agents),
        c(&icons::CAL2, "Open roadmap", "", roadmap),
        c(&icons::PROJECT, "New project", "", Act::NewProject),
        Row {
            also: "sprint zyklus",
            ..c(
                &icons::CYCLE,
                "New cycle",
                "",
                plan::Do::NewCycle(String::new()).into(),
            )
        },
    ];
    if s.proj.is_some() {
        let keys = if s.on_contacts() { "N" } else { "" };
        let act = Act::Contact(ContactAct::Start);
        v.push(c(&icons::USERS, "Add contact", keys, act));
    }
    if s.screen == Issues {
        v.push(c(&icons::FILTER, "Filter", "F", Act::FilterMenu));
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
            (&icons::LIST, "Show as list")
        } else {
            (&icons::BOARD, "Show as board")
        };
        v.push(c(icon, name, "V", act));
    }
    if matches!(s.screen, Issues | My) {
        let by = |icon, verb, act: fn(By) -> Act| {
            By::ALL.map(|(by, name)| {
                c(
                    icon,
                    &format!("{verb} by {}", name.to_lowercase()),
                    "",
                    act(by),
                )
            })
        };
        v.extend(by(&icons::LIST, "Group", Act::GroupBy));
        v.extend(by(&icons::ARROWDOWN, "Sort", Act::SortBy));
    }
    let theme = Act::ThemePicker;
    let sounds = format!("Turn sounds {}", if s.sounds { "off" } else { "on" });
    if s.shell.away.is_none() {
        v.push(c(&icons::COPY, "Copy connect prompt", "", Act::CopyPrompt));
    }
    v.extend([
        Row {
            also: "light dark color",
            ..c(&icons::PALETTE, "Theme and accent", "Shift V", theme)
        },
        c(&icons::PALETTE, &sounds, "", Act::Sounds),
    ]);
    if s.demo {
        v.push(c(&icons::PLUG, "Sign in", "", Act::SignIn));
    }
    v.extend([
        c(&icons::UNDO, "Undo", "Z", Act::Undo { sure: false }),
        c(&icons::PANEL, "Sidebar", "[", Act::Mini),
        c(&icons::CMD, "Keyboard shortcuts", "?", Act::Shortcuts),
        c(&icons::CYCLE, "Check for updates", "", Act::CheckUpdates),
    ]);
    if s.live.is_none() {
        let (offline, reset) = (Act::ToggleOffline, Act::ResetDemo);
        v.extend([
            c(&icons::OFF, "Demo: toggle offline state", "", offline),
            c(&icons::UNDO, "Demo: reset the sample data", "", reset),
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
