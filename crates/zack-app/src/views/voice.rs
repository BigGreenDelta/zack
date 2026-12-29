//! The microphone beside a field: a button, and while it listens how loud it is and for how long.
use super::widgets::*;
use crate::icons;
use crate::state::voice::{KEYS, Now, Place, Voice, named};
use crate::state::{Act, State};
use rune::{El, el, row};

/// How high each bar stands when somebody speaks as loud as possible.
const BARS: [f32; 5] = [6.0, 10.0, 14.0, 10.0, 6.0];

/// The button of this place. Nothing where the speech engine cannot run.
pub fn mic(s: &State, place: Place) -> Option<El> {
    let t = &s.t;
    if !s.speech.works() {
        return None;
    }
    let press = Act::Voice(Voice::Press(place));
    let here = s.speech.at() == Some(place);
    let (inside, name) = match &s.speech.now {
        Now::Listening { level, secs, .. } if here => {
            let bars = BARS.map(|h| {
                let h = 3.0 + (h - 3.0) * level;
                el().w(2.0).h(h).radius(1.0).fill(t.accent.ink)
            });
            let time = format!("{}:{:02}", secs / 60, secs % 60);
            let e = row()
                .gap(8.0)
                .child(row().gap(2.0).h(14.0).items_center().children(bars))
                .child(txt(time, num(META), t.accent.ink))
                .child(ic(&icons::STOP, 12.0, t.accent.ink));
            (e, t!("voice.stop_and_write", keys = named(KEYS)))
        }
        Now::Writing(_) if here => {
            let e = row().child(txt(t!("voice.writing"), META, t.ink2));
            (e, t!("voice.writing_what_you_said").to_owned())
        }
        _ => match &s.speech.fetching {
            // The first press asked for the model. It is not worth a word on every other screen.
            Some(f) => {
                let far = f.have * 100 / f.all.max(1);
                let e = row()
                    .gap(4.0)
                    .child(ic(&icons::ARROWDOWN, 12.0, t.ink3))
                    .child(txt(format!("{far} %"), num(META), t.ink3));
                (e, t!("voice.model_is_coming", far = far))
            }
            None => {
                let e = icon_button(
                    t,
                    &icons::MIC,
                    &t!("voice.speak", keys = named(KEYS)),
                    press,
                );
                return Some(seen(e, place));
            }
        },
    };
    let mut e = row()
        .h(28.0)
        .px(8.0)
        .items_center()
        .radius(6.0)
        .child(inside.items_center());
    if here {
        e = e.fill(t.accent.tint);
    }
    let e = tip(e.role("button").label(name.clone()), &name);
    let e = focusable(e.on_press(on(press)), t);
    Some(seen(e, place))
}
/// Out of sight, scrolled away or taken off the screen, it ends the listening.
fn seen(e: El, place: Place) -> El {
    e.key(place.key())
        .preserve_focus_on_press(true)
        .on_visible(move |s: &mut State, on, _| s.voice_seen(place, on))
        .on_unmount(move |s: &mut State, _| s.voice_gone(place))
}
