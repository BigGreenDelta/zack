//! Google: an owner or admin enters once what Zack is known as there, and then everybody signs in for
//! themselves. The pages that need a sign-in show [`card`].
use super::{
    tools::{Back, onward, wide},
    *,
};
use crate::{
    google::{self, CALLBACK, Purpose, SignedIn},
    hub::Trouble,
};
use axum::extract::Query;

const PATH: &str = "/google";
const INTRO: Words = Words(|| intro(t!("google.sign_in_first"), t!("google.browser_only")));
/// Google's own page for this, with the right kind of entry chosen already.
const CONSOLE: &str = "https://console.cloud.google.com/auth/overview/personal?apis=ws,wsmcp,tasksmcp&amp;clientType=web&amp;isAgent=true";

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(setup).post(setup_post))
        .route(CALLBACK, routing::get(back))
        .route("/google/{purpose}", routing::get(one).post(one_post))
}
fn sign_in(path: &str) -> SignIn<'_> {
    SignIn {
        path,
        intro: INTRO,
        front: false,
        kept: String::new(),
    }
}
fn path(purpose: Purpose) -> String {
    format!("{PATH}/{}", purpose.slug())
}

// For the whole workspace

async fn setup_page(
    app: &App,
    caller: &Caller,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let id = google::client(&mut tx, p.workspace).await?;
    drop(tx);
    let origin = &app.core.public_origin;
    let state = match &id {
        Some(id) => format!(
            "<p>{is_set_up}</p><p class=\"fine\">{}: {}</p>",
            t!("google.client_id"),
            esc(id),
            is_set_up = t!("google.is_set_up")
        ),
        None => format!(
            "<p>{wants_to_know}</p>",
            wants_to_know = t!("google.wants_to_know")
        ),
    };
    let how = match caller.admin {
        false if id.is_some() => String::new(),
        false => format!("<p>{owner_does}</p>", owner_does = t!("google.owner_does")),
        true => {
            let steps = format!(
                "<ol><li><a href=\"{CONSOLE}\" target=\"_blank\" rel=\"noreferrer\">{open_page}</a> {make_client}</li><li>{redirect}<input class=\"t\" readonly value=\"{}{CALLBACK}\" aria-label=\"Redirect URI\"></li><li>{copy_here}</li></ol><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><label class=\"f\">{client_id}<input class=\"t\" name=\"name\" autocomplete=\"off\" spellcheck=\"false\" placeholder=\"….apps.googleusercontent.com\" required></label><label class=\"f\">{client_secret}<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\" required></label><button class=\"p\" name=\"action\" value=\"set\">{save}</button></form><p class=\"fine\">{audience}</p>",
                esc(origin),
                csrf(app, &holder(caller), PATH),
                client_id = t!("google.client_id"),
                client_secret = t!("google.client_secret"),
                open_page = t!("google.open_page"),
                make_client = t!("google.make_client"),
                redirect = t!("google.redirect"),
                copy_here = t!("google.copy_here"),
                save = t!("google.save"),
                audience = t!("google.audience")
            );
            match id {
                None => steps,
                Some(_) => format!(
                    "<details><summary>{enter_again}</summary><p>{another_id}</p>{steps}</details>",
                    enter_again = t!("google.enter_again"),
                    another_id = t!("google.another_id")
                ),
            }
        }
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{}</h1>{state}{how}</article>",
        note(message),
        "Google"
    );
    Ok(wide(200, "Google", ("/tools", t!("tools.tools")), &main))
}
async fn setup(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(PATH).show(&app, &parts, 200, None)),
            Some(caller) => setup_page(&app, &caller, None).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn setup_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) || form.action != "set" {
            return Err(ErrorCode::Forbidden);
        }
        let secret = form.value.as_ref().ok_or(ErrorCode::InvalidInput)?;
        match google::set_client(&app, &caller, &form.name, secret).await {
            Ok(()) => Ok(redirect(PATH)),
            Err(ErrorCode::InvalidInput) => {
                let why = t!("google.not_an_id");
                setup_page(&app, &caller, Some(why)).await
            }
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}

// For one person

/// The sign-in of the person who looks at the page, for one purpose. `client` is [`google::client`].
pub(super) fn card(
    app: &App,
    caller: &Caller,
    purpose: Purpose,
    client: Option<&str>,
    signed_in: Option<&SignedIn>,
    message: Option<&str>,
) -> String {
    let what = match purpose {
        Purpose::Mail => {
            t!("google.reads_mail")
        }
        Purpose::Files => {
            t!("google.reads_files")
        }
    };
    let press = |class: &str, action: &str, label: &str| {
        let at = path(purpose);
        format!(
            "<form method=\"post\" action=\"{at}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button{class} name=\"action\" value=\"{action}\">{label}</button></form>",
            csrf(app, &holder(caller), &at)
        )
    };
    let first = " class=\"p\"";
    let body = match (signed_in, client, caller.admin) {
        (
            Some(SignedIn {
                email,
                ended: false,
            }),
            ..,
        ) => format!(
            "<p>{}</p>{}",
            t!("google.signed_in_as", name = cut(email, 120)),
            press("", "disconnect", t!("google.sign_out"))
        ),
        (_, None, true) => format!(
            "<p>{unknown_admin}</p><a class=\"p\" href=\"{PATH}\">{set_up}</a>",
            unknown_admin = t!("google.unknown_admin"),
            set_up = t!("google.set_up")
        ),
        (_, None, false) => format!(
            "<p>{unknown} {}{PATH}</p>",
            esc(&app.core.public_origin),
            unknown = t!("google.unknown")
        ),
        (Some(_), ..) => format!(
            "<p>{ended}</p>{}",
            press(first, "connect", t!("google.again")),
            ended = t!("google.ended")
        ),
        (None, ..) => format!(
            "<p>{what}</p>{}",
            press(first, "connect", t!("google.sign_in"))
        ),
    };
    let title = match purpose {
        Purpose::Mail => t!("google.your_mail"),
        Purpose::Files => t!("google.your_drive"),
    };
    format!(
        "<section class=\"card\">{}<h2>{title}</h2>{body}</section>",
        note(message)
    )
}
/// Only the card. Also where somebody lands when it did not work.
async fn one_page(
    app: &App,
    caller: &Caller,
    purpose: Purpose,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let client = google::client(&mut tx, p.workspace).await?;
    let mine = google::signed_in(&mut tx, p.workspace, p.actor, purpose).await?;
    drop(tx);
    let main = card(
        app,
        caller,
        purpose,
        client.as_deref(),
        mine.as_ref(),
        message,
    );
    Ok(wide(
        200,
        "Google",
        (purpose.page(), t!("google.where_you_were")),
        &main,
    ))
}
fn words(trouble: &Trouble) -> &'static str {
    tracing::warn!(trouble = trouble.kind(), "nobody was signed in to Google");
    match trouble {
        Trouble::SignIn => {
            t!("google.refused")
        }
        Trouble::Rejected(_) => {
            t!("google.wrong_client")
        }
        _ => t!("google.not_reached"),
    }
}
async fn one(State(app): AppRef, Path(slug): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let purpose = Purpose::from_slug(&slug).ok_or(ErrorCode::NotFound)?;
        match person(&app, &parts).await? {
            None => Ok(sign_in(&path(purpose)).show(&app, &parts, 200, None)),
            Some(caller) => one_page(&app, &caller, purpose, None).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn one_post(State(app): AppRef, Path(slug): Path<String>, request: Request) -> Response {
    let run = async {
        let purpose = Purpose::from_slug(&slug).ok_or(ErrorCode::NotFound)?;
        let path = path(purpose);
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&path).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        match form.action.as_str() {
            "connect" => match google::begin(&app, &caller, purpose).await {
                Ok(address) => Ok(onward("Google", &address)),
                Err(ErrorCode::NotFound) => one_page(&app, &caller, purpose, None).await,
                Err(code) => Err(code),
            },
            "disconnect" => {
                google::sign_out(&app, &caller, purpose).await?;
                Ok(redirect(purpose.page()))
            }
            _ => Err(ErrorCode::InvalidInput),
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn back(State(app): AppRef, Query(back): Query<Back>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect("/"));
        };
        let state = back.state.as_deref().unwrap_or_default();
        let (code, issuer) = (back.code.as_deref(), back.iss.as_deref());
        match google::finish(&app, &caller, state, code, issuer).await {
            Ok((purpose, Ok(()))) => Ok(redirect(purpose.page())),
            Ok((_, Err(Trouble::Code(code)))) => Err(code),
            Ok((purpose, Err(trouble))) => {
                one_page(&app, &caller, purpose, Some(words(&trouble))).await
            }
            Err(ErrorCode::Expired) => Ok(notice(410, t!("tools.over"), t!("google.over_why"))),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
