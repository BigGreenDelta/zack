//! Settings: everything somebody sets once, on four pages. Nothing here is anywhere else in the
//! window but in Cmd K, and the look in its popover.
use super::widgets::*;
use crate::icons;
use crate::state::settings::{Do, Known, LeStack, Page, Slack};
use crate::state::{Act, Screen, State};
use crate::theme::Tokens;
use rune::{El, col, row};
use zack_proto::parts::Part;

/// A line of text is read to its end at this width.
const WIDTH: f32 = 680.0;
const ISSUES: &str = "https://github.com/duozokker/zack/issues/new";
/// Whoever answers with the light icon wants to know where it shows.
const LIGHT: &str = if cfg!(target_os = "macos") {
    "In the Dock while Zack is open."
} else if cfg!(windows) {
    "In the taskbar while Zack is open."
} else {
    "In the menu and the dock of an installed Zack."
};

fn act(act: Do) -> Act {
    Act::Settings(act)
}

pub fn view(s: &State) -> El {
    let t = &s.t;
    let page = s.settings.page;
    let tab = |name: &str, p| (name.to_string(), page == p, act(Do::Show(p)));
    let tabs = vec![
        tab("You", Page::You),
        tab("Look", Page::Look),
        tab("This computer", Page::Computer),
        tab("Team", Page::Team),
    ];
    let (outer, inner) = tables("settings");
    let inner = inner.max_w(WIDTH).children(match page {
        Page::You => you(s),
        Page::Look => look(s),
        Page::Computer => computer(s),
        Page::Team => team(s),
    });
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, "Settings", tabs, vec![]))
        .child(outer.child(inner))
}

/// A name, what it means, and what can be done about it.
fn line(t: &Tokens, name: &str, text: impl Into<String>, end: Option<El>) -> El {
    row()
        .min_h(52.0)
        .px(8.0)
        .py(8.0)
        .gap(16.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .child(para(name, MEDIUM, t.ink))
                .child(para(text, META, t.ink3)),
        )
        .children(end)
}
/// The same as one switch. The whole line takes the press.
fn switch(t: &Tokens, key: &str, name: &str, text: &str, on_: bool, to: Option<Act>) -> El {
    let e = line(t, name, text, Some(checkbox(t, on_)))
        .key(format!("set-{key}"))
        .role("switch")
        .label(name)
        .checked(on_);
    match to {
        Some(to) => focusable(e.hover_fill(t.hover).held(t.pressed).on_press(on(to)), t),
        None => e.opacity(0.6),
    }
}
fn group(t: &Tokens, name: &str) -> El {
    table_title(t, name).mt(8.0)
}
fn open(t: &Tokens, label: &str, url: String) -> El {
    button(t, Kind::Secondary, None, label, "", Act::OpenUrl(url))
}
/// A page of the server this window is connected to.
fn page(s: &State, label: &str, path: &str) -> Option<El> {
    let live = s.live.as_ref()?;
    Some(open(&s.t, label, format!("{}{path}", live.origin)))
}

/// What only the server knows. Until it answers, one line says so.
fn known(s: &State, lines: impl FnOnce(&Known) -> Vec<El>) -> Vec<El> {
    let t = &s.t;
    match (&s.settings.known, &s.settings.failed) {
        (Some(known), _) => lines(known),
        (None, Some(why)) => {
            let again = Act::Go(Screen::Settings);
            let again = button(t, Kind::Secondary, None, "Try again", "", again);
            vec![line(t, "Not loaded", why, Some(again)).role("status")]
        }
        (None, None) => vec![line(t, "Loading", "Asking your server.", None).role("status")],
    }
}

fn you(s: &State) -> Vec<El> {
    let t = &s.t;
    let mut all = vec![group(t, "Account")];
    all.extend(known(s, |k| {
        let role = match &*k.role {
            "owner" => "Owner",
            "admin" => "Admin",
            _ => "Member",
        };
        let who = match &*k.email {
            "" => role.to_string(),
            mail => format!("{mail} · {role}"),
        };
        vec![line(t, &k.name, who, None)]
    }));
    let server = match &s.live {
        Some(live) => live.origin.trim_start_matches("https://").to_string(),
        None => "Sample data on this computer".into(),
    };
    let other = button(t, Kind::Secondary, None, "Use another", "", Act::Connect);
    all.push(line(t, "Server", server, Some(other)));
    all.push(line(t, "Language", "English", None));

    all.push(group(t, "How you hear about a question"));
    let here = "While this window is not in front. Your system can hold them back.";
    let system = button(
        t,
        Kind::Secondary,
        None,
        "System settings",
        "",
        act(Do::System),
    );
    all.push(line(t, "Notifications here", here, Some(system)));
    let sounds = "A quiet sound when somebody waits for you.";
    all.push(switch(
        t,
        "sounds",
        "Sounds",
        sounds,
        s.sounds,
        Some(Act::Sounds),
    ));
    all.extend(known(s, |k| {
        let mail = if k.mail {
            "What waits for you, what is due and what your agents finished. On workdays, and never empty."
        } else {
            "This server sends no mail yet."
        };
        let to = (k.mail && !s.offline).then(|| act(Do::Digest(!k.digest)));
        let slack = match k.slack {
            Slack::None => "This server is not connected to Slack.",
            Slack::Unknown => "Zack does not know who you are in Slack.",
            Slack::Muted => "Off for you.",
            Slack::On => "Questions arrive as a direct message.",
        };
        vec![
            switch(t, "digest", "Morning mail", mail, k.digest, to),
            line(t, "Slack", slack, page(s, "Open", "/slack")),
        ]
    }));
    let phone = "Open this page on your phone and tap Turn on.";
    all.push(line(t, "Phone", phone, page(s, "Open", "/notifications")));
    all
}

fn look(s: &State) -> Vec<El> {
    // The same controls as in the popover, which is a short way here.
    let choices = super::overlays::look(s, true);
    vec![col().px(8.0).max_w(320.0).children(choices)]
}

/// The two icons, in the look window and here.
pub fn icon(s: &State) -> El {
    let t = &s.t;
    let light = s.settings.light;
    let part = |name: &str, on_: bool| (None, name.to_string(), light == on_, act(Do::Light(on_)));
    col()
        .px(6.0)
        .gap(4.0)
        .child(txt("App icon", META, t.ink3))
        .child(row().child(segment(
            t,
            "App icon",
            vec![part("Dark", false), part("Light", true)],
        )))
        .child(para(LIGHT, META, t.ink3))
}

fn computer(s: &State) -> Vec<El> {
    let t = &s.t;
    let agents = s.db.agents.iter().count();
    let agents = match agents {
        0 => "None is connected yet.".to_string(),
        1 => "1 is connected.".into(),
        n => format!("{n} are connected."),
    };
    let there = button(
        t,
        Kind::Secondary,
        None,
        "Open",
        "",
        Act::Go(Screen::Agents),
    );
    let mut all = vec![
        group(t, "Agents"),
        line(t, "Agents & Vault", agents, Some(there)),
        lestack(s),
        group(t, "Zack"),
    ];
    let version = match (&s.settings.known, s.shell.update.offer()) {
        (_, Some(new)) => format!(
            "{} here. {} is ready, see the sidebar.",
            crate::platform::VERSION,
            new.version()
        ),
        (Some(k), None) if !k.server.is_empty() => {
            format!(
                "{} here, {} on the server.",
                crate::platform::VERSION,
                k.server
            )
        }
        _ => format!("{} here.", crate::platform::VERSION),
    };
    let check = button(
        t,
        Kind::Secondary,
        None,
        "Check for updates",
        "",
        Act::CheckUpdates,
    );
    all.push(line(t, "Version", version, Some(check)));
    let what = "What a bug report needs. No names, addresses or keys, and nothing is sent.";
    all.push(match &s.settings.report {
        None => {
            let show = button(t, Kind::Secondary, None, "Show", "", act(Do::Report));
            line(t, "Report a bug", what, Some(show))
        }
        Some(text) => {
            let hide = button(t, Kind::Quiet, None, "Close", "", act(Do::HideReport));
            col()
                .child(line(t, "Report a bug", what, Some(hide)).border_sides([0.0; 4], t.line))
                .child(
                    col()
                        .key("report")
                        .mx(8.0)
                        .padding(12.0)
                        .radius(8.0)
                        .fill(t.field)
                        .border(1.0, t.line2)
                        .children(text.lines().map(|l| para(l, MONO, t.ink2))),
                )
                .child(
                    row()
                        .px(8.0)
                        .py(10.0)
                        .gap(8.0)
                        .child(button(
                            t,
                            Kind::Primary,
                            Some(&icons::COPY),
                            "Copy",
                            "",
                            act(Do::CopyReport),
                        ))
                        .child(open(t, "New issue on GitHub", ISSUES.into())),
                )
        }
    });
    all
}
pub const LESTACK: &str =
    "Skills that make your agents better at planning, checking and finishing.";
fn lestack(s: &State) -> El {
    let (on_, to, text) = match s.settings.lestack {
        LeStack::Unknown => (false, None, "No agent on this computer reads skills."),
        LeStack::Busy => (true, None, "One moment."),
        LeStack::Off => (false, Some(true), LESTACK),
        LeStack::On => (true, Some(false), LESTACK),
    };
    let to = to.map(|to| act(Do::LeStack(to)));
    switch(&s.t, "lestack", "LeStack", text, on_, to)
}

fn team(s: &State) -> Vec<El> {
    let t = &s.t;
    let people = s.db.who.iter().filter(|w| w.human && !w.gone).count();
    let people = match people {
        1 => "Only you so far.".to_string(),
        n => format!("{n} people."),
    };
    let mut all = vec![
        group(t, "Team"),
        line(t, "People", people, page(s, "Open", "/people")),
        group(t, "Parts"),
    ];
    all.extend(known(s, |k| {
        let note = if k.admin() {
            "Turn off what your team does not use. It leaves the sidebar, the search and what your agents see. Nothing in it is deleted."
        } else {
            "An owner or an admin decides which parts your team uses."
        };
        let parts = Part::ALL.map(|part| {
            let on_ = !k.off.contains(&part);
            let (name, text) = match part {
                Part::Contacts => ("Contacts", "People and companies in a project, by stage."),
                Part::Time => ("Time", "Who worked on what, and for how long."),
                Part::Wiki => ("Wiki & Memory", "Pages and facts for you and your agents."),
                Part::Cycles => ("Cycles", "Work in weeks with a start and an end."),
                Part::Services => ("Services", "Tools your agents reach through Zack."),
            };
            let to = (k.admin() && !s.offline).then(|| act(Do::Part(part, !on_)));
            switch(t, part.name(), name, text, on_, to)
        });
        let note = para(note, META, t.ink3).px(8.0).pb(8.0);
        std::iter::once(note).chain(parts).collect()
    }));
    all
}
