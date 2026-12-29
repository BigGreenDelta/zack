//! Logos before the names of agents and services, as files of our own origin. A page carries a few
//! bytes per name, whatever the drawing weighs.
use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use zack_proto::mark;

/// The logo of an agent, the neutral one if its name says nothing.
pub(crate) fn one(name: &str) -> String {
    tag(mark::agent(name).id)
}

/// The logo of anything with a name, a service, a key or a system, or nothing.
pub(crate) fn known(name: &str) -> String {
    mark::of(name).map_or_else(String::new, |m| tag(m.id))
}
fn tag(id: &str) -> String {
    format!("<i class=\"mk mk-{id}\" aria-hidden=\"true\"></i>")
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
        }
    }

    #[test]
    fn a_name_gets_its_tool_and_nothing_of_the_name_reaches_the_page() {
        assert!(one("codex-hetzner").contains("mk-codex"));
        assert!(known("RAILWAY_TOKEN").contains("mk-railway"));
        assert!(known("Browser on Mac").contains("mk-apple"));
        assert_eq!(known("\"><script>"), "");
        for hostile in ["\"><script>", "../../etc"] {
            assert_eq!(
                one(hostile),
                "<i class=\"mk mk-agent\" aria-hidden=\"true\"></i>"
            );
        }
    }

    #[tokio::test]
    async fn only_the_drawings_are_served() {
        let get = |name: &str| file(Path(name.to_owned()));
        assert_eq!(get("codex.svg").await.status(), StatusCode::OK);
        for name in ["codex", "nope.svg", "../codex.svg"] {
            assert_eq!(get(name).await.status(), StatusCode::NOT_FOUND, "{name}");
        }
    }
}
