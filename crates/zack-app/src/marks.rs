//! Logos of agents and services as Rune icons. Which name means which tool: `zack_proto::mark`.
use rune::{Color, El, Icon, icon};
use std::sync::LazyLock;
use zack_proto::mark::{self, MARKS, Mark, NEUTRAL};

static ICONS: LazyLock<Vec<(&'static Mark, Icon)>> = LazyLock::new(|| {
    let marks = MARKS.iter().chain([&NEUTRAL]);
    marks.map(|m| (m, Icon::svg(m.id, m.svg))).collect()
});

/// The first of `names` that says which tool it is, else the neutral mark.
fn drawn(names: &[&str]) -> &'static Icon {
    let found = names.iter().find_map(|n| mark::of(n)).unwrap_or(&NEUTRAL);
    let drawn = ICONS.iter().find(|(m, _)| std::ptr::eq(*m, found));
    &drawn.expect("every mark is drawn").1
}

pub fn one(names: &[&str], size: f32, ink: Color) -> El {
    icon(drawn(names), size).color(ink)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_wins_over_the_name_and_an_unknown_agent_stays_neutral() {
        assert_eq!(drawn(&["codex", "claude-studio"]).name, "codex");
        assert_eq!(drawn(&["", "claude-studio"]).name, "claudecode");
        assert_eq!(drawn(&["", "Build agent", "build-01"]).name, "agent");
    }
}
