//! What every agent of this person does, large enough for a screen at the other end of the room. It
//! only shows: nothing in it can be pressed but the way back.
use super::widgets::*;
use crate::icons;
use crate::now::{self, Life, Line};
use crate::state::{Act, State};
use rune::{El, TextStyle, col, row};
use zack_proto::now::Standing;

const EDGE: f32 = 32.0;
const HEAD: f32 = 64.0;
const GAP: f32 = 16.0;
/// The highest and the lowest a row gets. Below the lowest nobody reads it from two metres, so the
/// view scrolls instead.
const TALL: f32 = 132.0;
const LOW: f32 = 72.0;
/// A column narrower than this has no room for its words.
const WIDE: f32 = 560.0;

/// How many columns `n` rows need in this room, and how high each row is. A second column comes only
/// when the rows would get too low in one.
fn fit(n: usize, width: f32, height: f32) -> (usize, f32) {
    let most = ((width + GAP) / (WIDE + GAP)).max(1.0) as usize;
    let high = |columns: usize| height / n.div_ceil(columns).max(1) as f32;
    let columns = (1..=most).find(|c| high(*c) >= 88.0).unwrap_or(most);
    (columns, high(columns).clamp(LOW, TALL))
}

pub fn view(s: &State, (width, height): (f32, f32)) -> El {
    let t = &s.t;
    let all = s.lives.sorted();
    let count = |of: fn(&Standing) -> bool| all.iter().filter(|(_, l)| of(&l.standing)).count();
    let wait = count(|s| *s == Standing::Needs);
    let work = count(|s| matches!(s, Standing::Working | Standing::Quiet));
    // The view can be longer than the screen, so the numbers stand at its top.
    let tally = (!all.is_empty()).then(|| txt(tally(wait, work), num(SECTION), t.ink2));
    let head = row()
        .h(HEAD)
        .px(EDGE)
        .gap(12.0)
        .items_center()
        .window_drag()
        .child(txt("Now", PAGE, t.ink))
        .children(tally)
        .child(gap())
        .child(icon_button(t, &icons::X, "Close, Esc", Act::Wall));
    let page = col()
        .key("now")
        .size(width, height)
        .fill(t.panel)
        .role("list")
        .label("What your agents do now")
        .child(head);
    if all.is_empty() {
        let size = TextStyle::new(36.0, 600.0).lh(44.0).tracking(-0.7);
        let (words, note) = match s.lives.lost {
            true => (
                "The server does not answer",
                "What your agents do shows up here as soon as it does.",
            ),
            false => (
                "No agent is at work",
                "A session shows up here as soon as it starts.",
            ),
        };
        return page.child(
            col()
                .grow(1.0)
                .items_center()
                .justify_center()
                .gap(12.0)
                .pb(HEAD)
                .child(txt(words, size, t.ink))
                .child(txt(note, SECTION, t.ink2)),
        );
    }
    let room = (width - 2.0 * EDGE, height - HEAD - GAP);
    let (columns, high) = fit(all.len(), room.0, room.1);
    let wide = (room.0 - GAP * (columns - 1) as f32) / columns as f32;
    // Down the first column and then down the next, so the first ones stay together.
    let long = all.len().div_ceil(columns);
    let columns = all.chunks(long).map(|part| {
        let rows = part
            .iter()
            .map(|(life, line)| one(s, life, line, (wide, high)));
        col().w(wide).children(rows)
    });
    page.child(scroll("now-rows").child(row().px(EDGE).gap(GAP).items_start().children(columns)))
}
fn one(s: &State, life: &Life, line: &Line, (wide, high): (f32, f32)) -> El {
    let t = &s.t;
    let (title, about) = now::title(&s.db, life);
    // The words get what the row has: two lines and the air around them.
    let style = |share: f32, weight| {
        let size = (high * share).round();
        TextStyle::new(size, weight)
            .lh((size * 1.25).round())
            .tracking(-0.02 * size)
    };
    let (large, second) = (style(0.32, 600.0), style(0.24, 400.0));
    let small = style(0.17, 400.0);
    let top = row()
        .gap(high * 0.16)
        .items_center()
        .child(cut(&title, large, t.ink))
        .child(gap())
        .child(cut(&about, small, t.ink3).max_w(wide * 0.6));
    row()
        .key(format!("now-{}", life.session))
        .h(high)
        .gap(high * 0.2)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .role("listitem")
        .label(format!("{title}, {}", line.said))
        .child(life_dot(t, line.standing, (high * 0.17).round()))
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .child(top)
                .child(said(line, num(second), t.ink2)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_as_large_as_the_room_allows() {
        let of = |n| fit(n, 1376.0, 820.0);
        assert_eq!(of(3), (1, TALL));
        assert_eq!(of(9).0, 1);
        assert_eq!(of(16).0, 2);
        assert_eq!(of(40), (2, LOW));
        // In a narrow window there is one column, and it scrolls.
        assert_eq!(fit(40, 420.0, 600.0), (1, LOW));
    }
}
