//! One key from any program: Zack comes forward with the form for a new issue.
//!
//! macOS, Windows and X11 give the key to the first program that asks, without a permission. Wayland
//! has the desktop ask the person, who may choose another key or say no. Some have no such keys.
use super::{links, menu};
use crate::state::{Act, State, ToastAct};
use rune::{App, ShortcutError, Tx};

/// The key as this system writes it.
pub const KEYS: &str = if cfg!(target_os = "macos") {
    "⌃⌥Z"
} else {
    "Ctrl Alt Z"
};
/// Rune names a key by what a US keyboard has in its place. These are the numbers of the places.
const ROWS: [(u32, &str); 3] = [(16, "qwertyuiop"), (30, "asdfghjkl;'"), (44, "zxcvbnm,./")];
fn places() -> impl Iterator<Item = (u32, String)> {
    let named = |c| format!("ctrl+alt+{c}");
    ROWS.iter()
        .flat_map(move |(from, row)| (*from..).zip(row.chars().map(named)))
}

/// The place of the key that says Z. On a German keyboard a US one has its Y there.
#[cfg(target_os = "macos")]
fn place() -> Option<String> {
    let says = |name: &String| name.parse::<rune::Shortcut>().ok()?.keycaps().pop();
    places()
        .map(|p| p.1)
        .find(|name| says(name).as_deref() == Some("Z"))
}
#[cfg(not(target_os = "macos"))]
fn place() -> Option<String> {
    let at = z()?;
    places().find(|p| p.0 == at).map(|p| p.1)
}
#[cfg(windows)]
fn z() -> Option<u32> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MapVirtualKeyW(code: u32, how: u32) -> u32;
    }
    // SAFETY: takes and returns numbers, and only reads the keyboard layout.
    Some(unsafe { MapVirtualKeyW(u32::from(b'Z'), 0) })
}
#[cfg(target_os = "linux")]
fn z() -> Option<u32> {
    // Wayland goes by the letter itself.
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let (x, _) = rune_x11::connect(None).ok()?;
    let (first, last) = (x.setup().min_keycode, x.setup().max_keycode);
    let count = last.checked_sub(first)?.saturating_add(1);
    let map = x.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
    let mut keys = map.keysyms.chunks(map.keysyms_per_keycode.max(1).into());
    let at = keys.position(|k| k[0] == u32::from(b'z'))?;
    // X11 counts from 8.
    (u32::from(first) + at as u32).checked_sub(8)
}

pub(super) fn add(app: App<State>) -> App<State> {
    let key = place().unwrap_or_else(|| "ctrl+alt+z".into());
    app.global_shortcut_named(&key, "new-issue", "New issue", pressed)
}

/// Opens the form unless something else waits for the person. Then Zack only comes forward.
pub fn pressed(s: &mut State, tx: &mut Tx) {
    if s.shell.window.is_some() {
        rune_notify::bring_to_front();
    }
    links::front(s, tx.activation_token());
    if s.free() {
        tx.resolve_popup_menu(None);
        menu::act(s, tx, Act::New(String::new()));
    }
}

/// Says once that another program has the key. If another Zack is open, that one has it.
pub(super) fn refused(s: &mut State, why: &[ShortcutError], tx: &mut Tx) {
    if why.contains(&ShortcutError::Conflict) && s.shell.leave.alone().is_ok() {
        s.shell.leave.share();
        let key = KEYS.replace(' ', "+");
        s.say(format!("{key} is taken by another program"), ToastAct::None);
        s.arm(tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_has_a_name_rune_knows() {
        let mut seen = std::collections::HashSet::new();
        for (at, name) in places() {
            let key = name.parse::<rune::Shortcut>();
            assert!(key.is_ok_and(|k| seen.insert(k.to_string())), "{at} {name}");
        }
        for (at, name) in [(16, "q"), (21, "y"), (44, "z"), (53, "/")] {
            assert!(places().any(|p| p == (at, format!("ctrl+alt+{name}"))));
        }
    }
}
