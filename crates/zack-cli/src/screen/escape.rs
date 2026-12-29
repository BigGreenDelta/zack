//! Escape twice ends what an agent does on this computer.
//!
//! From munim-computer-use (`windows-linux/src/user_stop.rs`, Apache-2.0, see THIRD-PARTY-NOTICES.md),
//! changed: it ends the turn for good, it runs only during one, the agent's own presses are counted
//! instead of a time after them, and a Mac is read too.
//!
//! The state of the keyboard is read, so no program loses a key and none needs to be in front.
use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

/// The second press has to follow this quickly.
const TWICE: Duration = Duration::from_millis(700);
/// A press of the agent may show up this long after its call.
const ECHO: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(25);

/// Tells the presses of a person from those of the agent.
#[derive(Default)]
pub struct Presses {
    last: Option<Instant>,
    /// How many the agent still has to its name, and until when once its call is over.
    own: usize,
    until: Option<Instant>,
}
impl Presses {
    /// The agent is about to press it so many times.
    pub fn expect(&mut self, own: usize) {
        (self.own, self.until) = (own, None);
    }
    pub fn called(&mut self, now: Instant) {
        self.until = Some(now + ECHO);
    }
    /// The key went down. Whether that was the second time by a person.
    pub fn press(&mut self, now: Instant) -> bool {
        if self.until.is_some_and(|until| now > until) {
            self.own = 0;
        }
        if self.own > 0 {
            self.own -= 1;
            return false;
        }
        let twice = self.last.is_some_and(|last| now - last <= TWICE);
        self.last = (!twice).then_some(now);
        twice
    }
}

/// Reads the key until `on` returns false. `on` hears every press. `false`: nobody can read it here.
pub fn watch(session: &[(String, OsString)], on: impl Fn(bool) -> bool + Send + 'static) -> bool {
    let Some(mut key) = keyboard::Escape::open(session) else {
        return false;
    };
    let thread = std::thread::Builder::new().name("escape".into());
    let thread = thread.spawn(move || {
        let mut was = false;
        loop {
            std::thread::sleep(POLL);
            let Some(down) = key.is_down() else { return };
            if !on(down && !was) {
                return;
            }
            was = down;
        }
    });
    thread.is_ok()
}

#[cfg(windows)]
mod keyboard {
    use crate::os;
    use std::ffi::OsString;
    pub struct Escape;
    impl Escape {
        pub fn open(_: &[(String, OsString)]) -> Option<Self> {
            Some(Self)
        }
        pub fn is_down(&mut self) -> Option<bool> {
            Some(os::escape_is_down())
        }
    }
}
#[cfg(target_os = "macos")]
mod keyboard {
    use std::ffi::OsString;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    }
    pub struct Escape;
    impl Escape {
        pub fn open(_: &[(String, OsString)]) -> Option<Self> {
            Some(Self)
        }
        pub fn is_down(&mut self) -> Option<bool> {
            // What the keyboard itself says (kCGEventSourceStateHIDSystemState), and kVK_Escape.
            // SAFETY: two numbers in, one out.
            Some(unsafe { CGEventSourceKeyState(1, 53) })
        }
    }
}
#[cfg(target_os = "linux")]
mod keyboard {
    use std::ffi::OsString;
    use x11rb::{
        connection::Connection,
        protocol::xproto::ConnectionExt,
        rust_connection::{DefaultStream, RustConnection},
    };
    use x11rb_protocol::parse_display::parse_display;
    const XK_ESCAPE: u32 = 0xff1b;
    pub struct Escape {
        display: RustConnection,
        code: u8,
    }
    impl Escape {
        pub fn open(session: &[(String, OsString)]) -> Option<Self> {
            let find = |name: &str| session.iter().find(|(n, _)| n == name).map(|(_, v)| v);
            let at = parse_display(find("DISPLAY")?.to_str()).ok()?;
            let stream = at.connect_instruction();
            let mut streams = stream.filter_map(|at| DefaultStream::connect(&at).ok());
            let (stream, _) = streams.next()?;
            let (name, value) = super::super::session::key(session, at.display);
            let screen = at.screen.into();
            let display =
                RustConnection::connect_to_stream_with_auth_info(stream, screen, name, value);
            let display = display.ok()?;
            let (first, last) = (display.setup().min_keycode, display.setup().max_keycode);
            let codes = display.get_keyboard_mapping(first, last - first + 1);
            let codes = codes.ok()?.reply().ok()?;
            let mut keys = codes
                .keysyms
                .chunks(usize::from(codes.keysyms_per_keycode.max(1)));
            let at = keys.position(|syms| syms.first() == Some(&XK_ESCAPE))?;
            let code = first + u8::try_from(at).ok()?;
            Some(Self { display, code })
        }
        pub fn is_down(&mut self) -> Option<bool> {
            let keys = self.display.query_keymap().ok()?.reply().ok()?.keys;
            Some(keys[usize::from(self.code / 8)] & (1 << (self.code % 8)) != 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_stops_it_with_two_quick_presses() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut keys = Presses::default();
        assert!(!keys.press(ms(0)));
        assert!(!keys.press(ms(900)), "too slow");
        assert!(keys.press(ms(1200)));
        assert!(!keys.press(ms(1300)), "a new pair");
    }
    #[test]
    fn presses_of_the_agent_do_not_count_and_do_not_hide_those_of_a_person() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut keys = Presses::default();
        keys.expect(2);
        assert!(!keys.press(ms(0)) && !keys.press(ms(100)));
        // During the same call.
        assert!(!keys.press(ms(200)));
        assert!(keys.press(ms(300)));
        keys.expect(1);
        keys.called(ms(1000));
        assert!(!keys.press(ms(1300)), "it came late");
        keys.expect(3);
        keys.called(ms(2000));
        assert!(!keys.press(ms(2500)));
        assert!(keys.press(ms(2600)), "what it did not press does not count");
    }
}
