//! What makes Zack a desktop app rather than a page: the remembered window, the Dock and
//! taskbar badge, the macOS menu bar and `zack://` links.

use crate::{State, state::Screen};
use rune::{App, MenuItem, Shortcut, Tx, WindowHandle, WindowPlacement};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;

thread_local! {
    static WINDOW: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
    static BADGE: RefCell<Option<u32>> = const { RefCell::new(None) };
}

#[derive(Serialize, Deserialize)]
struct Saved {
    position: (i32, i32),
    size: (u32, u32),
    scale: f64,
    maximized: bool,
    full_screen: bool,
}

fn placement_file() -> Option<std::path::PathBuf> {
    crate::config::dir().ok().map(|dir| dir.join("desktop-window.json"))
}

pub fn saved_placement() -> Option<WindowPlacement> {
    let saved: Saved = serde_json::from_slice(&std::fs::read(placement_file()?).ok()?).ok()?;
    // A size below the minimum or a broken scale means the file is not ours to trust.
    if saved.size.0 < 400 || saved.size.1 < 300 || !(0.5..=8.0).contains(&saved.scale) {
        return None;
    }
    Some(WindowPlacement {
        position: saved.position,
        content_size: saved.size,
        scale: saved.scale,
        maximized: saved.maximized,
        full_screen: saved.full_screen,
        ..WindowPlacement::default()
    })
}

pub fn remember(_: &mut State, placement: WindowPlacement, _: &mut Tx) -> bool {
    if placement.minimized {
        return false;
    }
    // While maximized, keep the frame the window restores to where the system knows it.
    let (position, size) = placement
        .restore
        .unwrap_or((placement.position, placement.content_size));
    let saved = Saved {
        position,
        size,
        scale: placement.scale,
        maximized: placement.maximized,
        full_screen: placement.full_screen,
    };
    if let (Some(path), Ok(json)) = (placement_file(), serde_json::to_vec(&saved)) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, json);
    }
    false
}

pub fn attach(window: &WindowHandle) {
    WINDOW.with(|slot| *slot.borrow_mut() = Some(window.clone()));
    BADGE.with(|badge| *badge.borrow_mut() = None);
}

pub fn activate_notification(activation: Option<String>) {
    rune_notify::bring_to_front();
    WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref() {
            if let Some(token) = activation {
                window.activate(token);
            } else {
                window.focus();
            }
        }
    });
}

/// The inbox count on the Dock icon (macOS) or the taskbar button (Windows). Linux has no
/// standard badge; the notification for each new card does that job there.
pub fn badge(count: usize) {
    let count = count.min(u32::MAX as usize) as u32;
    if BADGE.with(|badge| badge.replace(Some(count))) == Some(count) {
        return;
    }
    WINDOW.with(|slot| {
        if let Some(window) = slot.borrow().as_ref() {
            let text = match count {
                0 => String::new(),
                1 => "1 Eintrag in der Inbox".into(),
                n => format!("{n} Einträge in der Inbox"),
            };
            window.set_taskbar(rune::Taskbar::new().badge(count, text));
        }
    });
}

/// Where a `zack://` link points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Task(u32),
    Screen(Screen),
    Project(String),
    Doc(String),
}

pub fn parse_link(url: &str) -> Option<Target> {
    let rest = url.strip_prefix("zack://")?.trim_end_matches('/');
    let (head, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let slug = |value: &str| {
        (!value.is_empty()
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        .then(|| value.to_string())
    };
    match head {
        "task" => {
            let id = tail.trim_start_matches(['Z', 'z']).trim_start_matches('-');
            id.parse().ok().filter(|n| *n > 0).map(Target::Task)
        }
        "projekt" | "project" => slug(tail).map(Target::Project),
        "wiki" if !tail.is_empty() => slug(tail).map(Target::Doc),
        _ => [Screen::Today]
            .into_iter()
            .chain(Screen::NAV)
            .chain(Screen::MORE)
            .find(|screen| screen.key() == head || (head == "heute" && *screen == Screen::Today))
            .map(Target::Screen),
    }
}

fn key(spec: &str) -> Option<Shortcut> {
    spec.parse().ok()
}

fn item(title: &str, menu: &str, shortcut: &str, action: fn(&mut State, &mut Tx)) -> MenuItem<State> {
    let item = MenuItem::new(title, action).menu(menu);
    match key(shortcut) {
        Some(shortcut) => item.key_equivalent(shortcut),
        None => item,
    }
}

/// The macOS menu bar: AppKit's own app menu (with Quit) stays, Rune adds Edit and Window,
/// and these items add Zack's commands. Windows with a drawn titlebar and Linux get none,
/// so every command here also has a key in the window.
pub fn menus(app: App<State>) -> App<State> {
    let mut app = app.standard_menus();
    let items = [
        item("Neue Aufgabe", "Ablage", "mod+n", |s, tx| s.open_composer(tx)),
        item("Suchen …", "Ablage", "mod+k", |s, tx| s.open_palette(tx)),
        item("Im Browser öffnen", "Ablage", "mod+shift+o", |s, tx| s.open_in_browser(tx)),
        MenuItem::separator().menu("Ablage"),
        item("Abmelden", "Ablage", "", |s, tx| s.sign_out(tx)),
    ];
    for item in items {
        app = app.menu_item(item);
    }
    let screens = [
        Screen::Today,
        Screen::Pinnwand,
        Screen::Inbox,
        Screen::Backlog,
        Screen::Alle,
        Screen::Team,
        Screen::Verlauf,
        Screen::Wiki,
        Screen::Agents,
        Screen::Projects,
    ];
    for (index, screen) in screens.into_iter().enumerate() {
        let shortcut = (index < 9).then(|| format!("mod+{}", index + 1));
        let entry = MenuItem::with_action(screen.label(), move |s: &mut State, tx: &mut Tx| {
            s.show(screen, tx)
        })
        .id(format!("go-{}", screen.key()))
        .menu("Gehe zu");
        app = app.menu_item(match shortcut.as_deref().and_then(key) {
            Some(shortcut) => entry.key_equivalent(shortcut),
            None => entry,
        });
    }
    app
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_task_screen_and_wiki_links() {
        assert_eq!(parse_link("zack://task/Z-12"), Some(Target::Task(12)));
        assert_eq!(parse_link("zack://task/12/"), Some(Target::Task(12)));
        assert_eq!(parse_link("zack://inbox"), Some(Target::Screen(Screen::Inbox)));
        assert_eq!(parse_link("zack://heute"), Some(Target::Screen(Screen::Today)));
        assert_eq!(parse_link("zack://agents"), Some(Target::Screen(Screen::Agents)));
        assert_eq!(parse_link("zack://projekte"), Some(Target::Screen(Screen::Projects)));
        assert_eq!(
            parse_link("zack://wiki/onboarding"),
            Some(Target::Doc("onboarding".into()))
        );
        assert_eq!(parse_link("zack://task/Z-0"), None);
        assert_eq!(parse_link("zack://wiki/../etc"), None);
        assert_eq!(parse_link("https://task/1"), None);
    }
}
