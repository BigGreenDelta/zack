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
