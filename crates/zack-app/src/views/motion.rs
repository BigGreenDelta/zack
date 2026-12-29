//! Everything that moves. An action lands whole in its own frame (`tx.instant()` in every handler), so
//! nothing fades or slides unless it is wrapped here, and only when the pointer asked for it. This is
//! the only file that names a curve or a duration, see DESIGN_SYSTEM §5.
use rune::{Anim, AnimExt, Color, Curve, Easing, El, Spring, Transition, Tween, Tx, Vec2};
use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

const EASE_OUT: Easing = Easing::cubic(0.23, 1.0, 0.32, 1.0);
/// Something held by the pointer, a popover.
const SHORT: f32 = 0.12;
const STEP: f32 = 0.16;
const SLIDE: f32 = 0.18;
const TOAST: f32 = 0.20;

fn out(seconds: f32) -> Anim {
    Curve::tween(seconds, EASE_OUT).into()
}
/// Comes in by `t` when the pointer asked for it, and is always gone in the next frame.
fn enter(pointer: bool, e: El, t: Transition, seconds: f32) -> El {
    if pointer {
        e.transition(t)
            .transition_motion(out(seconds), Anim::INSTANT)
            .enter_in_instant()
    } else {
        e.transition(Transition::none())
    }
}

// A layer that opens is there at once, and what it holds comes in. While a surface fades, the page
// shows through it and two texts stand in each other. So these wrap the content, never the surface.

/// The corner of a popover that touches what opened it.
pub enum Corner {
    TopLeft,
    BottomLeft,
}
/// What a popover holds grows out of its corner.
pub fn pop(pointer: bool, e: El, from: Corner) -> El {
    let y = match from {
        Corner::TopLeft => 0.0,
        Corner::BottomLeft => 1.0,
    };
    enter(
        pointer,
        e,
        Transition::scale_anchor(0.97, Vec2::new(0.0, y)),
        SHORT,
    )
}
/// What a drawer holds comes in from the right.
pub fn slide(pointer: bool, e: El) -> El {
    let t = Transition::offset(16.0, 0.0).combined(Transition::opacity());
    enter(pointer, e, t, SLIDE)
}
/// What a toast says rises from the lower edge.
pub fn rise(pointer: bool, e: El) -> El {
    let t = Transition::offset(0.0, 8.0).combined(Transition::opacity());
    enter(pointer, e, t, TOAST)
}
/// The next question takes the place of the one you answered.
pub fn step(on: bool, e: El) -> El {
    let t = Transition::offset(0.0, 6.0).combined(Transition::opacity());
    enter(on, e, t, STEP)
}
/// A chevron that turns down when its group opens. It turns inside a [`still`] parent, so the rows
/// it opens are simply there. A key turns it at once.
pub fn turn(open: bool, e: El) -> El {
    e.rotate(if open { FRAC_PI_2 } else { 0.0 })
        .rotate_motion(out(SHORT))
        .animated_changes()
}
/// Something that came in by itself fades in where it stands. Nothing around it moves.
pub fn fade(new: bool, e: El) -> El {
    enter(new, e, Transition::opacity(), TOAST)
}
/// Lets [`fade`] play in a change that no press asked for. Rune would show it whole at once. All else
/// in that change still lands at once.
pub fn unasked(tx: &mut Tx) {
    tx.animated();
    tx.instant();
}
/// Gives way under the pointer and comes back without a bounce.
pub fn press(e: El) -> El {
    e.press_scale(0.98).press_motion(out(SHORT), out(SHORT))
}
/// What lists, options and tabs show while the pointer holds them: a fill, there and gone at once.
pub trait Held {
    fn held(self, c: Color) -> Self;
}
impl Held for El {
    fn held(self, c: Color) -> Self {
        self.press_fill(c)
            .press_motion(Anim::INSTANT, Anim::INSTANT)
    }
}
/// The tail of a light on the map: how far each piece reaches back from its head, in points.
pub const TAIL: [f32; 10] = [90.0, 78.0, 66.0, 55.0, 45.0, 36.0, 28.0, 20.0, 13.0, 7.0];
/// One light along a road of this length, and the seconds after which the next one may follow. It runs
/// at one speed, since something is on its way there and nothing on screen changes its place.
pub fn light(len: f32) -> (Vec<Tween<[f32; 2]>>, f32) {
    let len = len.max(1.0);
    let seconds = (0.5 + 0.0009 * len).min(1.4);
    let end = len + TAIL[0];
    let piece = |back: &f32| {
        let (from, to) = ([-back / len, 0.0], [(end - back) / len, end / len]);
        Tween::linear(from, to, Duration::from_secs_f32(seconds))
    };
    (TAIL.iter().map(piece).collect(), seconds.max(1.0))
}
const RING: f32 = 0.60;
const GROW: f32 = 0.42;
const AFTER_RING: f32 = 0.26;
/// The seconds until a released key is open.
pub const OPENS: f32 = AFTER_RING + GROW;
/// The ring of a released key closes.
pub fn ring(e: El) -> El {
    drawn(e, out(RING))
}
/// Then its road grows from the agent to the place.
pub fn grow(e: El) -> El {
    drawn(e, out(GROW).delay(AFTER_RING))
}
fn drawn(e: El, by: Anim) -> El {
    e.transition(Transition::draw())
        .transition_motion(by, Anim::INSTANT)
}
/// Everything in here lands at once, whatever asked for it: focus, for one, moves without a handler.
pub fn still(e: El) -> El {
    e.instant_changes().motion(Spring::NONE)
}
