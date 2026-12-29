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
const INTRO: Words = Words(|| intro(t!("hub.google_intro_title"), t!("hub.google_intro_text")));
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
            "<p>{google_ready}</p><p class=\"fine\">{client_id}: {}</p>",
            esc(id),
            google_ready = t!("hub.google_ready"),
            client_id = t!("hub.client_id")
        ),
        None => format!("<p>{google_why}</p>", google_why = t!("hub.google_why")),
    };
    let how = match caller.admin {
        false if id.is_some() => String::new(),
        false => format!(
            "<p>{google_admin}</p>",
            google_admin = t!("hub.google_admin")
        ),
        true => {
            let steps = format!(
                "<ol><li><a href=\"{CONSOLE}\" target=\"_blank\" rel=\"noreferrer\">{google_step1}</a><br><span>{google_step1b}</span></li><li><span>{google_step2}</span><input class=\"t\" readonly value=\"{}{CALLBACK}\" aria-label=\"Redirect URI\"></li><li>{google_step3}</li></ol><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><label class=\"f\">{client_id}<input class=\"t\" name=\"name\" autocomplete=\"off\" spellcheck=\"false\" placeholder=\"….apps.googleusercontent.com\" required></label><label class=\"f\">{client_secret}<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\" required></label><button class=\"p\" name=\"action\" value=\"set\">{save}</button></form><p class=\"fine\">{google_testing}</p>",
                esc(origin),
                csrf(app, &holder(caller), PATH),
                google_step1 = t!("hub.google_step1"),
                google_step1b = t!("hub.google_step1b"),
                google_step2 = t!("hub.google_step2"),
                google_step3 = t!("hub.google_step3"),
                client_secret = t!("hub.client_secret"),
                client_id = t!("hub.client_id"),
                save = t!("hub.save"),
                google_testing = t!("hub.google_testing")
            );
            match id {
                None => steps,
                Some(_) => format!(
                    "<details><summary>{google_enter_again}</summary><p>{google_other_client}</p>{steps}</details>",
                    google_enter_again = t!("hub.google_enter_again"),
                    google_other_client = t!("hub.google_other_client")
                ),
            }
        }
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{name}</h1>{state}{how}</article>",
        note(message),
        name = "Google"
    );
    Ok(wide(
        200,
        "Google",
        (access::PATH, t!("tools.back_to_access")),
        &main,
    ))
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
                let why = t!("hub.google_bad_client");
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
            t!("hub.google_mail_what")
        }
        Purpose::Files => {
            t!("hub.google_files_what")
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
            t!("hub.google_as", email = cut(email, 120)),
            press("", "disconnect", t!("hub.google_out"))
        ),
        (_, None, true) => format!(
            "<p>{google_unknown}</p><a class=\"p\" href=\"{PATH}\">{set_up_google}</a>",
            google_unknown = t!("hub.google_unknown"),
            set_up_google = t!("hub.set_up_google")
        ),
        (_, None, false) => format!(
            "<p><span>{google_ask_admin}</span> {}{PATH}</p>",
            esc(&app.core.public_origin),
            google_ask_admin = t!("hub.google_ask_admin")
        ),
        (Some(_), ..) => format!(
            "<p>{google_ended}</p>{}",
            press(first, "connect", t!("hub.again")),
            google_ended = t!("hub.google_ended")
        ),
        (None, ..) => format!(
            "<p>{what}</p>{}",
            press(first, "connect", t!("hub.google_in"))
        ),
    };
    let title = match purpose {
        Purpose::Mail => t!("hub.your_gmail"),
        Purpose::Files => t!("hub.your_drive"),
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
        (purpose.page(), t!("hub.back_before")),
        &main,
    ))
}
fn words(trouble: &Trouble) -> &'static str {
    tracing::warn!(trouble = trouble.kind(), "nobody was signed in to Google");
    match trouble {
        Trouble::SignIn => {
            t!("hub.google_refused")
        }
        Trouble::Rejected(_) => {
            t!("hub.google_client_wrong")
        }
        _ => t!("hub.google_away"),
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
            Err(ErrorCode::Expired) => Ok(notice(410, t!("hub.over"), t!("hub.google_over_text"))),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
