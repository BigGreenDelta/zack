//! Services that agents may use. An owner or admin signs in here once and says for whom. Only the
//! browser session of a person gets here, since the sign-in of the app lies in a file that every
//! agent on that computer can read.
use super::*;
use crate::hub::{
    self, KNOWN, Known, Trouble,
    account::{self, CALLBACK},
    setup::{self, Change, Shown, Somebody},
};
use axum::extract::Query;
use zack_core::rights::{Given, end_pass, passes};
use zack_proto::{Level, PassKind, PassTo, Role};

const PATH: &str = "/tools";
const INTRO: &str = "<h1>Sign in to see the tools</h1><p>Services like Railway are connected from the browser only.</p>";

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(list).post(list_post))
        .route(CALLBACK, routing::get(back))
        .route("/tools/{slug}", routing::get(one).post(one_post))
        .route(
            account::CLIENT,
            routing::get(async |State(app): AppRef| {
                axum::Json(account::document(&app.core.public_origin))
            }),
        )
}
fn sign_in(path: &str) -> SignIn<'_> {
    SignIn {
        path,
        intro: INTRO,
        front: false,
        kept: String::new(),
    }
}
fn path(known: &Known) -> String {
    format!("{PATH}/{}", known.slug)
}
fn wide(status: u16, title: &str, back: (&str, &str), main: &str) -> Response {
    let main = format!(
        "<div class=\"bar\"><p><a href=\"{}\">← Back to {}</a></p></div>{main}",
        back.0, back.1
    );
    layout(status, title, " class=\"wide\"", &main)
}

// The list

async fn list_page(app: &App, caller: &Caller) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let mine = passes(&mut tx, p.workspace, p.actor, PassKind::Service).await?;
    let servers = hub::servers(&mut tx, p.workspace).await?;
    drop(tx);
    let mut rows = String::new();
    for known in &KNOWN {
        let server = servers.iter().find(|server| server.slug == known.slug);
        let connected = server.is_some_and(|server| server.listed_at.is_some());
        let level = mine
            .iter()
            .filter(|pass| server.is_some_and(|server| server.id == pass.object))
            .map(|pass| pass.level)
            .max();
        // Whoever cannot connect it learns only of what they may use or ask for.
        if !caller.admin && (!connected || level.is_none()) {
            continue;
        }
        let chip = match (connected, level) {
            (false, _) => "Connect",
            (true, None) => "Not open to you",
            (true, Some(Level::Ask)) => "You may ask",
            (true, Some(_)) => "Open to you",
        };
        let _ = write!(
            rows,
            "<li><a href=\"{}\"><span><b>{}</b><small>{}</small></span><span class=\"chip\">{chip}</span></a></li>",
            path(known),
            known.name,
            known.about
        );
    }
    let what = match (rows.is_empty(), caller.admin) {
        (true, _) => "Nothing is open to you yet. Ask an owner or admin to connect a service.",
        (_, true) => "Sign in once, and agents can use a service without ever seeing the sign-in.",
        (_, false) => "Your agents can use these services without ever seeing a sign-in.",
    };
    let main = format!(
        "<section class=\"card\"><h1>Tools</h1><p>{what}</p><ul class=\"rows\">{rows}</ul><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">{}</form></section>",
        csrf(app, &holder(caller), PATH),
        signed_in_as(caller)
    );
    Ok(wide(200, "Tools", ("/", "home"), &main))
}
async fn list(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(PATH).show(&app, &parts, 200, None)),
            Some(caller) => list_page(&app, &caller).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn list_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) || form.action != "signout" {
            return Err(ErrorCode::Forbidden);
        }
        Ok(sign_out(&app, &caller, PATH).await)
    };
    run.await.unwrap_or_else(failed)
}

// One service

/// What a person reads before they press. It is kept with what they gave.
fn says(name: &str, who: &str, level: Level) -> String {
    match level {
        Level::Ask => format!("{who} may ask for {name}."),
        _ => format!("{who} may look at everything in {name}, and change nothing."),
    }
}
fn receiver(team: &[Somebody], me: Id, to: &PassTo) -> String {
    let named = |id: &Id| team.iter().find(|one| one.id == *id);
    match to {
        PassTo::Everyone => "Everyone here".into(),
        PassTo::Role(Role::Owner) => "Owners".into(),
        PassTo::Role(Role::Admin) => "Admins".into(),
        PassTo::Role(Role::Member) => "Members".into(),
        PassTo::Person(id) if *id == me => "You and your agents".into(),
        PassTo::Person(id) => named(id).map_or("Somebody".into(), |one| {
            format!("{} and their agents", short(&one.name, 60))
        }),
        PassTo::Agent(id) => named(id).map_or("An agent".into(), |one| match &one.of {
            Some(of) => format!("{}, agent of {}", short(&one.name, 60), short(of, 60)),
            None => short(&one.name, 60),
        }),
    }
}
/// How a form names a receiver.
fn chosen(text: &str) -> Option<PassTo> {
    Some(match text.split_once(':') {
        None if text == "everyone" => PassTo::Everyone,
        None if text == "owners" => PassTo::Role(Role::Owner),
        None if text == "admins" => PassTo::Role(Role::Admin),
        None if text == "members" => PassTo::Role(Role::Member),
        Some(("person", id)) => PassTo::Person(id.parse().ok()?),
        Some(("agent", id)) => PassTo::Agent(id.parse().ok()?),
        _ => return None,
    })
}
/// The room for tools and for people, in bytes.
const TOOLS: usize = 16_000;
const PEOPLE: usize = 9_000;

fn connect_page(app: &App, caller: &Caller, known: &Known, message: Option<&str>) -> Response {
    let Known { name, about, .. } = known;
    let how = match known.scopes {
        Some(_) => format!(
            "You sign in at {name} and press Allow there. The sign-in stays on this server, sealed. No agent sees it."
        ),
        None => format!("{name} needs no sign-in."),
    };
    let body = match caller.admin {
        true => format!(
            "<p>{how}</p><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button class=\"p\" name=\"action\" value=\"connect\">Connect {name}</button></form>",
            csrf(app, &holder(caller), &path(known))
        ),
        false => "<p>Nobody connected it yet, or it is not open to you. Ask an owner or admin.</p>"
            .into(),
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{name}</h1><p>{about}</p>{body}</article>",
        note(message)
    );
    wide(200, name, (PATH, "tools"), &main)
}
fn service_page(
    app: &App,
    caller: &Caller,
    known: &Known,
    shown: &Shown,
    message: Option<&str>,
) -> Response {
    let me = caller.principal.actor;
    let name = known.name;
    let token = csrf(app, &holder(caller), &path(known));
    let form = |inner: &str| {
        format!(
            "<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{inner}</form>"
        )
    };
    let open = |pass: &&Given| pass.level > Level::Ask;
    let mut main = format!(
        "<section class=\"card\">{}<h1>{name}</h1><p>{}</p>",
        note(message),
        known.about
    );
    if shown.signed_out {
        let _ = write!(
            main,
            "<p>{name} ended the sign-in. Its tools wait until somebody signs in again.</p>"
        );
        if caller.admin {
            main += &form(
                "<button class=\"p\" name=\"action\" value=\"connect\">Sign in again</button>",
            );
        }
    }
    // The one question after connecting. Until it is answered, nobody can use anything.
    if caller.admin && !shown.given.iter().any(|pass| open(&pass)) {
        let _ = write!(
            main,
            "<h2>Who may use {name}?</h2><p>Agents can look at everything there, and change nothing.</p>{}",
            form(
                "<button class=\"p\" name=\"action\" value=\"me\">Only me and my agents</button><button name=\"action\" value=\"everyone\">Everyone here</button>"
            )
        );
    }
    main += "</section>";
    let mut rows = Bounded::new(PEOPLE);
    for pass in &shown.given {
        let theirs = matches!(pass.to, PassTo::Person(id) if id == me);
        if !caller.admin && !theirs && pass.to != PassTo::Everyone {
            continue;
        }
        let level = match pass.level {
            Level::Ask => "May ask",
            Level::Look => "May look",
            Level::Work => "May change things",
        };
        let end = match caller.admin || theirs {
            true => form(&format!(
                "<input type=\"hidden\" name=\"value\" value=\"{}\"><button name=\"action\" value=\"end\">End</button>",
                pass.id
            )),
            false => String::new(),
        };
        let row = format!(
            "<li><div><span><b>{}</b><small>{level}</small></span>{end}</div></li>",
            esc(&receiver(&shown.team, me, &pass.to))
        );
        if !rows.push(&row) {
            break;
        }
    }
    if !rows.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Access</h2><ul class=\"rows\">{}</ul>",
            rows.html
        );
        if caller.admin {
            let mut people = Bounded::new(PEOPLE);
            for one in shown.team.iter().filter(|one| one.id != me) {
                let kind = if one.human { "person" } else { "agent" };
                let to = match one.human {
                    true => PassTo::Person(one.id),
                    false => PassTo::Agent(one.id),
                };
                let option = format!(
                    "<option value=\"{kind}:{}\">{}</option>",
                    one.id,
                    esc(&receiver(&shown.team, me, &to))
                );
                if !people.push(&option) {
                    break;
                }
            }
            let give = format!(
                "<label class=\"f\">Give access to<select class=\"t\" name=\"role\"><option value=\"person:{me}\">You and your agents</option><option value=\"everyone\">Everyone here</option><option value=\"owners\">Owners</option><option value=\"admins\">Admins</option><option value=\"members\">Members</option>{}</select></label><button name=\"action\" value=\"give\">May look</button><button class=\"q\" name=\"action\" value=\"ask\">May only ask for it</button>",
                people.html
            );
            let _ = write!(
                main,
                "<details><summary>Give access…</summary>{}</details>",
                form(&give)
            );
        }
        main += "</section>";
    }
    let sees = caller.admin || shown.given.iter().any(|pass| open(&pass));
    if sees {
        main += &tools_card(caller, shown, &form);
    }
    if caller.admin {
        let _ = write!(
            main,
            "<section class=\"card\"><details><summary>Disconnect…</summary><p>Nobody can use {name} here any more, and the sign-in is deleted.{}</p>{}</details></section>",
            match known.scopes {
                Some(_) =>
                    format!(" To take it back there too, remove Zack in the settings of {name}."),
                None => String::new(),
            },
            form(&format!(
                "<button class=\"p\" name=\"action\" value=\"disconnect\">Disconnect {name}</button>"
            ))
        );
    }
    wide(200, name, (PATH, "tools"), &main)
}
fn tools_card(caller: &Caller, shown: &Shown, form: &dyn Fn(&str) -> String) -> String {
    let mut out = String::from("<section class=\"card\"><h2>Tools</h2>");
    let of = |state: &str| {
        let state = state.to_owned();
        let fits = move |tool: &&setup::Listed| tool.read_only && tool.state == state;
        shown.tools.iter().filter(fits)
    };
    let mut room = Bounded::new(TOOLS);
    // Whatever needs a decision comes first and is not folded away.
    for (state, title, button) in [
        (
            "waits",
            "Changed. Look at them before anybody uses them",
            "Switch on",
        ),
        (
            "off",
            "Switched off, because their names speak of secrets, or by a person",
            "Switch on",
        ),
        ("on", "Switched on", "Switch off"),
    ] {
        let count = of(state).count();
        if count == 0 {
            continue;
        }
        let fold = if state == "waits" { " open" } else { "" };
        let mut rows =
            format!("<details{fold}><summary>{title}: {count}</summary><ul class=\"rows\">");
        for tool in of(state) {
            let press = match caller.admin {
                true => form(&format!(
                    "<input type=\"hidden\" name=\"name\" value=\"{}\"><button name=\"action\" value=\"{}\">{button}</button>",
                    esc(&tool.name),
                    if state == "on" { "off" } else { "on" }
                )),
                false => String::new(),
            };
            let row = format!(
                "<li><div><span><b>{}</b><small>{}</small></span>{press}</div></li>",
                esc(&tool.name),
                cut(&tool.about, 160)
            );
            if !room.push(&row) {
                rows += "<li><div><small>There are more.</small></div></li>";
                break;
            }
            rows += &row;
        }
        out += &rows;
        out += "</ul></details>";
    }
    let changing = shown.tools.iter().filter(|tool| !tool.read_only).count();
    if changing > 0 {
        let _ = write!(
            out,
            "<p class=\"fine\">{changing} more can change something. Nobody can use them through Zack.</p>"
        );
    }
    out + "</section>"
}
/// Whichever page this person gets of this service.
async fn shown(
    app: &App,
    caller: &Caller,
    known: &Known,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let found = setup::show(app, caller, known.slug).await?;
    let p = caller.principal;
    if let Some(found) = found.filter(|found| found.server.listed_at.is_some()) {
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let mine = passes(&mut tx, p.workspace, p.actor, PassKind::Service).await?;
        if caller.admin || mine.iter().any(|pass| pass.object == found.server.id) {
            return Ok(service_page(app, caller, known, &found, message));
        }
    }
    Ok(connect_page(app, caller, known, message))
}
async fn one(State(app): AppRef, Path(slug): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let known = hub::known(&slug).ok_or(ErrorCode::NotFound)?;
        match person(&app, &parts).await? {
            None => Ok(sign_in(&path(known)).show(&app, &parts, 200, None)),
            Some(caller) => shown(&app, &caller, known, None).await,
        }
    };
    run.await.unwrap_or_else(failed)
}

fn words(known: &Known, trouble: &Trouble) -> String {
    let name = known.name;
    tracing::warn!(
        service = known.slug,
        trouble = trouble.kind(),
        "a service was not connected"
    );
    match trouble {
        Trouble::SignIn | Trouble::Rejected(_) => {
            format!("{name} did not allow it. Nothing was connected.")
        }
        Trouble::Barred => {
            format!("{name} leads to an address that is not public. Nothing was connected.")
        }
        _ => format!("{name} cannot be reached right now. Try again in a moment."),
    }
}
/// Connects a service, with the sign-in if it needs one, and reads its tools.
async fn connect(
    app: &Arc<App>,
    caller: &Caller,
    known: &Known,
    allowed: Option<account::Allowed>,
) -> Result<Response, ErrorCode> {
    let change = Change::begin(app, caller).await?;
    let server = change.connect(app, caller, known, allowed.as_ref()).await?;
    match hub::list(app, caller.principal.workspace, &server).await {
        // Reloading the page that follows sends nothing again.
        Ok(()) => Ok(redirect(&path(known))),
        Err(Trouble::Code(code)) => Err(code),
        Err(trouble) => shown(app, caller, known, Some(&words(known, &trouble))).await,
    }
}
/// The way to another site. A form may not lead there itself, so the page does.
fn onward(known: &Known, address: &str) -> Response {
    let (name, address) = (known.name, esc(address));
    let head = format!("<meta http-equiv=\"refresh\" content=\"0;url={address}\">");
    let body = format!(
        "<article class=\"card\"><h1>On to {name}</h1><p>Press Allow there. You come back here on your own.</p><a class=\"p\" href=\"{address}\">Continue to {name}</a></article>"
    );
    document(200, name, "", &head, &body)
}
async fn one_post(State(app): AppRef, Path(slug): Path<String>, request: Request) -> Response {
    let run = async {
        let known = hub::known(&slug).ok_or(ErrorCode::NotFound)?;
        let path = path(known);
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&path).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let value = || form.value.as_ref().map_or("", |value| value.expose());
        if form.action == "end" {
            // Whoever has it may end it as well.
            let id = value().parse().map_err(|_| ErrorCode::InvalidInput)?;
            let p = caller.principal;
            let mut tx = app.scoped(p.workspace, p.actor).await?;
            end_pass(&mut tx, p.workspace, p.actor, id).await?;
            tx.commit().await.map_err(db)?;
            return Ok(redirect(&path));
        }
        let change = Change::begin(&app, &caller).await?;
        if form.action == "connect" {
            drop(change);
            if known.scopes.is_none() {
                return connect(&app, &caller, known, None).await;
            }
            return match account::begin(&app, &caller, known).await {
                Ok(address) => Ok(onward(known, &address)),
                Err(Trouble::Code(code)) => Err(code),
                Err(trouble) => shown(&app, &caller, known, Some(&words(known, &trouble))).await,
            };
        }
        let found = setup::show(&app, &caller, known.slug).await?;
        let found = found.ok_or(ErrorCode::NotFound)?;
        let (server, me) = (found.server.id, caller.principal.actor);
        let connected = found.server.listed_at.is_some();
        let to = match form.action.as_str() {
            "me" => Some(PassTo::Person(me)),
            "everyone" => Some(PassTo::Everyone),
            "give" | "ask" => Some(chosen(&form.role).ok_or(ErrorCode::InvalidInput)?),
            _ => None,
        };
        match (to, form.action.as_str()) {
            (Some(to), action) if connected => {
                let level = if action == "ask" {
                    Level::Ask
                } else {
                    Level::Look
                };
                let who = receiver(&found.team, me, &to);
                let decision = says(known.name, &who, level);
                change.give(&app, server, to, level, &decision).await?;
            }
            (_, "on" | "off") => {
                let on = form.action == "on";
                change.switch(&app, server, &form.name, on).await?;
            }
            (_, "disconnect") => {
                change.disconnect(&app, server).await?;
                return Ok(redirect(PATH));
            }
            _ => return Err(ErrorCode::InvalidInput),
        }
        Ok(redirect(&path))
    };
    run.await.unwrap_or_else(failed)
}

/// What a service adds to the address when it sends the browser back.
#[derive(Deserialize)]
struct Back {
    state: Option<String>,
    code: Option<String>,
    iss: Option<String>,
}
async fn back(State(app): AppRef, Query(back): Query<Back>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(PATH));
        };
        let state = back.state.as_deref().unwrap_or_default();
        let (code, issuer) = (back.code.as_deref(), back.iss.as_deref());
        match account::finish(&app, &caller, state, code, issuer).await {
            Ok(Ok(allowed)) => {
                let known = allowed.known;
                connect(&app, &caller, known, Some(allowed)).await
            }
            Ok(Err((known, trouble))) => {
                shown(&app, &caller, known, Some(&words(known, &trouble))).await
            }
            Err(ErrorCode::Expired) => Ok(notice(
                410,
                "This sign-in is over",
                "It works once, for 10 minutes, in the browser that began it. Start again at Tools.",
            )),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
