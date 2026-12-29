//! Services that agents may use. An owner or admin signs in here once and says for whom. Only the
//! browser session of a person gets here, since the sign-in of the app lies in a file that every
//! agent on that computer can read.
use super::*;
use crate::hub::{
    self, KNOWN, Known, SignsIn, Trouble,
    account::{self, Allowed, CALLBACK},
    setup::{self, Change, Mine, Shown, Somebody},
};
use axum::extract::Query;
use zack_core::{
    rights::{Given, end_pass, passes, says},
    services::{whose, words as spelled},
};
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
/// The same from an address that anybody wrote. Whether it is there is said after the sign-in.
fn at(slug: &str) -> Result<String, ErrorCode> {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    match (1..=40).contains(&slug.len()) && slug.bytes().all(plain) {
        true => Ok(format!("{PATH}/{slug}")),
        false => Err(ErrorCode::NotFound),
    }
}
pub(super) fn wide(status: u16, title: &str, back: (&str, &str), main: &str) -> Response {
    let main = format!(
        "<div class=\"bar\"><p><a href=\"{}\">← Back to {}</a></p></div>{main}",
        back.0, back.1
    );
    layout(status, title, " class=\"wide\"", &main)
}

// The list

async fn list_page(
    app: &App,
    caller: &Caller,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let mine = passes(&mut tx, p.workspace, p.actor, PassKind::Service).await?;
    let servers = hub::servers(&mut tx, p.workspace).await?;
    drop(tx);
    let mut rows = String::new();
    let own = servers
        .iter()
        .filter(|one| one.own && one.listed_at.is_some());
    let own: Vec<Known> = own.map(hub::Server::known).collect();
    for known in KNOWN.iter().chain(&own) {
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
            "<li><a href=\"{}\"><span><b>{}{}</b><small>{}</small></span><span class=\"chip\">{chip}</span></a></li>",
            path(known),
            mark::service(&known.name),
            esc(&known.name),
            esc(&known.about)
        );
    }
    let what = match (rows.is_empty(), caller.admin) {
        (true, _) => "Nothing is open to you yet. Ask an owner or admin to connect a service.",
        (_, true) => "Sign in once, and agents can use a service without ever seeing the sign-in.",
        (_, false) => "Your agents can use these services without ever seeing a sign-in.",
    };
    let csrf = csrf(app, &holder(caller), PATH);
    let more = match caller.admin {
        true => format!(
            "<details{}><summary>Another service…</summary><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><p>Any service that speaks MCP. Zack does not know it, so only enter an address you trust.</p><label class=\"f\">Name<input class=\"t\" name=\"name\" maxlength=\"40\" autocomplete=\"off\" required></label><label class=\"f\">Address<input class=\"t\" name=\"endpoint\" type=\"url\" placeholder=\"https://mcp.example.com\" autocomplete=\"off\" required></label><label class=\"f\">Key, only if you were given one<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\"></label><button class=\"p\" name=\"action\" value=\"add\">Connect</button></form></details>",
            if message.is_some() { " open" } else { "" }
        ),
        false => String::new(),
    };
    let main = format!(
        "<section class=\"card\">{}<h1>Tools</h1><p>{what}</p><ul class=\"rows\">{rows}</ul>{more}<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">{}</form></section>",
        note(message),
        signed_in_as(caller)
    );
    Ok(wide(200, "Tools", ("/", "home"), &main))
}
async fn list(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(PATH).show(&app, &parts, 200, None)),
            Some(caller) => list_page(&app, &caller, None).await,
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
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        match form.action.as_str() {
            "signout" => Ok(sign_out(&app, &caller, PATH).await),
            "add" => add(&app, &caller, &form).await,
            _ => Err(ErrorCode::Forbidden),
        }
    };
    run.await.unwrap_or_else(failed)
}
/// A service that Zack does not know, from its name and address. Nothing is kept until it answered or a
/// person goes on to its sign-in.
fn own(name: &str, address: &str) -> Result<Known, &'static str> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain = |c: char| c.is_alphanumeric() || " .-_".contains(c);
    let slug = spelled(&name).join("-");
    let ascii = slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !name.chars().all(plain)
        || !ascii
        || !(1..=40).contains(&slug.len())
        || !slug.starts_with(|c: char| c.is_ascii_lowercase())
        // The address of the page that ends a sign-in.
        || slug == "callback"
    {
        return Err(
            "The name starts with a letter and has only letters from a to z, numbers and spaces.",
        );
    }
    let url = reqwest::Url::parse(address.trim()).ok();
    let url =
        url.filter(|url| account::plain(url) && url.query().is_none() && url.fragment().is_none());
    let Some(url) = url.map(String::from).filter(|url| url.len() <= 2000) else {
        return Err(
            "The address starts with https:// and a name, and has no port and no question mark. A key goes into its own field.",
        );
    };
    Ok(Known {
        slug: slug.into(),
        name: name.into(),
        about: "".into(),
        url: url.into(),
        signs_in: SignsIn::Nobody,
        own: true,
    })
}
async fn add(app: &Arc<App>, caller: &Caller, form: &Form) -> Result<Response, ErrorCode> {
    let change = Change::begin(app, caller).await?;
    let mut known = match own(&form.name, &form.endpoint) {
        Ok(known) => known,
        Err(why) => return list_page(app, caller, Some(why)).await,
    };
    if !change.free(app, &known.slug).await? {
        let why = "There is already a service with this name. Choose another name, or disconnect that one first.";
        return list_page(app, caller, Some(why)).await;
    }
    let key = form
        .value
        .as_ref()
        .filter(|key| !key.expose().trim().is_empty());
    if let Some(key) = key {
        known.signs_in = SignsIn::Key;
        let Ok(allowed) = Allowed::key(&known, key) else {
            return list_page(app, caller, Some("That is not a key.")).await;
        };
        return connect(app, caller, &known, Some(allowed)).await;
    }
    let change = Change::begin(app, caller).await?;
    let server = change.connect(app, caller, &known, None).await?;
    match hub::list(app, caller.principal.workspace, &server).await {
        Ok(()) => Ok(redirect(&path(&known))),
        // It wants to know who asks, and says itself where that is decided.
        Err(Trouble::SignIn) => {
            known.signs_in = SignsIn::Shared(&[]);
            let change = Change::begin(app, caller).await?;
            change.connect(app, caller, &known, None).await?;
            go(app, caller, &known).await
        }
        Err(Trouble::Code(code)) => Err(code),
        Err(trouble) => list_page(app, caller, Some(&words(&known, &trouble))).await,
    }
}

// One service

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

fn connect_page(
    app: &App,
    caller: &Caller,
    known: &Known,
    mine: Option<&Mine>,
    message: Option<&str>,
) -> Response {
    let (name, about) = (esc(&known.name), esc(&known.about));
    let how = match known.signs_in {
        SignsIn::Shared(_) => format!(
            "You sign in at {name} and press Allow there. The sign-in stays on this server, sealed. No agent sees it."
        ),
        SignsIn::Key => "The key stays on this server, sealed. No agent sees it.".into(),
        SignsIn::Each(_) => format!(
            "Everybody signs in to their own {name}, and an agent reads only what its own person can read. It changes nothing there."
        ),
        SignsIn::Nobody => format!("{name} needs no sign-in."),
    };
    let body = match caller.admin {
        true if mine.is_some_and(|mine| mine.client.is_none()) => format!(
            "<p>{how}</p><p>Google has to know this Zack first. That is done once.</p><a class=\"p\" href=\"/google\">Set up Google</a>"
        ),
        true => format!(
            "<p>{how}</p><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">{}<button class=\"p\" name=\"action\" value=\"connect\">Connect {name}</button></form>",
            csrf(app, &holder(caller), &path(known)),
            key_field(known)
        ),
        false => "<p>Nobody connected it yet, or it is not open to you. Ask an owner or admin.</p>"
            .into(),
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{}{name}</h1><p>{about}</p>{body}</article>",
        note(message),
        mark::service(&known.name)
    );
    wide(200, &known.name, (PATH, "tools"), &main)
}
fn key_field(known: &Known) -> &'static str {
    match known.signs_in {
        SignsIn::Key => {
            "<label class=\"f\">Key<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\" required></label>"
        }
        _ => "",
    }
}
fn service_page(
    app: &App,
    caller: &Caller,
    known: &Known,
    shown: &Shown,
    mine: Option<&Mine>,
    message: Option<&str>,
) -> Response {
    let me = caller.principal.actor;
    let name = esc(&known.name);
    let each = matches!(known.signs_in, SignsIn::Each(_));
    let token = csrf(app, &holder(caller), &path(known));
    let form = |inner: &str| {
        format!(
            "<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{inner}</form>"
        )
    };
    let open = |pass: &&Given| pass.level > Level::Ask;
    let mut main = format!(
        "<section class=\"card\">{}<h1>{}{name}</h1><p>{}</p>",
        note(message),
        mark::service(&known.name),
        esc(&known.about)
    );
    if shown.signed_out {
        let _ = write!(
            main,
            "<p>{name} ended the sign-in. Its tools wait until somebody signs in again.</p>"
        );
        if caller.admin {
            main += &form(&format!(
                "{}<button class=\"p\" name=\"action\" value=\"connect\">Sign in again</button>",
                key_field(known)
            ));
        }
    }
    // The one question after connecting. Until it is answered, nobody can use anything.
    if caller.admin && !shown.given.iter().any(|pass| open(&pass)) {
        let _ = write!(
            main,
            "<h2>Who may use {name}?</h2><p>{}</p>{}",
            match each {
                true => "Each agent reads only what its own person can read, and changes nothing.",
                false => "Agents can look at everything there, and change nothing.",
            },
            form(
                "<button class=\"p\" name=\"action\" value=\"me\">Only me and my agents</button><button name=\"action\" value=\"everyone\">Everyone here</button>"
            )
        );
    }
    main += "</section>";
    if let (SignsIn::Each(purpose), Some(mine)) = (known.signs_in, mine) {
        let client = mine.client.as_deref();
        main += &google::card(app, caller, purpose, client, mine.signed_in.as_ref(), None);
    }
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
                "<label class=\"f\">Give access to<select class=\"t\" name=\"role\"><option value=\"person:{me}\">You and your agents</option><option value=\"everyone\">Everyone here</option><option value=\"owners\">Owners</option><option value=\"admins\">Admins</option><option value=\"members\">Members</option>{}</select></label><button name=\"action\" value=\"give\">May look</button>{}<button class=\"q\" name=\"action\" value=\"ask\">May only ask for it</button>",
                people.html,
                match each {
                    true => "",
                    false =>
                        "<button name=\"action\" value=\"work\">May change things</button><p class=\"fine\">Whatever could delete something asks a person first, each time.</p>",
                }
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
            "<section class=\"card\"><details><summary>Disconnect…</summary><p>Nobody can use {name} here any more, and {}</p>{}</details></section>",
            match known.signs_in {
                SignsIn::Shared(_) => format!(
                    "the sign-in is deleted. To take it back there too, remove Zack in the settings of {name}."
                ),
                SignsIn::Key => format!("the key is deleted. End it at {name} as well."),
                SignsIn::Each(_) => "everybody's sign-in for it is deleted.".into(),
                SignsIn::Nobody => "the access of everybody ends.".into(),
            },
            form(&format!(
                "<button class=\"p\" name=\"action\" value=\"disconnect\">Disconnect {name}</button>"
            ))
        );
    }
    wide(200, &known.name, (PATH, "tools"), &main)
}
fn tools_card(caller: &Caller, shown: &Shown, form: &dyn Fn(&str) -> String) -> String {
    let mut out = String::from("<section class=\"card\"><h2>Tools</h2>");
    let of = |state: &str| {
        let state = state.to_owned();
        let fits = move |tool: &&setup::Listed| tool.state == state;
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
            let kind = match (tool.read_only, tool.destructive) {
                (true, _) => "",
                (_, false) => "Changes things. ",
                _ => "Asks first. ",
            };
            let row = format!(
                "<li><div><span><b>{}</b><small>{kind}{}</small></span>{press}</div></li>",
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
    out + "</section>"
}
/// The service behind an address. One that somebody added here is only there for those who may use it.
async fn named(app: &App, caller: &Caller, slug: &str) -> Result<Known, ErrorCode> {
    if let Some(known) = hub::known(slug) {
        return Ok(known.clone());
    }
    let found = setup::show(app, caller, slug).await?;
    let found = found.ok_or(ErrorCode::NotFound)?;
    match caller.admin || has(app, caller, found.server.id).await? {
        true => Ok(found.server.known()),
        false => Err(ErrorCode::NotFound),
    }
}
async fn has(app: &App, caller: &Caller, server: Id) -> Result<bool, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let mine = passes(&mut tx, p.workspace, p.actor, PassKind::Service).await?;
    Ok(mine.iter().any(|pass| pass.object == server))
}
/// Whichever page this person gets of this service.
async fn shown(
    app: &App,
    caller: &Caller,
    known: &Known,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let mine = match known.signs_in {
        SignsIn::Each(purpose) => Some(setup::mine(app, caller, purpose).await?),
        _ => None,
    };
    let mine = mine.as_ref();
    let found = setup::show(app, caller, &known.slug).await?;
    if let Some(found) = found.filter(|found| found.server.listed_at.is_some())
        && (caller.admin || has(app, caller, found.server.id).await?)
    {
        return Ok(service_page(app, caller, known, &found, mine, message));
    }
    Ok(connect_page(app, caller, known, mine, message))
}
async fn one(State(app): AppRef, Path(slug): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(&at(&slug)?).show(&app, &parts, 200, None)),
            Some(caller) => {
                let known = named(&app, &caller, &slug).await?;
                shown(&app, &caller, &known, None).await
            }
        }
    };
    run.await.unwrap_or_else(failed)
}

fn words(known: &Known, trouble: &Trouble) -> String {
    let name = &known.name;
    tracing::warn!(
        service = &*known.slug,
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
/// Begins the sign-in at a service.
async fn go(app: &App, caller: &Caller, known: &Known) -> Result<Response, ErrorCode> {
    match account::begin(app, caller, known).await {
        Ok(address) => Ok(onward(&known.name, &address)),
        Err(Trouble::Code(code)) => Err(code),
        Err(trouble) => shown(app, caller, known, Some(&words(known, &trouble))).await,
    }
}
/// The way to another site. A form may not lead there itself, so the page does.
pub(super) fn onward(name: &str, address: &str) -> Response {
    let (name, address) = (esc(name), esc(address));
    let head = format!("<meta http-equiv=\"refresh\" content=\"0;url={address}\">");
    let body = format!(
        "<article class=\"card\"><h1>On to {name}</h1><p>Press Allow there. You come back here on your own.</p><a class=\"p\" href=\"{address}\">Continue to {name}</a></article>"
    );
    document(200, "On to a sign-in", "", &head, &body)
}
async fn one_post(State(app): AppRef, Path(slug): Path<String>, request: Request) -> Response {
    let run = async {
        let path = at(&slug)?;
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&path).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let known = named(&app, &caller, &slug).await?;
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
            return match (known.signs_in, &form.value) {
                (SignsIn::Shared(_), _) => go(&app, &caller, &known).await,
                (SignsIn::Key, Some(key)) => {
                    let allowed = Allowed::key(&known, key)?;
                    connect(&app, &caller, &known, Some(allowed)).await
                }
                (SignsIn::Key, None) => Err(ErrorCode::InvalidInput),
                _ => connect(&app, &caller, &known, None).await,
            };
        }
        let found = setup::show(&app, &caller, &known.slug).await?;
        let found = found.ok_or(ErrorCode::NotFound)?;
        let (server, me) = (found.server.id, caller.principal.actor);
        let connected = found.server.listed_at.is_some();
        let to = match form.action.as_str() {
            "me" => Some(PassTo::Person(me)),
            "everyone" => Some(PassTo::Everyone),
            "give" | "work" | "ask" => Some(chosen(&form.role).ok_or(ErrorCode::InvalidInput)?),
            _ => None,
        };
        match (to, form.action.as_str()) {
            // There is nothing to change with the sign-ins of people.
            (_, "work") if matches!(known.signs_in, SignsIn::Each(_)) => {
                return Err(ErrorCode::InvalidInput);
            }
            (Some(to), action) if connected => {
                let level = match action {
                    "ask" => Level::Ask,
                    "work" => Level::Work,
                    _ => Level::Look,
                };
                let who = receiver(&found.team, me, &to);
                let each = matches!(known.signs_in, SignsIn::Each(_));
                let decision = says(&who, &whose(&known.name, each), level, None);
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
pub(super) struct Back {
    pub state: Option<String>,
    pub code: Option<String>,
    pub iss: Option<String>,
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
                let known = allowed.known.clone();
                connect(&app, &caller, &known, Some(allowed)).await
            }
            Ok(Err((known, trouble))) => {
                shown(&app, &caller, &known, Some(&words(&known, &trouble))).await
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
