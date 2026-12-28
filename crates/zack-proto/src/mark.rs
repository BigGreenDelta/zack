//! Which logo stands for a client name. The app and the server pages both ask here.
//!
//! A mark only ever names its tool: the drawing is used as published, never bent or recoloured.
//! The SVGs live in `crates/zack-app/assets/agents`, their sources in `THIRD-PARTY-NOTICES.md`.

pub struct Mark {
    /// What the drawing is called in file names and URLs.
    pub id: &'static str,
    /// Words of a client name that mean this tool, lower case.
    words: &'static [&'static str],
    /// One colour: every part takes the colour of the text around it.
    pub one: &'static str,
    /// The published colours, only where all of them stand out on every look.
    pub color: Option<&'static str>,
}

macro_rules! svg {
    ($name:literal) => {
        include_str!(concat!("../../zack-app/assets/agents/", $name, ".svg"))
    };
}
macro_rules! mark {
    ($id:literal, [$($word:literal),+]) => {
        Mark { id: $id, words: &[$($word),+], one: svg!($id), color: None }
    };
    ($id:literal, [$($word:literal),+], color) => {
        Mark {
            id: $id,
            words: &[$($word),+],
            one: svg!($id),
            color: Some(include_str!(concat!("../../zack-app/assets/agents/", $id, "-color.svg"))),
        }
    };
}

/// An agent whose tool nobody can tell: a prompt, not a letter that reads like a person.
pub static NEUTRAL: Mark = mark!("agent", ["agent"]);

/// In order: "GitHub Copilot" is Copilot, so it stands before GitHub.
pub static MARKS: [Mark; 14] = [
    mark!("claudecode", ["claude", "claudecode"], color),
    mark!("codex", ["codex"]),
    mark!("cursor", ["cursor"]),
    mark!("opencode", ["opencode"]),
    mark!("antigravity", ["antigravity"]),
    mark!("gemini", ["gemini"]),
    mark!("grok", ["grok"]),
    mark!("kimi", ["kimi"]),
    mark!("qwen", ["qwen"]),
    mark!("githubcopilot", ["copilot", "githubcopilot"]),
    mark!("windsurf", ["windsurf"]),
    mark!("zed", ["zed"]),
    mark!("github", ["github"]),
    mark!("slack", ["slack"]),
];

/// The tool a client name talks about: `codex-hetzner`, `Claude Code`, `opencode@studio`.
/// Only whole words count, a trailing number aside, so `amazed` is not Zed. Two neighbouring words
/// count as one as well: `Open Code`.
pub fn of(client: &str) -> Option<&'static Mark> {
    let name = client.to_ascii_lowercase();
    let words: Vec<&str> = name
        // A letter of any alphabet belongs to its word: `Müclaude` is not Claude.
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .collect();
    let joined: Vec<String> = words.windows(2).map(<[&str]>::concat).collect();
    MARKS.iter().find(|m| {
        m.words
            .iter()
            .any(|w| words.contains(w) || joined.iter().any(|j| j == w))
    })
}

/// The word to look an agent up by: the tool its sessions say they run in, if that is one we
/// know, else its name.
pub fn known<'a>(client: Option<&'a str>, name: &'a str) -> &'a str {
    client.filter(|c| of(c).is_some()).unwrap_or(name)
}

/// The mark of an agent, the neutral one if its name says nothing.
pub fn agent(client: &str) -> &'static Mark {
    of(client).unwrap_or(&NEUTRAL)
}

/// The drawing behind a file name: `codex`, `codex-color`.
pub fn file(name: &str) -> Option<&'static str> {
    let (id, color) = match name.strip_suffix("-color") {
        Some(id) => (id, true),
        None => (name, false),
    };
    let mark = MARKS.iter().chain([&NEUTRAL]).find(|m| m.id == id)?;
    if color { mark.color } else { Some(mark.one) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_name_finds_its_tool() {
        for (name, id) in [
            ("claude-macbook", "claudecode"),
            ("Claude Code", "claudecode"),
            ("claude2", "claudecode"),
            ("codex-hetzner", "codex"),
            ("Cursor", "cursor"),
            ("opencode@studio", "opencode"),
            ("Open Code", "opencode"),
            ("open-code", "opencode"),
            ("OpenCode", "opencode"),
            ("antigravity", "antigravity"),
            ("gemini_cli", "gemini"),
            ("grok.box", "grok"),
            ("kimi-k2", "kimi"),
            ("qwen", "qwen"),
            ("GitHub Copilot", "githubcopilot"),
            ("GitHubCopilot", "githubcopilot"),
            ("windsurf-1", "windsurf"),
            ("zed", "zed"),
            ("GitHub", "github"),
            ("zack-github", "github"),
            ("Slack", "slack"),
        ] {
            assert_eq!(of(name).map(|m| m.id), Some(id), "{name}");
        }
    }

    #[test]
    fn a_name_that_says_nothing_gets_the_neutral_mark() {
        for name in [
            "",
            "macbook",
            "build-01",
            "amazed",
            "cursory",
            "codexa",
            "Mara",
            "ägent",
            "Müclaude",
            "claudeü",
            "Fäzed",
            "grokß",
            "Räcodex",
            // No drawing of it is readable at 16 px.
            "hermes-fra",
        ] {
            assert!(of(name).is_none(), "{name}");
            assert_eq!(agent(name).id, "agent", "{name}");
        }
    }

    #[test]
    fn the_tool_of_a_session_beats_the_name_only_if_it_is_known() {
        assert_eq!(known(Some("codex"), "claude-studio"), "codex");
        assert_eq!(known(Some("newtool"), "claude-studio"), "claude-studio");
        assert_eq!(known(None, "build-01"), "build-01");
    }

    /// The server serves these files and Rune draws them: they stay small and self-contained.
    #[test]
    fn every_drawing_is_a_small_svg_without_scripts_or_outside_links() {
        for m in MARKS.iter().chain([&NEUTRAL]) {
            for svg in [Some(m.one), m.color].into_iter().flatten() {
                assert!(svg.starts_with("<svg "), "{}", m.id);
                assert!(svg.contains("viewBox="), "{}", m.id);
                assert!(svg.len() < 24_000, "{} has {} bytes", m.id, svg.len());
                let low = svg.to_ascii_lowercase();
                for bad in [
                    "<script",
                    "<foreignobject",
                    "<image",
                    "<a ",
                    "href=",
                    "@import",
                    "<style",
                    "style=",
                    " onload=",
                    " onclick=",
                    "url(http",
                ] {
                    assert!(!low.contains(bad), "{} contains {bad}", m.id);
                }
            }
            // One colour means one colour: nothing in it may name its own.
            for own in ["fill=\"#", "stroke=\"#", "stop-color="] {
                assert!(!m.one.contains(own), "{} is not one colour", m.id);
            }
            // The pages draw colours as a picture of their own, which inherits no text colour.
            assert!(
                !m.color.is_some_and(|c| c.contains("currentColor")),
                "{}",
                m.id
            );
            assert_eq!(file(m.id), Some(m.one), "{}", m.id);
        }
        assert!(file("claudecode-color").is_some());
        assert!(file("codex-color").is_none());
        assert!(file("../codex").is_none());
    }
}
