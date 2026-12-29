//! Services that agents may use. An owner or admin signs in here once and says for whom. Only the
//! browser session of a person gets here, since the sign-in of the app lies in a file that every
//! agent on that computer can read.
use super::*;
use crate::hub::{
    self, Known, SignsIn, Trouble,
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
/// To connect one that Zack does not know.
pub(super) const OWN: &str = "/tools/another";
const INTRO: Words = Words(|| intro(t!("tools.sign_in"), t!("tools.only_in_the_browser")));

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(CALLBACK, routing::get(back))
        .route(OWN, routing::get(own_show).post(own_post))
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
        "<div class=\"bar\"><p><a href=\"{}\">{}</a></p></div>{main}",
        back.0, back.1
    );
    layout(status, title, " class=\"wide\"", &main)
}

// A service that Zack does not know

async fn own_page(
    app: &App,
    caller: &Caller,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    if !caller.admin {
        return Err(ErrorCode::Forbidden);
    }
    let csrf = csrf(app, &holder(caller), OWN);
    let main = format!(
        "<section class=\"card\">{}<h1>{w16}</h1><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><p>{w17}</p><label class=\"f\">{w18}<input class=\"t\" name=\"name\" maxlength=\"40\" autocomplete=\"off\" required></label><label class=\"f\">{w19}<input class=\"t\" name=\"endpoint\" type=\"url\" placeholder=\"https://mcp.example.com\" autocomplete=\"off\" required></label><label class=\"f\">{w20}<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\"></label><button class=\"p\" name=\"action\" value=\"add\">{w21}</button></form></section>",
        note(message),
        w16 = t!("tools.another"),
        w17 = t!("tools.another_about"),
        w18 = t!("tools.name"),
        w19 = t!("tools.address"),
        w20 = t!("tools.key_if"),
        w21 = t!("tools.connect")
    );
    Ok(wide(
        200,
        t!("tools.another_title"),
        (access::PATH, t!("tools.back_to_access")),
        &main,
    ))
}
async fn own_show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(OWN).show(&app, &parts, 200, None)),
            Some(caller) => own_page(&app, &caller, None).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn own_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(OWN).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), OWN, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        add(&app, &caller, &form).await
    };
    run.await.unwrap_or_else(failed)
}
/// A service that Zack does not know, from its name and address.
fn own(name: &str, address: &str) -> Result<Known, &'static str> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain = |c: char| c.is_alphanumeric() || " .-_".contains(c);
    let slug = spelled(&name).join("-");
    let ascii = slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !name.chars().all(plain)
        || !ascii
        || !(1..=40).contains(&slug.len())
        || !slug.starts_with(|c: char| c.is_ascii_lowercase())
        // The addresses of pages of their own.
        || slug == "callback"
        || slug == "another"
    {
        return Err(t!("tools.bad_name"));
    }
    let url = reqwest::Url::parse(address.trim()).ok();
    let url =
        url.filter(|url| account::plain(url) && url.query().is_none() && url.fragment().is_none());
    let Some(url) = url.map(String::from).filter(|url| url.len() <= 2000) else {
        return Err(t!("tools.bad_address"));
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
        Err(why) => return own_page(app, caller, Some(why)).await,
    };
    if !change.free(app, &known.slug).await? {
        let why = t!("tools.name_taken");
        return own_page(app, caller, Some(why)).await;
    }
    let key = form
        .value
        .as_ref()
        .filter(|key| !key.expose().trim().is_empty());
    if let Some(key) = key {
        known.signs_in = SignsIn::Key;
        let Ok(allowed) = Allowed::key(&known, key) else {
            return own_page(app, caller, Some(t!("tools.not_a_key"))).await;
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
        Err(trouble) => own_page(app, caller, Some(&words(&known, &trouble))).await,
    }
}

// One service

fn receiver(team: &[Somebody], me: Id, to: &PassTo) -> String {
    let named = |id: &Id| team.iter().find(|one| one.id == *id);
    match to {
        PassTo::Everyone => t!("access.everyone_here").into(),
        PassTo::Role(Role::Owner) => t!("access.owners").into(),
        PassTo::Role(Role::Admin) => t!("access.admins").into(),
        PassTo::Role(Role::Member) => t!("access.members").into(),
        PassTo::Person(id) if *id == me => t!("access.you_and_your_agents").into(),
        PassTo::Person(id) => named(id).map_or(t!("tools.somebody").into(), |one| {
            t!("access.and_their_agents", name = short(&one.name, 60))
        }),
        PassTo::Agent(id) => named(id).map_or(t!("tools.an_agent").into(), |one| match &one.of {
            Some(of) => t!(
                "access.agent_of",
                name = short(&one.name, 60),
                of = short(of, 60)
            ),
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
    let (name, about) = (esc(&known.name), esc(&worded(&known.about)));
    let how = match known.signs_in {
        SignsIn::Shared(_) => t!("tools.how_shared", name = name),
        SignsIn::Key => t!("tools.how_key").into(),
        SignsIn::Each(_) => t!("tools.how_each", name = name),
        SignsIn::Nobody => t!("tools.how_nobody", name = name),
    };
    let body = match caller.admin {
        true if mine.is_some_and(|mine| mine.client.is_none()) => format!(
            "<p>{how}</p><p>{w22}</p><a class=\"p\" href=\"/google\">{w23}</a>",
            w22 = t!("tools.google_first"),
            w23 = t!("google.set_up_google")
        ),
        true => format!(
            "<p>{how}</p><form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">{}<button class=\"p\" name=\"action\" value=\"connect\">{w24}</button></form>",
            csrf(app, &holder(caller), &path(known)),
            key_field(known),
            w24 = t!("tools.connect_name", name = name)
        ),
        false => format!("<p>{}</p>", t!("tools.nobody_connected")),
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{}{name}</h1><p>{about}</p>{body}</article>",
        note(message),
        mark::service(&known.name)
    );
    wide(
        200,
        &known.name,
        (access::PATH, t!("tools.back_to_access")),
        &main,
    )
}
fn key_field(known: &Known) -> String {
    match known.signs_in {
        SignsIn::Key => {
            format!(
                "<label class=\"f\">{}<input class=\"t\" name=\"value\" type=\"password\" autocomplete=\"off\" required></label>",
                t!("agents.key")
            )
        }
        _ => String::new(),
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
        esc(&worded(&known.about))
    );
    if shown.signed_out {
        let _ = write!(main, "<p>{w25}</p>", w25 = t!("tools.ended", name = name));
        if caller.admin {
            main += &form(&format!(
                "{}<button class=\"p\" name=\"action\" value=\"connect\">{w26}</button>",
                key_field(known),
                w26 = t!("google.sign_in_again")
            ));
        }
    }
    // The one question after connecting. Until it is answered, nobody can use anything.
    if caller.admin && !shown.given.iter().any(|pass| open(&pass)) {
        let _ = write!(
            main,
            "<h2>{w27}</h2><p>{}</p>{}",
            match each {
                true => t!("tools.each_reads"),
                false => t!("tools.all_look"),
            },
            form(&format!(
                "<button class=\"p\" name=\"action\" value=\"me\">{}</button><button name=\"action\" value=\"everyone\">{}</button>",
                t!("tools.only_me"),
                t!("access.everyone_here")
            )),
            w27 = t!("tools.who_may", name = name)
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
            Level::Ask => t!("access.may_ask"),
            Level::Look => t!("access.may_look"),
            Level::Work => t!("access.may_change_things"),
        };
        let end = match caller.admin || theirs {
            true => form(&format!(
                "<input type=\"hidden\" name=\"value\" value=\"{}\"><button name=\"action\" value=\"end\">{w28}</button>",
                pass.id,
                w28 = t!("tools.end")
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
            "<section class=\"card\"><h2>{w29}</h2><ul class=\"rows\">{}</ul>",
            rows.html,
            w29 = t!("tools.access")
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
                "<label class=\"f\">{w30}<select class=\"t\" name=\"role\"><option value=\"person:{me}\">{you}</option><option value=\"everyone\">{all}</option><option value=\"owners\">{owners}</option><option value=\"admins\">{admins}</option><option value=\"members\">{members}</option>{}</select></label><button name=\"action\" value=\"give\">{look}</button>{}<button class=\"q\" name=\"action\" value=\"ask\">{w31}</button>",
                people.html,
                match each {
                    true => String::new(),
                    false => format!(
                        "<button name=\"action\" value=\"work\">{}</button><p class=\"fine\">{}</p>",
                        t!("access.may_change_things"),
                        t!("tools.asks_a_person")
                    ),
                },
                w30 = t!("tools.give_to"),
                w31 = t!("tools.only_ask"),
                you = t!("access.you_and_your_agents"),
                all = t!("access.everyone_here"),
                owners = t!("access.owners"),
                admins = t!("access.admins"),
                members = t!("access.members"),
                look = t!("access.may_look")
            );
            let _ = write!(
                main,
                "<details><summary>{}</summary>{}</details>",
                t!("tools.give"),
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
            "<section class=\"card\"><details><summary>{}</summary><p>{}</p>{}</details></section>",
            t!("tools.disconnect"),
            match known.signs_in {
                SignsIn::Shared(_) => t!("tools.gone_shared", name = name),
                SignsIn::Key => t!("tools.gone_key", name = name),
                SignsIn::Each(_) => t!("tools.gone_each", name = name),
                SignsIn::Nobody => t!("tools.gone_nobody", name = name),
            },
            form(&format!(
                "<button class=\"p\" name=\"action\" value=\"disconnect\">{w32}</button>",
                w32 = t!("tools.disconnect_name", name = name)
            ))
        );
    }
    wide(
        200,
        &known.name,
        (access::PATH, t!("tools.back_to_access")),
        &main,
    )
}
fn tools_card(caller: &Caller, shown: &Shown, form: &dyn Fn(&str) -> String) -> String {
    let mut out = format!("<section class=\"card\"><h2>{}</h2>", t!("tools.tools"));
    let of = |state: &str| {
        let state = state.to_owned();
        let fits = move |tool: &&setup::Listed| tool.state == state;
        shown.tools.iter().filter(fits)
    };
    let mut room = Bounded::new(TOOLS);
    // Whatever needs a decision comes first and is not folded away.
    for (state, title, button) in [
        ("waits", t!("tools.changed"), t!("tools.switch_on")),
        ("off", t!("tools.switched_off"), t!("tools.switch_on")),
        ("on", t!("tools.switched_on"), t!("tools.switch_off")),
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
                (_, false) => t!("tools.changes"),
                _ => t!("tools.asks_first"),
            };
            let row = format!(
                "<li><div><span><b>{}</b><small>{kind}{}</small></span>{press}</div></li>",
                esc(&tool.name),
                cut(&tool.about, 160)
            );
            if !room.push(&row) {
                let _ = write!(
                    rows,
                    "<li><div><small>{}</small></div></li>",
                    t!("tools.there_are_more")
                );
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
            t!("tools.not_allowed", name = name)
        }
        Trouble::Barred => {
            t!("tools.not_public", name = name)
        }
        _ => t!("tools.unreachable", name = name),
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
        "<article class=\"card\"><h1>{on}</h1><p>{w33}</p><a class=\"p\" href=\"{address}\">{w34}</a></article>",
        on = t!("tools.on_to", name = name),
        w33 = t!("tools.press_allow"),
        w34 = t!("tools.continue_to", name = name)
    );
    document(200, t!("tools.on_to_a_sign_in"), "", &head, &body)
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
                return Ok(redirect(access::PATH));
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
            return Ok(redirect(access::PATH));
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
            Err(ErrorCode::Expired) => Ok(notice(410, t!("google.over"), t!("tools.over_about"))),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
