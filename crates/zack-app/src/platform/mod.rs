//! What makes Zack an app of the desktop it runs on: the window frame, the menu bar, notifications,
//! `zack://` links, the remembered window, updates and context menus.
//!
//! Views and state know as little of this as possible. [`Shell`] is the one field they carry.
pub mod context;
pub mod frame;
pub mod glass;
pub mod leave;
pub mod links;
pub mod looks;
pub mod menu;
pub mod notify;
pub mod update;
pub mod window;

use crate::state::State;
use rune::{App, ChromeInsets, Tx, WindowHandle};
use std::path::PathBuf;

/// Bundle id, taskbar identity and desktop entry. The id v1 shipped with, so the system treats an
/// installed v2 as the same app.
pub const APP_ID: &str = "io.github.duozokker.zack";
pub const NAME: &str = "Zack";
pub const SCHEME: &str = "zack";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Everything the desktop side remembers between two frames.
#[derive(Default)]
pub struct Shell {
    /// Insets of another platform, for snapshots and tests. See [`frame::pretend`].
    pub pretend: Option<ChromeInsets>,
    pub notes: notify::Notes,
    pub rehearsal: notify::Rehearsal,
    pub update: update::Update,
    /// The context menu Rune asks us to draw where the system has none.
    pub menu: Option<context::Open>,
    pub(crate) window: Option<WindowHandle>,
    /// The window has the keyboard, so the person is looking at it.
    pub focused: bool,
    /// A link that arrived before the workspace did.
    pub(crate) link: Option<links::Link>,
    pub(crate) leave: leave::Leave,
    /// Light or dark, as the system last heard it.
    scheme: Option<rune::ColorScheme>,
    pub glass: glass::Glass,
    looks: looks::Looks,
    zoom: window::Zoom,
    place: window::Place,
}

impl Shell {
    pub fn zoom(&self) -> f32 {
        self.zoom.factor()
    }
}

/// Runs in every process first, before flags are read. An installer or updater step ends it here.
pub fn boot() {
    rune::handoff::Handoff::new().init();
    update::boot();
    rune::set_app_id(APP_ID);
    rune::url_schemes([SCHEME]);
}

/// Flags for pictures and tests must not depend on this device, nor leave anything on it.
pub fn still() -> bool {
    rune::is_headless()
        || std::env::args()
            .any(|a| matches!(a.as_str(), "--snap" | "--tree" | "--scene" | "--script"))
}

/// True if this process may open a window. A second plain launch hands its link to the first one.
/// Launches with a server or profile flag ask for a window of their own.
pub fn claim(own_window: bool) -> bool {
    if still() {
        return true;
    }
    if !own_window && !rune::single_instance(APP_ID) {
        return false;
    }
    notify::register();
    true
}

/// Adds the desktop to the app. `dir` is where the window is remembered.
pub fn attach(app: App<State>, dir: Option<PathBuf>) -> App<State> {
    let mut app = menu::add(app.titlebar(frame::titlebar()))
        .on_open_url(links::opened)
        .on_popup_menu(context::fallback);
    if still() {
        return app;
    }
    let place = window::Place::load(dir.clone());
    if let Some(p) = place.placement() {
        app = app.window_placement(p);
    }
    if cfg!(target_os = "macos") {
        // The red button hides the window. The Dock icon brings it back.
        app = app.keep_running().on_close_request(leave::hide);
    }
    let handle = app.handle();
    notify::on_click(handle.clone());
    leave::on_signal(handle.clone());
    let here = leave::Leave::new(dir.as_deref());
    let shell = handle.clone();
    app.on_window(move |w| {
        let w = w.clone();
        let (place, updates, here) = (place.clone(), shell.clone(), here.clone());
        shell.update(move |s: &mut State, _: &mut Tx| {
            s.shell.leave = here;
            s.shell.zoom = place.zoom();
            s.shell.place = place;
            s.shell.window = Some(w);
            s.shell.update.start(updates);
        });
    })
    .on_ready(|_| rune::handoff::signal_ready())
    .on_focus(|s, focused, _| focus(s, focused))
    .on_placement(window::moved)
    .on_quit_request_with_reason(leave::quit)
    .on_quit(|s, _| {
        // Whoever did not ask first, such as a relaunch.
        let _ = leave::save(s);
        window::save(s);
        s.shell.update.quitting();
    })
}

fn focus(s: &mut State, focused: bool) {
    s.shell.focused = focused;
    s.shell.update.focused(focused);
}

/// Runs after every poll of the state, also while the window is hidden.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    // macOS says nothing about the focus of a window the red button hides. Without this question
    // Zack would believe somebody is looking and keep every notification to itself.
    let asks = cfg!(target_os = "macos") && s.shell.window.is_some();
    if asks && s.shell.focused && !rune_notify::app_focused() {
        focus(s, false);
    }
    window::poll(s, now);
    frame::dress(s, tx);
    let dressed = glass::dress(s, tx);
    let saved = looks::poll(s, now, tx);
    let linked = links::poll(s, tx);
    let updated = update::poll(s, tx);
    let asked = notify::rehearse(s, now, tx);
    notify::poll(s);
    dressed | saved | linked | updated | asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_side_outlives_the_workspace_on_screen() {
        let mut s = State::mock();
        s.shell.focused = true;
        s.shell.update.pretend_ready("9.9.9");
        s.lock("Somebody else signed in".into());
        assert!(s.shell.focused && s.shell.update.ready() == Some("9.9.9"));
        s.apply(crate::state::Act::ResetDemo);
        assert!(s.shell.focused && s.shell.update.ready() == Some("9.9.9"));
    }
}
