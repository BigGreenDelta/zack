//! The language of a page and of a mail: the one the browser asks for. What agents read stays English.
use axum::{extract::Request, middleware::Next, response::Response};

tokio::task_local! {
    static LANG: usize;
}
/// Lets the words of [`t!`] follow the browser for everything that `work` does. A task it starts is
/// not part of it.
pub(crate) async fn speak(request: Request, next: Next) -> Response {
    let asked = crate::text(request.headers(), "accept-language").map(str::to_owned);
    follow(asked.as_deref(), next.run(request)).await
}
pub(crate) fn follow<T>(
    asked: Option<&str>,
    work: impl Future<Output = T>,
) -> impl Future<Output = T> {
    zack_i18n::ASKED.get_or_init(|| || LANG.try_with(|l| *l).ok());
    LANG.scope(
        zack_i18n::for_accept_language(asked.unwrap_or_default()),
        work,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html;

    async fn read(language: Option<&str>, accept: &str) -> String {
        let request = Request::get("/nowhere").header("accept", accept);
        let request = request.body(axum::body::Body::empty()).unwrap();
        let page = follow(language, html::unknown(request)).await;
        let body = axum::body::to_bytes(page.into_body(), html::PAGE_LIMIT).await;
        String::from_utf8(body.unwrap().into()).unwrap()
    }

    #[tokio::test]
    async fn a_page_speaks_the_language_of_the_browser_and_an_answer_for_programs_does_not() {
        let german = read(Some("de-AT,de;q=0.9,en;q=0.8"), "text/html").await;
        assert!(german.contains("<html lang=\"de\">"), "{german}");
        assert!(german.contains("Hier ist keine Seite"), "{german}");
        for language in [None, Some("en-US,de;q=0.5"), Some("fr")] {
            let page = read(language, "text/html").await;
            assert!(page.contains("<html lang=\"en\">"), "{page}");
            assert!(page.contains("There is no page here"), "{page}");
        }
        let plain = read(Some("de"), "application/json").await;
        assert!(plain.contains("No such route."), "{plain}");
    }
}
