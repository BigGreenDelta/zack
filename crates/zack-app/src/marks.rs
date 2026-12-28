//! Logos of agents and services as Rune icons. Which name means which tool: `zack_proto::mark`.
use rune::{Color, El, Icon, icon, row};
use std::sync::LazyLock;
use zack_proto::mark::{self, MARKS, Mark, NEUTRAL};

struct Drawn {
    mark: &'static Mark,
    one: Icon,
    color: Option<Icon>,
}

static ICONS: LazyLock<Vec<Drawn>> = LazyLock::new(|| {
    MARKS
        .iter()
        .chain([&NEUTRAL])
        .map(|mark| Drawn {
            mark,
            one: Icon::svg(mark.id, mark.one),
            color: mark.color.map(|body| Icon::svg(mark.id, body)),
        })
        .collect()
});

/// The first of `names` that says which tool it is, else the neutral mark.
fn drawn(names: &[&str]) -> &'static Drawn {
    let found = names.iter().find_map(|n| mark::of(n)).unwrap_or(&NEUTRAL);
    ICONS
        .iter()
        .find(|d| std::ptr::eq(d.mark, found))
        .expect("every mark is drawn")
}

/// One colour, in `ink`: how lists and cards name an agent.
pub fn one(names: &[&str], size: f32, ink: Color) -> El {
    icon(&drawn(names).one, size).color(ink)
}

/// The tools a person can connect, in their published colours where those can be seen.
pub fn offered(names: &[&str], ink: Color) -> El {
    row()
        .gap(10.0)
        .items_center()
        .children(names.iter().map(|name| {
            let d = drawn(&[name]);
            icon(d.color.as_ref().unwrap_or(&d.one), 16.0).color(ink)
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_wins_over_the_handle_and_an_unknown_agent_stays_neutral() {
        assert_eq!(
            drawn(&["Build agent", "claude-studio"]).one.name,
            "claudecode"
        );
        assert_eq!(drawn(&["Codex", "claude-studio"]).one.name, "codex");
        assert_eq!(drawn(&["Build agent", "build-01"]).one.name, "agent");
        // What the session runs in comes first, where it says anything and names a tool we know.
        assert_eq!(drawn(&["codex", "claude-studio"]).one.name, "codex");
        assert_eq!(drawn(&["newtool", "claude-studio"]).one.name, "claudecode");
        assert_eq!(drawn(&["", "build-01"]).one.name, "agent");
    }
}
