//! The stylesheet, the script and the wordmark. Their addresses carry a digest of the
//! content, so a browser fetches each of them once.
use super::*;

const CSS: &str = include_str!("../style.css");
const JS: &str = include_str!("app.js");
const NAV: &str = include_str!("nav.svg");
/// The file is final. Only its two gradient stops follow the theme.
const WORDMARK: &str = include_str!("../../../../docs/brand/wordmark.svg");

struct Asset {
    name: String,
    kind: &'static str,
    body: String,
}
static ASSETS: LazyLock<[Asset; 5]> = LazyLock::new(|| {
    let asset = |stem: &str, end: &str, kind, body: String| Asset {
        name: format!(
            "{stem}-{}.{end}",
            &hex::encode(sha256(body.as_bytes()))[..12]
        ),
        kind,
        body,
    };
    let svg = "image/svg+xml";
    let dark = asset("mark-dark", "svg", svg, WORDMARK.into());
    let ink = WORDMARK
        .replace("#ffffff", "#111215")
        .replace("#b9c7ec", "#111215");
    let light = asset("mark-light", "svg", svg, ink);
    let nav = asset("nav", "svg", svg, NAV.into());
    let css = CSS
        .replace("@MARK_LIGHT@", &light.name)
        .replace("@MARK_DARK@", &dark.name)
        .replace("@NAV@", &nav.name);
    [
        asset("style", "css", "text/css; charset=utf-8", css),
        asset("app", "js", "text/javascript; charset=utf-8", JS.into()),
        light,
        dark,
        nav,
    ]
});
pub(super) fn style() -> &'static str {
    &ASSETS[0].name
}
pub(super) fn script() -> &'static str {
    &ASSETS[1].name
}

pub(super) async fn serve(Path(name): Path<String>, request: Request) -> Response {
    let stem = |name: &str| name.rsplit_once('-').map(|(stem, _)| stem.to_owned());
    if let Some(asset) = ASSETS.iter().find(|a| a.name == name) {
        let headers = [
            (header::CONTENT_TYPE, asset.kind),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ];
        return (headers, asset.body.as_str()).into_response();
    }
    // A page from before an update asks for the old one. The new one is closer than nothing.
    match ASSETS.iter().find(|a| stem(&a.name) == stem(&name)) {
        Some(asset) => (
            [
                (header::CONTENT_TYPE, asset.kind),
                (header::CACHE_CONTROL, "no-store"),
            ],
            asset.body.as_str(),
        )
            .into_response(),
        None => unknown(request).await,
    }
}
