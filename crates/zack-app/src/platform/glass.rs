//! The window's glass: what the system can put behind it, and asking for it.
//!
//! macOS: one native material as large as the window, below everything we draw. Windows 11: Acrylic.
//! Wayland: blur by the compositor. Everywhere else, and while the system does not want
//! transparency, the window is solid. Nothing here chooses a colour, see `look.rs`.
use crate::look::Behind;
use crate::look::picture::Picture;
use crate::state::State;
use rune::{
    App, Cx, El, MacVisualEffectMaterial, MaterialParams, SurfaceFit, SystemMaterial, Tx,
    WindowBackdrop, el,
};
use std::cell::Cell;

#[derive(Default)]
pub struct Glass {
    /// The window was asked to be see-through.
    asked: bool,
    /// And has been for a frame, so a surface that is not solid cannot open a hole.
    ready: bool,
    /// Why this system cannot show glass, in about five words. Seen by the last frame.
    why: Cell<Option<&'static str>>,
    /// A picture as another system would show it. See [`pretend`].
    pretend: Option<Behind>,
}
impl Glass {
    pub fn why(&self) -> Option<&'static str> {
        self.why.get()
    }
}

const BACKDROP: WindowBackdrop = if cfg!(windows) {
    WindowBackdrop::Acrylic
} else if cfg!(target_os = "macos") {
    // A material element does it there, and no backdrop exists.
    WindowBackdrop::None
} else {
    WindowBackdrop::Blur
};

/// X11 has no blur, and a see-through window there would only cost.
fn possible() -> bool {
    cfg!(any(target_os = "macos", windows))
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// A window whose look has glass opens with it, so the first frame is the right one.
pub fn open(app: App<State>, s: &mut State) -> App<State> {
    if super::still() {
        if let Some(from) = std::env::var_os("ZACK_PICTURE") {
            s.picture_came(Picture::take(from.as_ref()));
        }
        return if pretend(s) {
            app.transparent(true)
        } else {
            app
        };
    }
    if s.t.seeds.glass == 0 || !possible() || s.looks.picture.is_some() {
        return app;
    }
    (s.shell.glass.asked, s.shell.glass.ready) = (true, true);
    app.transparent(true).window_backdrop(BACKDROP)
}

/// `ZACK_GLASS=mac:60 zack-app --mock --scene inbox-dark --snap out.png` takes the picture on the
/// glass of another system. What is behind the window stays see-through in the file.
fn pretend(s: &mut State) -> bool {
    let Ok(text) = std::env::var("ZACK_GLASS") else {
        return false;
    };
    let (name, glass) = text.split_once(':').unwrap_or((&text, ""));
    let behind = match name {
        "mac" => Behind::Mac,
        "acrylic" => Behind::Acrylic,
        "blur" => Behind::Blur,
        _ => return false,
    };
    imagine(s, behind);
    if let Ok(n) = glass.parse() {
        s.t = s.t.with_glass_everywhere(n, s.looks.all().cloned());
    }
    true
}

/// From now on this is a system that shows `behind`. For pictures and tests, no window is asked.
pub fn imagine(s: &mut State, behind: Behind) {
    s.t.lay_on(behind);
    s.shell.glass.pretend = Some(behind);
}

/// After every poll: the window follows the look. True if the next frame looks different.
pub(super) fn dress(s: &mut State, tx: &mut Tx) -> bool {
    let g = &mut s.shell.glass;
    let own = g.pretend.is_some() || s.looks.picture.is_some();
    let want = s.t.seeds.glass > 0 && possible() && !super::still() && !own;
    if want == g.asked {
        return want && !std::mem::replace(&mut g.ready, true);
    }
    (g.asked, g.ready) = (want, false);
    if cfg!(target_os = "macos") {
        tx.set_window_transparent(want);
    } else {
        // Windows makes a new window for this. Once is enough, a solid look covers it completely.
        tx.set_window_backdrop(if want { BACKDROP } else { WindowBackdrop::None });
    }
    tx.request_poll();
    want
}

/// Tells the look what is behind this frame.
pub fn look(s: &State, cx: &Cx<State>) {
    let g = &s.shell.glass;
    if let Some(p) = &s.looks.picture {
        // It needs nothing from the system. Only a person who wants no transparency gets none.
        let why = cx.system_reduced_transparency().then_some(REDUCED);
        g.why.set(why);
        s.t.show(why.is_none().then_some(p.behind));
        return;
    }
    if super::still() || g.pretend.is_some() {
        s.t.show(g.pretend);
        return;
    }
    let why = why(cx);
    g.why.set(why);
    let shows = g.ready
        && why.is_none()
        && (cfg!(target_os = "macos") || cx.window_backdrop().is_active())
        // Windows itself paints a plain grey behind a window that is not in front.
        && (!cfg!(windows) || cx.window_focused());
    s.t.show(shows.then_some(Behind::HERE));
}

const REDUCED: &str = if cfg!(windows) {
    "Transparency effects are off"
} else {
    "Reduce transparency is on"
};

fn why(cx: &Cx<State>) -> Option<&'static str> {
    if cx.system_reduced_transparency() {
        return Some(REDUCED);
    }
    if cfg!(target_os = "macos") || cx.window_backdrop_supported(BACKDROP) {
        return None;
    }
    Some(if cfg!(windows) {
        "Needs Windows 11 and graphics"
    } else if possible() {
        "This desktop cannot blur windows"
    } else {
        "X11 cannot blur windows"
    })
}

/// The material, as large as the window. One view, so there is no seam anywhere.
pub fn below(s: &State, size: (f32, f32), root: El) -> El {
    if let (Some(p), true) = (&s.looks.picture, s.t.real) {
        let all = el().key("glass-picture").size(size.0, size.1);
        return all.pixels_fit(&p.pixels, SurfaceFit::Fill).child(root);
    }
    if !cfg!(target_os = "macos") || !s.t.real || super::still() || s.shell.glass.pretend.is_some()
    {
        return root;
    }
    // As a sidebar it goes flat behind other windows, like every Mac app. The HUD kind lets three times
    // as much of the desktop through as the sidebar's own, so our tint decides how much it is.
    let material = MaterialParams::new().macos_material(MacVisualEffectMaterial::HudWindow);
    el().key("glass-pane")
        .size(size.0, size.1)
        .system_material_with(SystemMaterial::Sidebar, material)
        .child(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Act;
    use crate::{keys, views};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    #[test]
    fn a_system_without_glass_says_why_and_leaves_the_setting_alone() {
        let s = State::mock();
        s.shell.glass.why.set(Some("X11 cannot blur windows"));
        let mut rt = Runtime::new(s, views::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.update(|s, tx| s.run(Act::ThemePicker, tx));
        rt.frame(0.0);
        let said = |rt: &Runtime<State>| {
            let all = rt.elements();
            all.iter()
                .any(|e| e.text.as_deref() == Some("X11 cannot blur windows"))
        };
        assert!(said(&rt));
        let before = rt.state.t.seeds.glass;
        rt.key(KeyEvent {
            key: Key::Up,
            mods: Mods::default(),
        });
        rt.frame(0.1);
        assert_eq!(rt.state.t.seeds.glass, before);
        let (x, y) = rt.find("glass").expect("the slider stays in its place");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert_eq!(rt.state.t.seeds.glass, before);
    }
}
