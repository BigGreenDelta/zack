//! The window's own buttons and ours never share a place, on any platform, size or zoom.
use rune::{ChromeInsets, Env, Runtime, Tx};
use zack_app::platform::{frame, window};
use zack_app::state::State;
use zack_app::{scenes, views};

const SIZES: [(f32, f32); 2] = [(1440.0, 900.0), (960.0, 600.0)];

/// The window buttons, in window points: x, y, right, bottom, with the 4 points around them that
/// belong to nobody.
fn buttons(platform: &str, w: f32) -> Option<[f32; 4]> {
    match platform {
        "macos" => Some([12.0, 12.0, 80.0, 34.0]),
        "windows" => Some([w - 138.0, 0.0, w, 32.0]),
        "gnome" => Some([w - 44.0, 0.0, w, 32.0]),
        _ => None,
    }
}
fn open(
    platform: &str,
    size: (f32, f32),
    scene: &str,
    change: impl FnOnce(&mut State, &mut Tx),
) -> Runtime<State> {
    let mut s = State::mock();
    scenes::SCENES.iter().find(|x| x.0 == scene).unwrap().1(&mut s);
    let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
    rt.set_chrome_insets(frame::pretend(platform).unwrap());
    rt.update(change);
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt
}
/// The change slides. This is where it ends.
fn settle(rt: &mut Runtime<State>, from: f64) {
    for n in 0..60 {
        rt.frame(from + f64::from(n) / 60.0);
    }
}
fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    let all = rt.elements();
    let e = all.iter().find(|e| e.key.as_deref() == Some(key));
    e.unwrap_or_else(|| panic!("no {key}")).rect
}

#[test]
fn nothing_lies_under_the_window_buttons() {
    for platform in ["macos", "windows", "gnome"] {
        for size in SIZES {
            for zoom in [-2, 0, 4] {
                for mini in [false, true] {
                    let rt = open(platform, size, "issues-dark", |s, tx| {
                        for _ in 0..i32::abs(zoom) {
                            window::zoom(s, zoom.signum(), tx);
                        }
                        s.mini = mini;
                    });
                    let k = rt.state.shell.zoom();
                    let Some([x0, y0, x1, y1]) = buttons(platform, size.0) else {
                        continue;
                    };
                    for e in rt.elements() {
                        let drawn = e.text.is_some()
                            || matches!(e.role, "button" | "icon" | "image" | "tab");
                        let [x, y, w, h] = e.rect.map(|v| v * k);
                        let over =
                            x < x1 - 0.5 && x + w > x0 + 0.5 && y < y1 - 0.5 && y + h > y0 + 0.5;
                        assert!(
                            !drawn || !over,
                            "{platform} {size:?} zoom {k} mini {mini}: {} at {:?}",
                            e.path,
                            [x, y, w, h]
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn full_screen_gives_the_space_back_and_makes_room_for_the_menu_bar() {
    let size = SIZES[0];
    let mut rt = open("macos", size, "issues-dark", |_, _| {});
    let panel = rect(&rt, "panel");
    let search = rect(&rt, "search")[1];
    // No buttons, but the band keeps its height.
    let mut full = ChromeInsets::default();
    full.height = 28.0;
    rt.set_chrome_insets(full);
    settle(&mut rt, 1.0);
    assert_eq!(rect(&rt, "search")[1], search - 28.0);
    assert_eq!(rect(&rt, "panel"), panel);
    full.top = 52.0;
    rt.set_chrome_insets(full);
    settle(&mut rt, 2.0);
    let [_, y, _, h] = rect(&rt, "panel");
    assert_eq!((y, y + h), (60.0, size.1 - 8.0));
}

#[test]
fn the_band_drags_the_window_and_never_swallows_a_click() {
    let mut rt = open("macos", SIZES[0], "issues-dark", |_, _| {});
    // Press, move a little, let go. True if that moved the window.
    let drag = |rt: &mut Runtime<State>, x: f32, y: f32| {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        let at_once = rt.take_titlebar_action().is_some();
        rt.pointer_move(x + 12.0, y);
        let later = rt.take_titlebar_action().is_some();
        rt.pointer_up(x + 12.0, y);
        rt.frame(0.1);
        at_once || later
    };
    // Beside the lights, beside the wordmark, above the panel, in the panel's header.
    let [px, py, pw, _] = rect(&rt, "panel");
    for (x, y) in [
        (150.0, 14.0),
        (120.0, 54.0),
        (px + 300.0, 4.0),
        (px + pw * 0.7, py + 22.0),
    ] {
        assert!(drag(&mut rt, x, y), "{x} {y} does not move the window");
    }
    assert!(!drag(&mut rt, 100.0, 300.0), "the sidebar moves the window");
    // The inbox has no header. Its first title takes that part.
    let mut rt = open("macos", SIZES[0], "inbox-dark", |_, _| {});
    let [px, py, _, _] = rect(&rt, "panel");
    assert!(drag(&mut rt, px + 200.0, py + 20.0), "the inbox does not");
    // Every button in the band takes a press at its very edge.
    let mut rt = open("macos", SIZES[0], "issues-dark", |_, _| {});
    let all = rt.elements();
    let band: Vec<_> = all
        .iter()
        .filter(|e| matches!(e.role, "button" | "tab") && e.rect[1] < py + 44.0)
        .collect();
    assert!(band.len() > 4, "{}", band.len());
    for e in band {
        let [x, y, _, h] = e.rect;
        let y = y + h / 2.0;
        rt.pointer_move(x + 1.0, y);
        rt.pointer_down(x + 1.0, y);
        rt.pointer_move(x + 13.0, y);
        assert!(
            rt.take_titlebar_action().is_none(),
            "{} moves the window",
            e.path
        );
        rt.cancel_pointer();
    }
}
