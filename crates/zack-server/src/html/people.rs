//! The links that bring somebody in, and the list of people. Only the browser session of a person
//! gets here. `crate::people` reads again whether it is an owner.
use super::*;
use crate::people::{self as team, Link, No, Person, Team};
use std::borrow::Cow;

const PATH: &str = "/people";
const ROLES: [(&str, &str); 3] = [("member", "Member"), ("admin", "Admin"), ("owner", "Owner")];

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/start/{token}", routing::get(open).post(open_post))
        .route("/join/{token}", routing::get(open).post(open_post))
        .route(PATH, routing::get(list).post(list_post))
        .route("/people/{id}", routing::get(one).post(one_post))
}
/// The front page of a server that waits for its first owner.
pub(super) fn nobody_yet() -> Response {
    let body = t!("people.the_log_of_this_server");
    page(
        200,
        t!("people.nobody_is_here_yet"),
        &format!(
            "<h1>{w0}</h1><p>{body}</p>",
            w0 = t!("people.nobody_is_here_yet")
        ),
    )
}
pub(super) fn no_mail() -> Response {
    let body = format!(
        "<h1>{w0}</h1><p>{w1}</p><pre>{w2}</pre>{BACK}",
        w0 = t!("people.this_server_sends_no_mail"),
        w1 = t!("people.whoever_runs_it_can_print"),
        w2 = t!("people.zack_server_sign_in_link")
    );
    page(503, t!("people.no_mail"), &body)
}

// Opening a link

fn gone() -> Response {
    let body = t!("people.it_was_used_it_has");
    notice(404, t!("people.this_link_does_not_work"), body)
}
fn field(label: &str, value: &str, more: &str) -> String {
    let value = cut(value, 254);
    format!("<label class=\"f\">{label}<input class=\"t\" value=\"{value}\" {more}></label>")
}
/// One line of plain text a person typed as a name.
fn clean_name(text: &str) -> Option<&str> {
    let name = text.trim();
    ((1..=80).contains(&name.chars().count()) && !crate::deceives(name)).then_some(name)
}
fn join_page(
    app: &App,
    parts: &Parts,
    link: &Link,
    status: u16,
    message: Option<&str>,
    typed: &Form,
) -> Response {
    let pre = pre_cookie(app, parts).map_or_else(|| b64(&random::<16>()), str::to_owned);
    let path = parts.uri.path();
    let (name, maker) = (
        cut(&link.name, 80),
        cut(link.maker.as_deref().unwrap_or_default(), 80),
    );
    let mut fields = String::new();
    let (intro, button) = if link.joined {
        (
            format!("<h1>{w0}</h1>", w0 = t!("people.sign_in_as", name = name)),
            t!("actions.sign_in"),
        )
    } else if link.first() {
        fields += &field(
            t!("contacts.name_2"),
            &typed.name,
            "name=\"name\" autocomplete=\"name\" required maxlength=\"80\"",
        );
        let intro = &format!(
            "<h1>{w0}</h1><p>{w1}</p>",
            w0 = t!("people.this_server_is_yours"),
            w1 = t!("people.you_are_the_first_one")
        );
        (intro.into(), t!("people.start"))
    } else {
        let only = link.email.as_ref().map_or(String::new(), |email| {
            format!(
                " {w0} <b>{}</b>.",
                cut(email, 254),
                w0 = t!("people.you_sign_in_as")
            )
        });
        let intro = format!(
            "<h1>{w0}</h1><p>{w1}</p>",
            w0 = t!("people.join_zack_as", name = name),
            w1 = t!("people.invited_you", maker = maker, only = only)
        );
        (intro, t!("people.join"))
    };
    if !link.joined && link.email.is_none() {
        fields += &field(
            t!("people.your_email_to_sign_in"),
            &typed.email,
            "type=\"email\" name=\"email\" autocomplete=\"email\" required maxlength=\"254\"",
        );
    }
    let body = format!(
        "{LOGO}{}{intro}<form method=\"post\" action=\"{}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">{fields}<button class=\"p\" name=\"action\" value=\"join\">{button}</button></form>",
        note(message),
        esc(path),
        csrf(app, &pre, path)
    );
    let mut reply = page(status, t!("people.join"), &body);
    let cookie = auth::set_cookie(app, &auth::cookie_name(app, PRE_COOKIE), &pre, 3600);
    reply.headers_mut().insert(header::SET_COOKIE, cookie);
    reply
}
/// Only shows. Mail scanners and chat previews open every link they see.
async fn open(State(app): AppRef, Path(token): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        auth::throttle(&app, &parts, "link", 120)?;
        let Some(link) = team::find(&app, &token).await? else {
            return Ok(gone());
        };
        if let Some(caller) = person(&app, &parts).await?.filter(|_| !link.joined) {
            // Or the owner who tries their own link becomes somebody else.
            let body = format!(
                "<h1>{w0}</h1><p>{w1}</p><form method=\"post\" action=\"/logout\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button>{w2}</button></form>{BACK}",
                csrf(&app, &holder(&caller), "/logout"),
                w0 = t!("people.this_link_is_for", name = cut(&link.name, 80)),
                w1 = t!("people.you_are_signed_in_as", name = cut(&caller.name, 80)),
                w2 = t!("home.sign_out")
            );
            return Ok(page(200, t!("people.join"), &body));
        }
        let typed = Form::default();
        Ok(join_page(&app, &parts, &link, 200, None, &typed))
    };
    run.await.unwrap_or_else(failed)
}
async fn open_post(State(app): AppRef, Path(token): Path<String>, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        auth::throttle(&app, &parts, "link", 120)?;
        let pre = pre_cookie(&app, &parts)
            .filter(|pre| csrf_valid(&app, pre, parts.uri.path(), &form.csrf))
            .ok_or(ErrorCode::Forbidden)?;
        // Gone here may still be the second of two presses, which `join` knows.
        let link = team::find(&app, &token).await?;
        let again = |status, message| match &link {
            Some(link) => join_page(&app, &parts, link, status, Some(message), &form),
            None => gone(),
        };
        let name = clean_name(&form.name);
        if name.is_none() && link.as_ref().is_some_and(Link::first) {
            return Ok(again(400, t!("people.enter_your_name")));
        }
        let name = name.filter(|_| link.as_ref().is_some_and(Link::first));
        let asked = |link: &Link| !link.joined && link.email.is_none();
        let email = auth::address(&form.email);
        if email.is_err() && link.as_ref().is_some_and(asked) {
            return Ok(again(400, t!("html.enter_a_complete_email_address")));
        }
        let email = email.unwrap_or_default();
        match team::join(&app, &parts, &token, name, &email, pre).await {
            Ok(cookie) => {
                // Whoever is new has no app yet, and that page leads to it.
                let mut reply = redirect("/download");
                reply.headers_mut().insert(header::SET_COOKIE, cookie);
                Ok(reply)
            }
            Err(No::Taken) => Ok(again(409, t!("people.somebody_here_has_this_address"))),
            Err(No::Code(code)) => Err(code),
            Err(No::Gone | No::Newer | No::LastOwner) => Ok(gone()),
        }
    };
    run.await.unwrap_or_else(failed)
}

// The people

fn role_field(chosen: &str) -> String {
    let mut out = String::from(&format!(
        "<fieldset><legend>{w0}</legend><div class=\"seg three\">",
        w0 = t!("people.role")
    ));
    for (role, name) in ROLES {
        let name = role_name(name);
        let on = if role == chosen { " checked" } else { "" };
        let _ = write!(
            out,
            "<label><input type=\"radio\" name=\"role\" value=\"{role}\"{on}><span>{name}</span></label>"
        );
    }
    out + &format!(
        "</div></fieldset><p class=\"fine\">{w0}</p>",
        w0 = t!("people.admins_also_connect_slack_and")
    )
}
/// The owner of the server, whose word is not the one for the owner of an issue.
fn role_name(name: &'static str) -> Cow<'static, str> {
    match name {
        "Owner" => t!("people.owner").into(),
        name => worded(name),
    }
}
fn chip(who: &Person) -> Cow<'static, str> {
    match (who.joined, who.invited) {
        (true, _) => ROLES
            .iter()
            .find(|r| r.0 == who.role)
            .map_or("".into(), |r| role_name(r.1)),
        (_, true) => t!("people.invited").into(),
        _ => t!("people.link_expired").into(),
    }
}
fn agents(who: &Person) -> String {
    match who.agents {
        1 => t!("people.1_agent").into(),
        n => t!("state.agents_2", n = n),
    }
}
fn refused(no: No) -> Response {
    match no {
        No::Code(code) => failed(code),
        No::Taken => notice(
            409,
            t!("people.nothing_was_changed"),
            t!("people.this_address_is_here_already_2"),
        ),
        No::Newer => notice(409, t!("company.newer_link"), t!("company.newer_link_text")),
        No::LastOwner => notice(
            409,
            t!("people.nothing_was_changed"),
            t!("people.the_last_owner_has_to"),
        ),
        No::Gone => notice(
            404,
            t!("people.nothing_was_changed"),
            t!("people.this_person_is_not_on"),
        ),
    }
}
async fn list_page(
    app: &App,
    caller: &Caller,
    status: u16,
    message: Option<&str>,
    typed: &Form,
) -> Result<Response, No> {
    let team = Team::open(app, caller).await?;
    let owner = team.owner();
    let mut rows = String::new();
    for who in team.all.iter().take(200) {
        // Only an owner gets addresses and a way to change something.
        let detail = [
            who.email.clone().filter(|_| owner),
            (who.agents > 0).then(|| agents(who)),
        ];
        let inner = format!(
            "<span><b>{}</b><small>{}</small></span><span class=\"chip\">{}</span>",
            cut(&who.name, 80),
            cut(
                &detail.into_iter().flatten().collect::<Vec<_>>().join(" · "),
                200
            ),
            chip(who)
        );
        let _ = if owner {
            write!(rows, "<li><a href=\"/people/{}\">{inner}</a></li>", who.id)
        } else {
            write!(rows, "<li><div>{inner}</div></li>")
        };
    }
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">{w0}</a></p></div><section class=\"card\"><h1>{w1}</h1><ul class=\"rows\">{rows}</ul></section>",
        w0 = t!("agents.back_to_home"),
        w1 = t!("state.people")
    );
    if owner {
        let role = ROLES.iter().find(|r| r.0 == typed.role);
        let role = role.map_or("member", |r| r.0);
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{w0}</h2>{}<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"challenge\" value=\"{}\">{}{}{}<button class=\"p\" name=\"action\" value=\"invite\">{w1}</button></form></section>",
            note(message),
            csrf(app, &holder(caller), PATH),
            Id::new_v4(),
            field(
                t!("contacts.name_2"),
                &typed.name,
                "name=\"name\" autocomplete=\"off\" required maxlength=\"80\""
            ),
            field(
                t!("contacts.email"),
                &typed.email,
                "type=\"email\" name=\"email\" autocomplete=\"off\" maxlength=\"254\" placeholder=\"Optional\""
            ),
            role_field(role),
            w0 = t!("people.invite_somebody"),
            w1 = t!("people.create_link")
        );
    }
    Ok(layout(status, t!("state.people"), " class=\"wide\"", &main))
}
/// The link, once. The server keeps only its digest.
fn link_page(link: &str) -> Response {
    let body = format!(
        "<h1>{w0}</h1><pre class=\"link\">{}</pre><p>{w1}</p><p class=\"back\"><a href=\"/people\">{w2}</a></p>",
        esc(link),
        w0 = t!("people.send_this_link"),
        w1 = t!("people.it_works_once_for_7"),
        w2 = t!("people.back_to_people")
    );
    page(200, t!("people.invitation"), &body)
}
async fn list(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(PATH).show(&app, &parts, 200, None));
        };
        let shown = list_page(&app, &caller, 200, None, &Form::default()).await;
        Ok(shown.unwrap_or_else(refused))
    };
    run.await.unwrap_or_else(failed)
}
async fn list_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let page = form.challenge.unwrap_or_else(Id::new_v4);
        if form.action != "invite" || !ROLES.iter().any(|r| r.0 == form.role) {
            return Err(ErrorCode::InvalidInput);
        }
        let email = Some(form.email.trim()).filter(|typed| !typed.is_empty());
        let email = email.map(auth::address).transpose();
        let made = match (clean_name(&form.name), &email) {
            (None, _) => Err(t!("people.enter_a_name")),
            (_, Err(_)) => Err(t!("people.enter_a_complete_email_address")),
            (Some(name), Ok(email)) => {
                match team::invite(&app, &caller, page, name, &form.role, email.as_deref()).await {
                    Err(No::Taken) => Err(t!("people.this_address_is_here_already")),
                    done => Ok(done),
                }
            }
        };
        Ok(match made {
            Ok(done) => done.map_or_else(refused, |link| link_page(&link)),
            Err(message) => list_page(&app, &caller, 409, Some(message), &form)
                .await
                .unwrap_or_else(refused),
        })
    };
    run.await.unwrap_or_else(failed)
}
fn person_page(app: &App, caller: &Caller, who: &Person, last: bool) -> Response {
    let path = format!("/people/{}", who.id);
    let token = csrf(app, &holder(caller), &path);
    let form = |inner: &str| {
        format!(
            "<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{inner}</form>"
        )
    };
    let name = cut(&who.name, 80);
    let mut body = format!(
        "<div class=\"top\"><span class=\"chip\">{}</span></div><h1>{name}</h1><p>{}</p>",
        chip(who),
        cut(who.email.as_deref().unwrap_or_default(), 254)
    );
    if !who.joined {
        body += &form(&format!(
            "<input type=\"hidden\" name=\"challenge\" value=\"{}\"><button class=\"p\" name=\"action\" value=\"link\">{w0}</button>",
            Id::new_v4(),
            w0 = t!("people.new_link")
        ));
    }
    if last {
        body += &format!(
            "<p>{w0}</p>",
            w0 = t!("people.the_only_owner_make_somebody")
        );
    } else {
        body += &form(&format!(
            "{}<button name=\"action\" value=\"role\">{w0}</button>",
            role_field(&who.role),
            w0 = t!("people.save_role")
        ));
        let keys = match who.closes {
            0 => String::new(),
            1 => format!("<p>{w0}</p>", w0 = t!("people.1_key_collection_that_only")),
            n => format!(
                "<p>{w0}</p>",
                w0 = t!("people.key_collections_that_only_they", n = n)
            ),
        };
        let _ = write!(
            body,
            "<details><summary>{w0}</summary><p>{w1}</p>{keys}{}</details>",
            form(&format!(
                "<button class=\"p\" name=\"action\" value=\"remove\">{w0}</button>",
                w0 = t!("people.remove", name = name)
            )),
            w0 = t!("people.remove_2"),
            w1 = t!("people.and_all_their_agents_lose", name = name)
        );
    }
    let main = format!(
        "<div class=\"bar\"><p><a href=\"/people\">{w0}</a></p></div><article class=\"card\">{body}</article>",
        w0 = t!("people.back_to_people")
    );
    layout(200, &who.name, " class=\"wide\"", &main)
}
async fn one(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(&format!("/people/{id}")).show(&app, &parts, 200, None));
        };
        let shown = Team::open(&app, &caller).await.and_then(|team| {
            let (who, last) = team.one(id)?;
            Ok(person_page(&app, &caller, who, last))
        });
        Ok(shown.unwrap_or_else(refused))
    };
    run.await.unwrap_or_else(failed)
}
async fn one_post(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let run = async {
        let path = format!("/people/{id}");
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(&path).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let done = match form.action.as_str() {
            "role" if ROLES.iter().any(|r| r.0 == form.role) => {
                let saved = team::set_role(&app, &caller, id, &form.role).await;
                saved.map(|()| redirect(PATH))
            }
            "link" => {
                let page = form.challenge.unwrap_or_else(Id::new_v4);
                let made = team::relink(&app, &caller, id, page).await;
                made.map(|link| link_page(&link))
            }
            "remove" => {
                let removed = team::remove(&app, &caller, id).await;
                removed.map(|()| redirect(PATH))
            }
            _ => return Err(ErrorCode::InvalidInput),
        };
        Ok(done.unwrap_or_else(refused))
    };
    run.await.unwrap_or_else(failed)
}
