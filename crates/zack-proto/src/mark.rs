//! Which logo stands for a name: of an agent, a model, a service, a key or a system. The app and the
//! server pages both ask here. The drawings live in `crates/zack-app/assets/agents`, their sources in
//! `THIRD-PARTY-NOTICES.md`.

/// What a mark names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Something that works in Zack under its own name, or the model in it.
    Tool,
    Service,
    System,
}
use Kind::{Service, System, Tool};

pub struct Mark {
    /// What the drawing is called in file names and URLs.
    pub id: &'static str,
    pub kind: Kind,
    /// Words of a name that mean this mark, lower case.
    words: &'static [&'static str],
    /// One colour: it takes the colour of the text around it.
    pub svg: &'static str,
    /// The owner's colour for that drawing, if the logo has only one.
    pub tint: Option<u32>,
    /// The owner's own version in several colours, or on its plate.
    pub full: Option<&'static str>,
}
impl Mark {
    const fn tint(self, rgb: u32) -> Self {
        Self {
            tint: Some(rgb),
            ..self
        }
    }
    const fn full(self, svg: &'static str) -> Self {
        Self {
            full: Some(svg),
            ..self
        }
    }
}

const fn mark(
    svg: &'static str,
    id: &'static str,
    kind: Kind,
    words: &'static [&'static str],
) -> Mark {
    Mark {
        id,
        kind,
        words,
        svg,
        tint: None,
        full: None,
    }
}
macro_rules! svg {
    ($file:literal) => {
        include_str!(concat!("../../zack-app/assets/agents/", $file, ".svg"))
    };
}

/// An agent whose tool nobody can tell: a prompt, not a letter that reads like a person.
pub static NEUTRAL: Mark = mark(svg!("agent"), "agent", Tool, &["agent"]);

/// In order: of `codex-hetzner` Codex is meant, so tools stand before services and systems.
#[rustfmt::skip]
pub static MARKS: &[Mark] = &[
    // Agents. GitHub and Slack are here as well: Zack's own connectors write under their names.
    mark(svg!("claudecode"), "claudecode", Tool, &["claude", "claudecode"]).tint(0xD97757),
    mark(svg!("codex"), "codex", Tool, &["codex"]).full(svg!("codex-color")),
    mark(svg!("opencode"), "opencode", Tool, &["opencode"]),
    mark(svg!("hermesagent"), "hermesagent", Tool, &["hermes", "hermesagent"]).full(svg!("hermesagent-color")),
    mark(svg!("ohmypi"), "ohmypi", Tool, &["ohmypi", "omp"]).full(svg!("ohmypi-color")),
    mark(svg!("pi"), "pi", Tool, &["pi"]),
    mark(svg!("cursor"), "cursor", Tool, &["cursor"]),
    mark(svg!("gemini"), "gemini", Tool, &["gemini", "geminicli"]).full(svg!("gemini-color")),
    mark(svg!("antigravity"), "antigravity", Tool, &["antigravity"]).full(svg!("antigravity-color")),
    mark(svg!("grok"), "grok", Tool, &["grok"]),
    mark(svg!("kimi"), "kimi", Tool, &["kimi", "moonshot"]),
    mark(svg!("qwen"), "qwen", Tool, &["qwen"]).tint(0x615CED),
    mark(svg!("githubcopilot"), "githubcopilot", Tool, &["copilot", "githubcopilot"]),
    mark(svg!("windsurf"), "windsurf", Tool, &["windsurf"]),
    mark(svg!("zed"), "zed", Tool, &["zed"]).tint(0x084CCF),
    mark(svg!("amp"), "amp", Tool, &["amp", "ampcode"]).tint(0xF34E3F),
    mark(svg!("factory"), "factory", Tool, &["droid", "factory"]),
    mark(svg!("goose"), "goose", Tool, &["goose"]),
    mark(svg!("kiro"), "kiro", Tool, &["kiro"]).full(svg!("kiro-color")),
    mark(svg!("cline"), "cline", Tool, &["cline"]),
    mark(svg!("roocode"), "roocode", Tool, &["roo", "roocode"]),
    mark(svg!("aider"), "aider", Tool, &["aider"]),
    mark(svg!("continue"), "continue", Tool, &["continue", "continuedev"]),
    mark(svg!("t3code"), "t3code", Tool, &["t3", "t3code"]).full(svg!("t3code-color")),
    mark(svg!("openclaw"), "openclaw", Tool, &["openclaw"]).tint(0xFF4D4D),
    mark(svg!("github"), "github", Tool, &["github", "gh", "ghcr"]),
    mark(svg!("slack"), "slack", Tool, &["slack"]).full(svg!("slack-color")),
    // Models.
    mark(svg!("openai"), "openai", Tool, &["openai", "chatgpt", "gpt"]),
    mark(svg!("anthropic"), "anthropic", Tool, &["anthropic"]),
    mark(svg!("mistral"), "mistral", Tool, &["mistral"]).full(svg!("mistral-color")),
    mark(svg!("deepseek"), "deepseek", Tool, &["deepseek"]).tint(0x4D6BFE),
    mark(svg!("meta"), "meta", Tool, &["meta", "llama", "metaai"]).tint(0x0467DF),
    mark(svg!("xai"), "xai", Tool, &["xai"]),
    // Services.
    mark(svg!("gitlab"), "gitlab", Service, &["gitlab"]).full(svg!("gitlab-color")),
    mark(svg!("railway"), "railway", Service, &["railway"]),
    mark(svg!("vercel"), "vercel", Service, &["vercel"]),
    mark(svg!("cloudflare"), "cloudflare", Service, &["cloudflare"]).tint(0xF38020),
    mark(svg!("stripe"), "stripe", Service, &["stripe"]).tint(0x635BFF),
    mark(svg!("resend"), "resend", Service, &["resend"]),
    mark(svg!("supabase"), "supabase", Service, &["supabase"]).tint(0x3FCF8E),
    mark(svg!("neon"), "neon", Service, &["neon"]).tint(0x34D59A),
    mark(svg!("postgresql"), "postgresql", Service, &["postgres", "postgresql", "pg", "psql"]).tint(0x4169E1),
    mark(svg!("aws"), "aws", Service, &["aws", "amazon"]),
    mark(svg!("googlecloud"), "googlecloud", Service, &["googlecloud", "gcloud", "gcp"]).full(svg!("googlecloud-color")),
    mark(svg!("azure"), "azure", Service, &["azure"]).full(svg!("azure-color")),
    mark(svg!("hetzner"), "hetzner", Service, &["hetzner"]).tint(0xD50C2D),
    mark(svg!("docker"), "docker", Service, &["docker", "dockerhub"]).tint(0x2496ED),
    mark(svg!("gmail"), "gmail", Service, &["gmail", "googlemail"]).full(svg!("gmail-color")),
    mark(svg!("googledrive"), "googledrive", Service, &["googledrive", "gdrive"]).full(svg!("googledrive-color")),
    mark(svg!("googledocs"), "googledocs", Service, &["googledocs", "gdocs"]).tint(0x4285F4),
    mark(svg!("googlesheets"), "googlesheets", Service, &["googlesheets", "gsheets"]).tint(0x34A853),
    mark(svg!("googlecalendar"), "googlecalendar", Service, &["googlecalendar", "gcal"]).full(svg!("googlecalendar-color")),
    mark(svg!("googlemeet"), "googlemeet", Service, &["googlemeet", "gmeet"]).full(svg!("googlemeet-color")),
    mark(svg!("google"), "google", Service, &["google"]).full(svg!("google-color")),
    mark(svg!("notion"), "notion", Service, &["notion"]),
    mark(svg!("linear"), "linear", Service, &["linear"]).tint(0x5E6AD2),
    mark(svg!("figma"), "figma", Service, &["figma"]).full(svg!("figma-color")),
    mark(svg!("sentry"), "sentry", Service, &["sentry"]).tint(0x362D59),
    mark(svg!("posthog"), "posthog", Service, &["posthog"]),
    mark(svg!("clerk"), "clerk", Service, &["clerk"]).tint(0x6C47FF),
    mark(svg!("twilio"), "twilio", Service, &["twilio"]).tint(0xF22F46),
    mark(svg!("context7"), "context7", Service, &["context7"]).full(svg!("context7-color")),
    mark(svg!("playwright"), "playwright", Service, &["playwright"]).full(svg!("playwright-color")),
    mark(svg!("clockify"), "clockify", Service, &["clockify"]).tint(0x03A9F4),
    mark(svg!("outline"), "outline", Service, &["outline"]),
    mark(svg!("discord"), "discord", Service, &["discord"]).tint(0x5865F2),
    mark(svg!("telegram"), "telegram", Service, &["telegram"]).tint(0x26A5E4),
    mark(svg!("whatsapp"), "whatsapp", Service, &["whatsapp"]).tint(0x25D366),
    mark(svg!("huggingface"), "huggingface", Service, &["huggingface", "hf"]).tint(0xFFD21E),
    mark(svg!("npm"), "npm", Service, &["npm", "npmjs"]).tint(0xCB3837),
    mark(svg!("pypi"), "pypi", Service, &["pypi"]).tint(0x3775A9),
    mark(svg!("betterauth"), "betterauth", Service, &["betterauth"]),
    // Systems. A distribution stands before Linux.
    mark(svg!("raspberrypi"), "raspberrypi", System, &["raspberrypi", "raspberry", "raspbian"]).full(svg!("raspberrypi-color")),
    mark(svg!("ubuntu"), "ubuntu", System, &["ubuntu"]).tint(0xE95420),
    mark(svg!("debian"), "debian", System, &["debian"]).tint(0xA81D33),
    mark(svg!("archlinux"), "archlinux", System, &["archlinux", "arch"]).tint(0x1793D1),
    mark(svg!("android"), "android", System, &["android"]).tint(0x3DDC84),
    mark(svg!("linux"), "linux", System, &["linux"]),
    mark(svg!("windows"), "windows", System, &["windows"]).tint(0x0078D4),
    mark(svg!("apple"), "apple", System, &["apple", "mac", "macos", "macbook", "imac", "iphone", "ipad", "ios", "darwin"]),
];

/// The marks a name talks about, in its own order: `codex-hetzner`, `Claude Code`, `RAILWAY_TOKEN`.
///
/// Only whole words count, a trailing number aside, so `amazed` is not Zed and `pipeline` is not Pi.
/// Up to three neighbouring words count as one: `Open Code`, `Oh My Pi`. They are used up then, so
/// `Raspberry Pi` is not Pi.
fn hits(name: &str) -> Vec<&'static Mark> {
    let name = name.to_ascii_lowercase();
    // A letter of any alphabet belongs to its word: `Müclaude` is not Claude.
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let (mut found, mut at) = (vec![], 0);
    while at < words.len() {
        let hit = (1..=3.min(words.len() - at)).rev().find_map(|n| {
            let whole = words[at..at + n].concat();
            // `claude2` is Claude, but `t3` and `context7` carry their number in the name.
            let bare = whole.trim_end_matches(|c: char| c.is_ascii_digit());
            let is = |w: &&str| **w == whole || **w == *bare;
            Some((n, MARKS.iter().find(|m| m.words.iter().any(is))?))
        });
        at += hit.map_or(1, |(n, _)| n);
        found.extend(hit.map(|(_, m)| m));
    }
    found
}
fn first(found: impl IntoIterator<Item = &'static Mark>) -> Option<&'static Mark> {
    let place = |m: &&Mark| MARKS.iter().position(|x| x.id == m.id);
    found.into_iter().min_by_key(place)
}

/// The mark of anything with a name.
pub fn of(name: &str) -> Option<&'static Mark> {
    first(hits(name))
}

/// The tool an agent's name talks about. Where it runs does not count: `build-macbook` is not Apple.
pub fn tool(client: &str) -> Option<&'static Mark> {
    first(hits(client).into_iter().filter(|m| m.kind == Tool))
}

/// The mark of an agent, the neutral one if its name says nothing.
pub fn agent(client: &str) -> &'static Mark {
    tool(client).unwrap_or(&NEUTRAL)
}

/// The drawing behind a file name.
pub fn file(id: &str) -> Option<&'static str> {
    let mark = MARKS.iter().chain([&NEUTRAL]).find(|m| m.id == id)?;
    Some(mark.svg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_finds_its_mark() {
        for (id, names) in [
            (
                "claudecode",
                "claude-macbook, Claude Code, claude2, claude-studio",
            ),
            (
                "codex",
                "codex-hetzner, codex on railway, raspberry-pi-codex",
            ),
            (
                "opencode",
                "opencode@studio, Open Code, open-code, OpenCode",
            ),
            ("hermesagent", "Hermes Agent, hermes-fra, hermes"),
            ("ohmypi", "Oh My Pi, oh-my-pi, omp"),
            ("pi", "Pi, pi-hetzner"),
            ("cursor", "Cursor"),
            ("gemini", "gemini_cli, Gemini CLI, GEMINI_API_KEY"),
            ("antigravity", "antigravity, Antigravity 2"),
            ("grok", "grok.box, Grok"),
            ("kimi", "kimi-k2, Kimi"),
            ("qwen", "qwen, Qwen3"),
            ("githubcopilot", "GitHub Copilot, GitHubCopilot, Copilot"),
            ("windsurf", "windsurf-1"),
            ("zed", "zed, Zed"),
            ("amp", "Amp, amp-studio"),
            ("factory", "Droid, Factory, Factory Droid"),
            ("goose", "Goose"),
            ("kiro", "Kiro"),
            ("cline", "Cline"),
            ("roocode", "Roo, Roo Code"),
            ("aider", "Aider"),
            ("continue", "Continue"),
            ("t3code", "T3 Code, t3-code, t3, T3_TOKEN"),
            ("openclaw", "OpenClaw"),
            ("openai", "OpenAI, OPENAI_API_KEY, gpt-5"),
            ("anthropic", "Anthropic, ANTHROPIC_API_KEY"),
            ("google", "Google, GOOGLE_CLIENT_SECRET"),
            ("mistral", "Mistral"),
            ("deepseek", "DeepSeek"),
            ("meta", "Meta, llama-4"),
            ("xai", "xAI, XAI_API_KEY"),
            ("github", "GitHub, zack-github, GH_TOKEN, pay/GITHUB_TOKEN"),
            ("gitlab", "GitLab"),
            ("slack", "Slack, SLACK_BOT_TOKEN"),
            ("railway", "Railway, RAILWAY_TOKEN"),
            ("vercel", "Vercel, VERCEL_TOKEN"),
            ("cloudflare", "Cloudflare, CLOUDFLARE_API_TOKEN"),
            ("stripe", "Stripe, STRIPE_SECRET_KEY"),
            ("resend", "Resend, RESEND_API_KEY"),
            ("supabase", "Supabase"),
            ("neon", "Neon"),
            ("postgresql", "Postgres, PostgreSQL, POSTGRES_URL"),
            ("aws", "AWS, AWS_SECRET_ACCESS_KEY"),
            ("googlecloud", "Google Cloud, GCP_KEY"),
            ("azure", "Azure"),
            ("hetzner", "Hetzner, HETZNER_TOKEN"),
            ("docker", "Docker"),
            ("gmail", "Gmail"),
            ("googledrive", "Google Drive"),
            ("googledocs", "Google Docs"),
            ("googlesheets", "Google Sheets"),
            ("googlecalendar", "Google Calendar, GOOGLE_CALENDAR_ID"),
            ("googlemeet", "Google Meet"),
            ("notion", "Notion"),
            ("linear", "Linear, LINEAR_API_KEY"),
            ("figma", "Figma"),
            ("sentry", "Sentry, SENTRY_DSN"),
            ("posthog", "PostHog"),
            ("clerk", "Clerk"),
            ("twilio", "Twilio"),
            ("context7", "Context7, CONTEXT7_API_KEY"),
            ("playwright", "Playwright"),
            ("clockify", "Clockify"),
            ("outline", "Outline"),
            ("discord", "Discord"),
            ("telegram", "Telegram"),
            ("whatsapp", "WhatsApp"),
            ("huggingface", "Hugging Face, HF_TOKEN"),
            ("npm", "npm, NPM_TOKEN"),
            ("pypi", "PyPI"),
            ("betterauth", "Better Auth, BETTER_AUTH_SECRET"),
            ("apple", "Apple, macOS, iPhone, macbook"),
            ("windows", "Windows, Windows 11"),
            ("linux", "Linux"),
            ("ubuntu", "Ubuntu, Ubuntu 24.04, Ubuntu Linux"),
            ("debian", "Debian"),
            ("archlinux", "Arch, Arch Linux"),
            ("raspberrypi", "Raspberry Pi, raspberry-pi-5"),
            ("android", "Android"),
        ] {
            for name in names.split(", ") {
                assert_eq!(of(name).map(|m| m.id), Some(id), "{name}");
            }
        }
    }

    #[test]
    fn a_name_that_says_nothing_has_no_mark() {
        for name in [
            "",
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
            "pipeline",
            "context",
            "t4",
            "metadata",
            "example",
            "march",
            "DATABASE_URL",
            "stripes",
            "neonatal",
            "discontinue",
            "champ",
        ] {
            assert!(of(name).is_none(), "{name}");
            assert_eq!(agent(name).id, "agent", "{name}");
        }
    }

    #[test]
    fn an_agent_never_wears_the_logo_of_the_place_it_runs_in() {
        for name in [
            "macbook",
            "build-linux",
            "hetzner-1",
            "raspberry-pi",
            "Windows PC",
        ] {
            assert_eq!(agent(name).id, "agent", "{name}");
        }
        assert_eq!(agent("macbook-codex").id, "codex");
        assert_eq!(agent("zack-github").id, "github");
    }

    /// The server serves these files and Rune draws them: they stay small and self-contained.
    #[test]
    fn every_drawing_is_a_small_svg_without_scripts_or_outside_links() {
        let mut whole = 0;
        for m in MARKS.iter().chain([&NEUTRAL]) {
            for svg in [Some(m.svg), m.full].into_iter().flatten() {
                whole += svg.len();
                assert!(svg.starts_with("<svg "), "{}", m.id);
                assert!(svg.trim_end().ends_with("</svg>"), "{}", m.id);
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
            // Rune draws a file in its own colours only when it finds one written like this.
            if let Some(full) = m.full {
                let own = ["fill=\"#", "stroke=\"#", "stop-color=\"#"];
                assert!(
                    own.iter().any(|c| full.contains(c)),
                    "{} is drawn plain",
                    m.id
                );
            }
            // One colour means one colour: nothing in it may name its own.
            for own in ["fill=\"#", "stroke=\"#", "stop-color=", "fill=\"url("] {
                assert!(!m.svg.contains(own), "{} is not one colour", m.id);
            }
            assert!(m.tint.is_none() || m.full.is_none(), "{}", m.id);
            assert_eq!(file(m.id), Some(m.svg), "{}", m.id);
        }
        assert!(whole < 300_000, "{whole} bytes of logos");
        assert!(file("../codex").is_none());
    }
}
