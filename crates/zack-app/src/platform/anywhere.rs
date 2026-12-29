//! One key from any program: Zack comes forward with one line for a new issue.
//!
//! macOS, Windows and X11 give the key to the first program that asks, without a permission. Zack takes
//! none where that would cost the person something, see [`key`]. `Shell::anywhere` says if it has one.
use super::{links, menu};
use crate::state::{Act, State, ToastAct};
use rune::{App, ShortcutError, Tx};

/// The key as this system writes it.
pub fn keys() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌃⌥Z"
    } else {
        t!("anywhere.ctrl_alt_z")
    }
}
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
#[link(name = "user32")]
unsafe extern "system" {
    fn MapVirtualKeyW(code: u32, how: u32) -> u32;
    fn GetKeyboardLayoutList(room: i32, all: *mut isize) -> i32;
    fn ToUnicodeEx(
        key: u32,
        place: u32,
        down: *const u8,
        out: *mut u16,
        room: i32,
        how: u32,
        layout: isize,
    ) -> i32;
}
#[cfg(windows)]
const Z: u32 = b'Z' as u32;
#[cfg(windows)]
fn z() -> Option<u32> {
    // SAFETY: takes and returns numbers, and only reads the keyboard layout.
    Some(unsafe { MapVirtualKeyW(Z, 0) })
}
/// Ctrl+Alt is AltGr on Windows: with Z it writes ż in Polish and æ on the international US layout.
#[cfg(windows)]
fn writes(layout: isize) -> bool {
    let (mut down, mut out) = ([0u8; 256], [0u16; 8]);
    // Ctrl and Alt.
    (down[0x11], down[0x12]) = (0x80, 0x80);
    // SAFETY: both buffers are as long as it expects. 4 keeps it from changing a dead key in progress.
    unsafe { ToUnicodeEx(Z, 0, down.as_ptr(), out.as_mut_ptr(), 8, 4, layout) != 0 }
}
/// Any layout the person can switch to counts, because the key would stay taken there.
#[cfg(windows)]
fn costs() -> bool {
    let mut all = [0; 64];
    // SAFETY: it writes no more than the 64 it is told of.
    let n = unsafe { GetKeyboardLayoutList(64, all.as_mut_ptr()) };
    all.iter().take(n.max(0) as usize).any(|l| writes(*l))
}
/// Wayland has the desktop ask the person, and nobody wants that question at the first start.
#[cfg(not(windows))]
fn costs() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    cfg!(target_os = "linux") && (set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET"))
}
/// The line to the X server that [`z`] asked on, until the window has its own. An X server that nobody
/// is connected to any more may start over, as Xvfb does. A window that opens in that moment is refused,
/// and Zack was gone a second after its start.
#[cfg(target_os = "linux")]
static ASKED: std::sync::Mutex<Option<rune_x11::XcbConn>> = std::sync::Mutex::new(None);
#[cfg(target_os = "linux")]
pub(super) fn opened() {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).take();
}
#[cfg(target_os = "linux")]
fn z() -> Option<u32> {
    let (x, _) = rune_x11::connect(None).ok()?;
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let x = asked.insert(x);
    let (first, last) = (x.setup().min_keycode, x.setup().max_keycode);
    let count = last.checked_sub(first)?.saturating_add(1);
    let map = x.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
    let mut keys = map.keysyms.chunks(map.keysyms_per_keycode.max(1).into());
    let at = keys.position(|k| k[0] == u32::from(b'z'))?;
    // X11 counts from 8.
    (u32::from(first) + at as u32).checked_sub(8)
}

/// The key to ask the system for, as Rune names it. `None` where Zack leaves it alone.
pub(super) fn key() -> Option<String> {
    (!costs()).then(|| place().unwrap_or_else(|| "ctrl+alt+z".into()))
}
pub(super) fn add(app: App<State>, key: &str) -> App<State> {
    app.global_shortcut_named(key, "new-issue", t!("actions.new_issue"), pressed)
}

/// Opens the form unless something else waits for the person. Then Zack only comes forward.
pub fn pressed(s: &mut State, tx: &mut Tx) {
    if s.shell.window.is_some() {
        rune_notify::bring_to_front();
    }
    links::front(s, tx.activation_token());
    if s.free() {
        tx.resolve_popup_menu(None);
        menu::act(s, tx, Act::Capture);
    }
}

/// Says once that another program has the key. If another Zack is open, that one has it.
pub(super) fn refused(s: &mut State, why: &[ShortcutError], tx: &mut Tx) {
    if why.contains(&ShortcutError::Conflict) && s.shell.leave.alone().is_ok() {
        s.shell.leave.share();
        let key = keys().replace(' ', "+");
        s.say(t!("anywhere.is_taken", key = key), ToastAct::None);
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

    /// Loaded, not switched to.
    #[cfg(windows)]
    #[test]
    fn a_letter_on_the_key_is_left_to_the_person() {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn LoadKeyboardLayoutW(name: *const u16, how: u32) -> isize;
        }
        for (name, letter) in [
            ("00000415", true),  // Polish: ż
            ("00020409", true),  // US, international: æ
            ("00000407", false), // German
            ("00000409", false), // US
        ] {
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: the name ends with a zero and lives through the call.
            let layout = unsafe { LoadKeyboardLayoutW(wide.as_ptr(), 0) };
            let language = u16::from_str_radix(&name[4..], 16).unwrap();
            assert_eq!(layout as u16, language, "{name} is not there");
            assert_eq!(writes(layout), letter, "{name}");
        }
    }
}
