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
const INTRO: &str = "<h1>Sign in to go on</h1><p>Google is connected from the browser only.</p>";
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
            "<p>Google is set up. Everybody signs in for themselves, for each thing on its own.</p><p class=\"fine\">Client ID: {}</p>",
            esc(id)
        ),
        None => "<p>Google wants to know every Zack by name. This is done once, and then everybody can sign in with their own account.</p>".into(),
    };
    let how = match caller.admin {
        false if id.is_some() => String::new(),
        false => "<p>An owner or admin does this.</p>".into(),
        true => {
            let steps = format!(
                "<ol><li><a href=\"{CONSOLE}\" target=\"_blank\" rel=\"noreferrer\">Open Google's page</a> and create a client of the type <b>Web application</b>.</li><li>As the authorized redirect URI, enter this address:<input class=\"t\" readonly value=\"{}{CALLBACK}\" aria-label=\"Redirect URI\"></li><li>Copy the client ID and the secret here.</li></ol><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><label class=\"f\">Client ID<input class=\"t\" name=\"name\" autocomplete=\"off\" spellcheck=\"false\" placeholder=\"….apps.googleusercontent.com\" required></label><label class=\"f\">Client secret<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\" required></label><button class=\"p\" name=\"action\" value=\"set\">Save</button></form><p class=\"fine\">With Google Workspace, choose the audience Internal, so everybody in the company can sign in. While Google shows the entry as Testing, every sign-in ends after 7 days.</p>",
                esc(origin),
                csrf(app, &holder(caller), PATH)
            );
            match id {
                None => steps,
                Some(_) => format!(
                    "<details><summary>Enter it again…</summary><p>Another client ID signs everybody out of Google here.</p>{steps}</details>"
                ),
            }
        }
    };
    let main = format!(
        "<article class=\"card\">{}<h1>Google</h1>{state}{how}</article>",
        note(message)
    );
    Ok(wide(200, "Google", (access::PATH, "access"), &main))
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
                let why = "That is not a client ID and its secret. The ID ends with .apps.googleusercontent.com.";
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
            "Zack can then read your mail for your own agents. It cannot send, change or delete anything, and nobody else's agents get to it."
        }
        Purpose::Files => {
            "Zack can then read your files in Google Drive. It cannot change or delete anything there."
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
            "<p>You are signed in as {}. Only you see this.</p>{}",
            cut(email, 120),
            press("", "disconnect", "Sign out of Google")
        ),
        (_, None, true) => format!(
            "<p>Google does not know this Zack yet. That is set up once for everybody.</p><a class=\"p\" href=\"{PATH}\">Set up Google</a>"
        ),
        (_, None, false) => format!(
            "<p>Google does not know this Zack yet. Send an owner or admin here: {}{PATH}</p>",
            esc(&app.core.public_origin)
        ),
        (Some(_), ..) => format!(
            "<p>Google ended your sign-in.</p>{}",
            press(first, "connect", "Sign in again")
        ),
        (None, ..) => format!(
            "<p>{what}</p>{}",
            press(first, "connect", "Sign in with Google")
        ),
    };
    let title = match purpose {
        Purpose::Mail => "Your Gmail",
        Purpose::Files => "Your Google Drive",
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
        (purpose.page(), "where you were"),
        &main,
    ))
}
fn words(trouble: &Trouble) -> &'static str {
    tracing::warn!(trouble = trouble.kind(), "nobody was signed in to Google");
    match trouble {
        Trouble::SignIn => {
            "Google did not allow it, or a box there was left empty. Nothing was connected."
        }
        Trouble::Rejected(_) => {
            "Google does not take the client ID and secret of this Zack. An owner or admin enters them again under Google."
        }
        _ => "Google cannot be reached right now. Try again in a moment.",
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
            Err(ErrorCode::Expired) => Ok(notice(
                410,
                "This sign-in is over",
                "It works once, for 10 minutes, in the browser that began it. Start again where you came from.",
            )),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
