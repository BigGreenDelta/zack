//! Logos before the names of agents and services, as files of our own origin. A page carries a few
//! bytes per name, whatever the drawing weighs.
use crate::keys::sha256;
use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use std::{fmt::Write, sync::LazyLock};
use zack_proto::mark;

/// Which class is which drawing. A file of its own, so a page pays for one line and not for every
/// logo there is.
static SHEET: LazyLock<String> = LazyLock::new(|| {
    let mut css = String::new();
    for m in mark::MARKS.iter().chain([&mark::NEUTRAL]) {
        let _ = writeln!(css, ".mk-{}{{--mk:url(/marks/{}.svg)}}", m.id, m.id);
    }
    css
});
/// The address changes with the content, so a browser never keeps an old list.
static LINK: LazyLock<String> = LazyLock::new(|| {
    let version = hex::encode(&sha256(SHEET.as_bytes())[..4]);
    format!("<link rel=\"stylesheet\" href=\"/marks.css?v={version}\">")
});
/// What the head of a page needs if there is a logo in `main`.
pub(super) fn link(main: &str) -> &'static str {
    if main.contains("<i class=\"mk ") {
        &LINK
    } else {
        ""
    }
}
pub(super) async fn sheet() -> impl IntoResponse {
    served("text/css; charset=utf-8", SHEET.as_str())
}
fn served(kind: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "public, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
}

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

/// The logo of a service, or nothing for one without.
pub(super) fn service(name: &str) -> String {
    mark::of(name).map_or(String::new(), |mark| {
        format!("<i class=\"mk mk-{}\" aria-hidden=\"true\"></i>", mark.id)
    })
}

pub(crate) async fn file(Path(file): Path<String>) -> Response {
    let Some(svg) = file.strip_suffix(".svg").and_then(mark::file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    served("image/svg+xml", svg).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_with_a_logo_asks_for_the_sheet() {
        assert!(SHEET.contains(".mk-codex{--mk:url(/marks/codex.svg)}\n"));
        assert!(link(&format!("<b>{}Codex</b>", one("codex"))).contains("/marks.css?v="));
        assert_eq!(link("<b>Codex</b>"), "");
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
