use super::*;
use rune::ScrollSpec;

/// A page at most `max` points wide, its left edge where every page has it (`bar::edge`).
pub(super) fn page(look: Look, key: &str, max: f32, content: El) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pl(bar::edge(look))
        .child(col().w(bar::room(look, max)).grow(1.0).min_h(0.0).child(content))
}

pub(super) fn scroller(key: &str) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .pb(40.0)
        .scroll(ScrollSpec { stick_bottom: false })
}
