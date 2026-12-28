//! Asking the system for glass: a native material on macOS, Acrylic on Windows 11, the blur of a
//! Wayland desktop. Everywhere else the window stays solid. The colours come from `look.rs`.
use crate::state::State;
use rune::{
    App, Cx, El, MacVisualEffectMaterial, MaterialParams, SystemMaterial, Tx, WindowBackdrop, el,
};
use std::cell::Cell;

#[derive(Default)]
pub struct Glass {
    /// This system can show it, as the last frame saw.
    can: Cell<bool>,
    /// The window was asked to be see-through.
    asked: bool,
    /// And has been for a frame, so a thin surface cannot open a hole.
    ready: bool,
}
impl Glass {
    pub fn can(&self) -> bool {
        self.can.get()
    }
}

const MAC: bool = cfg!(target_os = "macos");
const BACKDROP: WindowBackdrop = if cfg!(windows) {
    WindowBackdrop::Acrylic
} else if MAC {
    // A material does it there, see `below`.
    WindowBackdrop::None
} else {
    WindowBackdrop::Blur
};

/// A window whose look has glass opens with it, so the first frame is the right one.
pub fn open(app: App<State>, s: &mut State) -> App<State> {
    // X11 has no blur, and a see-through window there would only cost.
    let x11 = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_none();
    if s.t.glass == 0 || x11 || super::still() {
        return app;
    }
    s.shell.glass = Glass {
        can: Cell::new(true),
        asked: true,
        ready: true,
    };
    app.transparent(true).window_backdrop(BACKDROP)
}

/// After every poll: the window follows the look. True if the next frame looks different.
pub(super) fn dress(s: &mut State, tx: &mut Tx) -> bool {
    let g = &mut s.shell.glass;
    let want = s.t.glass > 0 && g.can() && !super::still();
    if want == g.asked {
        return want && !std::mem::replace(&mut g.ready, true);
    }
    (g.asked, g.ready) = (want, false);
    if MAC {
        tx.set_window_transparent(want);
    } else {
        tx.set_window_backdrop(if want { BACKDROP } else { WindowBackdrop::None });
    }
    tx.request_poll();
    want
}

/// Tells the look what this frame lies on. Pictures and tests are solid and show the slider.
pub fn look(s: &State, cx: &Cx<State>) {
    let g = &s.shell.glass;
    let still = super::still();
    let able = MAC || cx.window_backdrop_supported(BACKDROP);
    g.can
        .set(still || able && !cx.system_reduced_transparency());
    // Windows itself paints a plain grey behind a window that is not in front.
    let lit = MAC || cx.window_backdrop().is_active() && (!cfg!(windows) || cx.window_focused());
    s.t.show(!still && g.can() && g.ready && lit);
}

/// The material, as large as the window. One view, so there is no seam anywhere.
pub fn below(s: &State, size: (f32, f32), root: El) -> El {
    if !MAC || !s.t.real {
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
