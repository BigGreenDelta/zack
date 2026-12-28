//! Logos before the names of agents and services, as files of our own origin. A page carries a few
//! bytes per name, whatever the drawing weighs.
use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use zack_proto::mark::{self, Mark};

/// One colour, the colour of the text around it: lists and cards.
pub(crate) fn one(name: &str) -> String {
    masked(mark::agent(name))
}

/// The tool's own colours, on the screen that connects it.
pub(crate) fn colored(name: &str) -> String {
    let m = mark::agent(name);
    if published(m) {
        format!("<i class=\"mk col-{}\" aria-hidden=\"true\"></i>", m.id)
    } else {
        masked(m)
    }
}

/// Whether the coloured drawing can be a picture of its own. One that also borrows the colour of
/// the text would lose that part, so it stays one colour.
fn published(m: &Mark) -> bool {
    m.color.is_some_and(|svg| !svg.contains("currentColor"))
}

fn masked(m: &Mark) -> String {
    format!("<i class=\"mk one mk-{}\" aria-hidden=\"true\"></i>", m.id)
}

pub(crate) async fn file(Path(file): Path<String>) -> Response {
    let Some(svg) = file.strip_suffix(".svg").and_then(mark::file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        svg,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_has_its_rule_in_the_style_sheet() {
        for m in mark::MARKS.iter().chain([&mark::NEUTRAL]) {
            let rule = format!(".mk-{}{{--mk:url(/marks/{}.svg)}}", m.id, m.id);
            assert!(super::super::CSS.contains(&rule), "{rule}");
            let rule = format!(
                ".col-{}{{background:url(/marks/{}-color.svg) center/contain no-repeat}}",
                m.id, m.id
            );
            assert_eq!(super::super::CSS.contains(&rule), published(m), "{rule}");
        }
    }

    #[test]
    fn a_name_gets_its_tool_and_nothing_of_the_name_reaches_the_page() {
        assert!(one("codex-hetzner").contains("mk-codex"));
        assert!(colored("claude-macbook").contains("col-claudecode"));
        assert!(colored("cursor").contains("mk-cursor"));
        assert!(colored("kimi").contains("mk one mk-kimi"));
        for hostile in ["\"><script>", "../../etc"] {
            assert_eq!(
                one(hostile),
                "<i class=\"mk one mk-agent\" aria-hidden=\"true\"></i>"
            );
        }
    }

    #[tokio::test]
    async fn only_the_drawings_are_served() {
        let get = |name: &str| file(Path(name.to_owned()));
        assert_eq!(get("codex.svg").await.status(), StatusCode::OK);
        assert_eq!(get("slack-color.svg").await.status(), StatusCode::OK);
        for name in ["codex", "nope.svg", "../codex.svg", "cursor-color.svg"] {
            assert_eq!(get(name).await.status(), StatusCode::NOT_FOUND, "{name}");
        }
    }
}
