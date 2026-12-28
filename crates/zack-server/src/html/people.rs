//! The link that makes the first owner, the links that bring colleagues, and the list of people.
//! Only the browser session of a person gets here. `crate::people` asks again whether it is an owner.
use super::*;
use crate::people::{self as team, Link, No, Person, Standing};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/start/{token}", routing::get(open).post(open_post))
        .route("/join/{token}", routing::get(open).post(open_post))
        .route("/people", routing::get(list).post(list_post))
        .route("/people/{id}", routing::get(one).post(one_post))
}

/// The front page of a server that waits for its first owner.
pub(super) fn nobody_yet() -> Response {
    page(
        200,
        "Nobody is here yet",
        "<h1>Nobody is here yet</h1><p>The log of this server has a link. Whoever opens it becomes the owner.</p><p>It works once, for one hour. Restart the server to get a new one.</p>",
    )
}
/// The way back in for everybody whom no code reaches.
pub(super) const LOCKED_OUT: &str = "<p class=\"fine\">Whoever runs this server can print a sign-in link on its own machine, never over the network:</p><pre>zack-server --sign-in-link</pre><p class=\"fine\">With Docker:</p><pre>docker compose exec zack \\
  zack-server --sign-in-link</pre>";
pub(super) fn no_mail() -> Response {
    let body = format!(
        "<h1>This server sends no mail yet</h1><p>Without mail there is no sign-in code.</p>{LOCKED_OUT}<a class=\"b\" href=\"/\">Back</a>"
    );
    page(503, "No mail", &body)
}

// Opening a link

fn gone() -> Response {
    notice(
        404,
        "This link does not work",
        "It was used, it has expired, or there is a newer one. Ask whoever sent it for a new link.",
    )
}
fn name_field(value: &str) -> String {
    format!(
        "<label class=\"f\">Name<input class=\"t\" name=\"name\" autocomplete=\"name\" required maxlength=\"80\" value=\"{}\"></label>",
        cut(value, 80)
    )
}
fn email_field(label: &str, value: &str, more: &str) -> String {
    format!(
        "<label class=\"f\">{label}<input class=\"t\" type=\"email\" name=\"email\" inputmode=\"email\" maxlength=\"254\" value=\"{}\" {more}></label>",
        cut(value, 254)
    )
}
/// One line of plain text a person typed as a name.
fn clean_name(text: &str) -> Result<&str, ErrorCode> {
    let name = text.trim();
    let fits = (1..=80).contains(&name.chars().count()) && !crate::deceives(name);
    fits.then_some(name).ok_or(ErrorCode::InvalidInput)
}

struct Opened<'a> {
    app: &'a Arc<App>,
    parts: &'a Parts,
    token: &'a str,
    link: Link,
}
impl Opened<'_> {
    fn intro(&self) -> String {
        if self.link.first {
            return "<h1>This server is yours</h1><p>You are the first one here, so you become the owner.</p>".into();
        }
        if self.link.server {
            return format!(
                "<h1>Sign in as {}</h1><p>This link comes from the machine of the server. Does your address no longer work? Enter the new one.</p>",
                cut(&self.link.name, 80)
            );
        }
        let only = self.link.email.as_ref().map_or(String::new(), |email| {
            format!("<p>This link is for <b>{}</b>.</p>", cut(email, 254))
        });
        format!(
            "<h1>Join Zack as {}</h1><p>{} invited you.</p>{only}",
            cut(&self.link.name, 80),
            cut(&self.link.from, 80)
        )
    }
    fn wrap(&self, pre: &str, status: u16, message: Option<&str>, fields: &str) -> Response {
        let token = csrf(self.app, pre, self.parts.uri.path());
        let body = format!(
            "{}{}<form method=\"post\" action=\"{}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{fields}</form>",
            note(message),
            self.intro(),
            esc(self.parts.uri.path())
        );
        let mut reply = page(status, "Join", &body);
        reply.headers_mut().insert(
            header::SET_COOKIE,
            auth::set_cookie(
                self.app,
                &auth::cookie_name(self.app, PRE_COOKIE),
                pre,
                3600,
            ),
        );
        reply
    }
    fn show(&self, pre: &str, status: u16, message: Option<&str>, typed: &Form) -> Response {
        let mut fields = String::new();
        if self.link.first {
            fields += &name_field(&typed.name);
        }
        if self.link.email.is_none() {
            fields += &email_field(
                "Your email",
                &typed.email,
                "autocomplete=\"email\" required",
            );
            fields += "<p class=\"fine\">You sign in with it on your other devices.</p>";
        }
        fields += &format!(
            "<button class=\"p\" name=\"action\" value=\"join\">{}</button>",
            if self.link.first {
                "Start"
            } else if self.link.server {
                "Sign in"
            } else if team::mails(self.app) {
                "Send me a code"
            } else {
                "Join"
            }
        );
        self.wrap(pre, status, message, &fields)
    }
    fn code(
        &self,
        pre: &str,
        status: u16,
        message: Option<&str>,
        challenge: Id,
        email: &str,
    ) -> Response {
        let email = cut(email, 254);
        let fields = format!(
            "<p>A code is on its way to <b>{email}</b>. It works for 10 minutes.</p><input type=\"hidden\" name=\"challenge\" value=\"{challenge}\"><input type=\"hidden\" name=\"email\" value=\"{email}\"><label class=\"f\">Six-digit code<input class=\"t code\" name=\"otp\" inputmode=\"numeric\" autocomplete=\"one-time-code\" maxlength=\"6\" required autofocus></label><button class=\"p\" name=\"action\" value=\"verify\">Join</button><button class=\"q\" name=\"action\" value=\"join\" formnovalidate>Send a new code</button>"
        );
        self.wrap(pre, status, message, &fields)
    }
    async fn post(&self, pre: &str, form: &Form) -> Result<Response, ErrorCode> {
        let verify = form.action == "verify";
        if !verify && form.action != "join" {
            return Err(ErrorCode::InvalidInput);
        }
        let mut name = "";
        let code = form.challenge.filter(|_| verify);
        let email = if verify {
            let challenge = code.ok_or(ErrorCode::InvalidInput)?;
            match team::check_code(self.app, &self.link, challenge, &form.otp).await {
                Ok(email) => email,
                Err(ErrorCode::Unauthenticated) => {
                    // The second of two presses: the first has used the code and the link.
                    let now = team::find(self.app, self.token, Some(pre)).await?;
                    if let Some(link) = now.filter(|link| link.used) {
                        let email = link.email.clone().unwrap_or_default();
                        let cookie =
                            team::join(self.app, self.parts, &link, "", &email, None, pre).await;
                        return match cookie {
                            Ok(cookie) => Ok(inside(&link, cookie)),
                            Err(No::Code(code)) => Err(code),
                            Err(_) => Ok(gone()),
                        };
                    }
                    let hint = "This code is wrong, used or expired. After five attempts you need a new one.";
                    return Ok(self.code(pre, 401, Some(hint), challenge, &form.email));
                }
                Err(code) => return Err(code),
            }
        } else {
            if self.link.first {
                match clean_name(&form.name) {
                    Ok(typed) => name = typed,
                    Err(_) => return Ok(self.show(pre, 400, Some("Enter your name."), form)),
                }
            }
            match &self.link.email {
                Some(only) => only.clone(),
                None => match auth::address(&form.email) {
                    Ok(email) => email,
                    Err(_) => {
                        let hint = "Enter a complete email address.";
                        return Ok(self.show(pre, 400, Some(hint), form));
                    }
                },
            }
        };
        // Whoever read the log of the server needs no other proof. Everybody else does, where
        // the server can ask for one.
        let done = if !verify && !self.link.server && team::mails(self.app) {
            team::send_code(self.app, &self.link, &email)
                .await
                .map(|id| self.code(pre, 200, None, id, &email))
        } else {
            team::join(self.app, self.parts, &self.link, name, &email, code, pre)
                .await
                .map(|cookie| inside(&self.link, cookie))
        };
        match done {
            Ok(reply) => Ok(reply),
            Err(No::Taken) => {
                let hint = "This address cannot be used here. If it is yours, sign in on the front page or ask for a link made for it.";
                Ok(self.show(pre, 409, Some(hint), form))
            }
            Err(No::Code(code)) => Err(code),
            Err(No::Gone | No::LastOwner) => Ok(gone()),
        }
    }
}

/// Whoever is new gets the page with both ways into Zack.
fn inside(link: &Link, cookie: HeaderValue) -> Response {
    let again = link.server && !link.first;
    let mut reply = redirect(if again { "/" } else { "/download" });
    reply.headers_mut().insert(header::SET_COOKIE, cookie);
    reply
}
/// Each kind of link has its own page.
fn fits(link: &Link, path: &str) -> bool {
    link.first == path.starts_with("/start/")
}
/// Guessing a link is hopeless. This keeps it from being free.
fn slow(app: &App, parts: &Parts) -> Result<(), ErrorCode> {
    auth::throttle(app, parts, "link", 120)
}
/// Only shows. Mail scanners and chat previews open every link they see.
async fn open(State(app): AppRef, Path(token): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        slow(&app, &parts)?;
        let path = parts.uri.path();
        let link = team::find(&app, &token, None).await?;
        let Some(link) = link.filter(|link| fits(link, path)) else {
            return Ok(gone());
        };
        // A sign-in link for themselves is for them, also while they are signed in: it proves more.
        let caller = person(&app, &parts).await?;
        if let Some(caller) = caller.filter(|c| !link.is_own(c.principal.actor)) {
            // Or the owner who tries their own link becomes somebody else.
            let body = format!(
                "<h1>This link is for {}</h1><p>You are signed in as {}. Send the link on, it still works.</p><form method=\"post\" action=\"/logout\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button>Sign out</button></form><p><a href=\"/people\">Back to people</a></p>",
                cut(&link.name, 80),
                cut(&caller.name, 80),
                csrf(&app, &holder(&caller), "/logout")
            );
            return Ok(page(200, "Join", &body));
        }
        let pre = pre_cookie(&app, &parts).map_or_else(|| b64(&random::<16>()), str::to_owned);
        let typed = Form {
            email: link.address.clone().unwrap_or_default(),
            ..Form::default()
        };
        let opened = Opened {
            app: &app,
            parts: &parts,
            token: &token,
            link,
        };
        Ok(opened.show(&pre, 200, None, &typed))
    };
    run.await.unwrap_or_else(failed)
}
async fn open_post(State(app): AppRef, Path(token): Path<String>, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        slow(&app, &parts)?;
        let path = parts.uri.path();
        let pre = pre_cookie(&app, &parts)
            .filter(|pre| csrf_valid(&app, pre, path, &form.csrf))
            .ok_or(ErrorCode::Forbidden)?;
        let link = team::find(&app, &token, Some(pre)).await?;
        let Some(link) = link.filter(|link| fits(link, path)) else {
            return Ok(gone());
        };
        let opened = Opened {
            app: &app,
            parts: &parts,
            token: &token,
            link,
        };
        opened.post(pre, &form).await
    };
    run.await.unwrap_or_else(failed)
}

// The people

const ROLES: [(&str, &str); 3] = [("member", "Member"), ("admin", "Admin"), ("owner", "Owner")];
fn role_name(role: &str) -> &'static str {
    ROLES.iter().find(|r| r.0 == role).map_or("Member", |r| r.1)
}
fn role_field(chosen: &str) -> String {
    let mut out = String::from("<fieldset><legend>Role</legend><div class=\"seg three\">");
    for (role, name) in ROLES {
        let on = if role == chosen { " checked" } else { "" };
        let _ = write!(
            out,
            "<label><input type=\"radio\" name=\"role\" value=\"{role}\"{on}><span>{name}</span></label>"
        );
    }
    out + "</div></fieldset><p class=\"fine\">Admins also connect Slack and GitHub. Owners also decide who is here.</p>"
}
fn is_owner(people: &[Person], caller: &Caller) -> bool {
    people
        .iter()
        .any(|p| p.id == caller.principal.actor && p.role == "owner")
}
fn chip(who: &Person) -> &'static str {
    match who.standing {
        Standing::Here => role_name(&who.role),
        Standing::Invited => "Invited",
        Standing::Waiting => "Not joined",
        Standing::Removed => "Removed",
    }
}
/// Rows of people. Only an owner gets addresses and a way to change something.
fn rows(people: &[&Person], owner: bool) -> String {
    let mut out = String::new();
    for who in people.iter().take(100) {
        let agents = match who.agents {
            0 => None,
            1 => Some("1 agent".into()),
            n => Some(format!("{n} agents")),
        };
        let detail = [who.email.clone().filter(|_| owner), agents];
        let detail: Vec<String> = detail.into_iter().flatten().collect();
        let inner = format!(
            "<span><b>{}</b><small>{}</small></span><span class=\"chip\">{}</span>",
            cut(&who.name, 80),
            cut(&detail.join(" · "), 200),
            chip(who)
        );
        out += &if owner {
            format!("<li><a href=\"/people/{}\">{inner}</a></li>", who.id)
        } else {
            format!("<li><div>{inner}</div></li>")
        };
    }
    let more = people.len().saturating_sub(100);
    let more = if more > 0 {
        format!("<p class=\"fine\">And {more} more.</p>")
    } else {
        String::new()
    };
    format!("<ul class=\"rows\">{out}</ul>{more}")
}
async fn list_page(
    app: &App,
    caller: &Caller,
    status: u16,
    message: Option<&str>,
    typed: &Form,
) -> Result<Response, ErrorCode> {
    let all = team::list(app, caller).await?;
    let owner = is_owner(&all, caller);
    let (gone, here): (Vec<&Person>, Vec<&Person>) =
        all.iter().partition(|p| p.standing == Standing::Removed);
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← Back to inbox</a></p></div><section class=\"card\"><h1>People</h1>{}{}</section>",
        note(message.filter(|_| !owner)),
        rows(&here, owner)
    );
    if owner {
        let role = if team::is_role(&typed.role) {
            &typed.role
        } else {
            "member"
        };
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Invite somebody</h2>{}<form method=\"post\" action=\"/people\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"challenge\" value=\"{}\">{}{}{}<button class=\"p\" name=\"action\" value=\"invite\">Create link</button></form></section>",
            note(message),
            csrf(app, &holder(caller), "/people"),
            Id::new_v4(),
            name_field(&typed.name).replace("autocomplete=\"name\"", "autocomplete=\"off\""),
            email_field(
                "Email, if only this address may use the link",
                &typed.email,
                "autocomplete=\"off\" placeholder=\"Optional\""
            ),
            role_field(role)
        );
        if !team::mails(app) {
            main += "<section class=\"card\"><h2>This server sends no mail yet</h2><p>People get in with their link. After 30 days, or on a second device, they need a code by mail. Set RESEND_API_KEY and RESEND_FROM on the server. Until then its machine prints a link:</p><pre>zack-server --sign-in-link ADDRESS</pre></section>";
        }
        if !gone.is_empty() {
            let _ = write!(
                main,
                "<section class=\"card\"><h2>Removed</h2>{}</section>",
                rows(&gone, owner)
            );
        }
    } else {
        main += "<p class=\"fine\">An owner can invite and remove people.</p>";
    }
    Ok(layout(status, "People", " class=\"wide\"", &main))
}
/// The link, once. The server keeps only its digest.
fn link_page(name: &str, link: &str) -> Response {
    let name = cut(name, 80);
    page(
        200,
        "Invitation",
        &format!(
            "<h1>Send this link to {name}</h1><pre class=\"link\">{}</pre><p>It works once, for 7 days. You see it only now, so copy it first.</p><p>You can assign work to {name} right away.</p><a class=\"b\" href=\"/people\">Back to people</a>",
            esc(link)
        ),
    )
}
async fn list(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) => list_page(&app, &caller, 200, None, &Form::default()).await,
            None => Ok(home::front("/people").show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn list_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front("/people").post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), "/people", &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        if form.action != "invite" {
            return Err(ErrorCode::InvalidInput);
        }
        let again = |status, message| {
            let (app, caller, form) = (&app, &caller, &form);
            async move { list_page(app, caller, status, Some(message), form).await }
        };
        let Ok(name) = clean_name(&form.name) else {
            return again(400, "Enter a name.").await;
        };
        let page = form.challenge.unwrap_or_else(Id::new_v4);
        let email = match form.email.trim() {
            "" => None,
            typed => match auth::address(typed) {
                Ok(email) => Some(email),
                Err(_) => {
                    return again(400, "Enter a complete email address, or none.").await;
                }
            },
        };
        let made = team::invite(&app, &caller, page, name, &form.role, email.as_deref());
        match made.await {
            Ok(link) => Ok(link_page(name, &link)),
            Err(No::Taken) => {
                again(
                    409,
                    "This address is already here or invited. See the list above.",
                )
                .await
            }
            Err(No::Gone | No::LastOwner) => {
                again(409, "This form was sent before. Look at the list above.").await
            }
            Err(No::Code(code)) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}

fn person_page(
    app: &App,
    caller: &Caller,
    who: &Person,
    last: bool,
    status: u16,
    message: Option<&str>,
) -> Response {
    let path = format!("/people/{}", who.id);
    let token = csrf(app, &holder(caller), &path);
    let form = |inner: &str| {
        format!(
            "<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{inner}</form>"
        )
    };
    let mut body = format!(
        "{}<div class=\"top\"><span class=\"chip\">{}</span></div><h1>{}</h1><dl><dt>Email</dt><dd>{}</dd><dt>Agents</dt><dd>{}</dd></dl>",
        note(message),
        chip(who),
        cut(&who.name, 80),
        cut(who.email.as_deref().unwrap_or("Not known yet"), 254),
        who.agents
    );
    for email in &who.closed {
        let _ = write!(
            body,
            "<p>Private things of before stay closed until <b>{}</b> is confirmed.</p>",
            cut(email, 254)
        );
    }
    if let Some(email) = who
        .closed
        .first()
        .filter(|_| who.standing == Standing::Here)
    {
        body += &if team::mails(app) {
            "<p class=\"fine\">Signing in with a code to that address opens them.</p>".into()
        } else {
            format!(
                "<p class=\"fine\">This server sends no mail, so its machine prints a link that opens them:</p><pre>zack-server --sign-in-link {}</pre>",
                cut(email, 254)
            )
        };
    }
    const LINK: &str = "<button class=\"p\" name=\"action\" value=\"link\">";
    if who.standing == Standing::Removed {
        let email = email_field(
            "Email that may use the link",
            who.email.as_deref().unwrap_or_default(),
            "autocomplete=\"off\"",
        );
        body += &form(&format!("{email}{LINK}Invite again</button>"));
        body += "<p class=\"fine\">They come back as a member, with everything they shared. What only they could see opens with a code to their old address.</p>";
    } else if last {
        body += "<p>The only owner. Make somebody else an owner before this one goes.</p>";
    } else {
        if who.standing != Standing::Here {
            body += &form(&format!("{LINK}Create a new link</button>"));
            body += "<p class=\"fine\">The link before it stops working.</p>";
        }
        body += &form(&format!(
            "{}<button name=\"action\" value=\"role\">Save role</button>",
            role_field(&who.role)
        ));
        body += &form(&format!(
            "<button class=\"q\" name=\"action\" value=\"remove\">Remove {}…</button>",
            cut(&who.name, 80)
        ));
    }
    let main = format!(
        "<div class=\"bar\"><p><a href=\"/people\">← Back to people</a></p></div><article class=\"card\">{body}</article>"
    );
    layout(status, &who.name, " class=\"wide\"", &main)
}
/// For somebody who came back, on their front page. Whoever holds a link may be anybody, so the
/// address itself stays with the owners.
pub(super) async fn closed_note(app: &App, caller: &Caller) -> Result<String, ErrorCode> {
    if !team::is_closed(app, caller).await? {
        return Ok(String::new());
    }
    let how = if team::mails(app) {
        "Sign out, then sign in with a code to that address."
    } else {
        "This server sends no mail. Ask whoever runs it for a sign-in link."
    };
    Ok(format!(
        "<p class=\"note\">Your private things of before stay closed until the address you had then is confirmed. {how}</p>"
    ))
}
/// Up to three names, and how many more there are.
fn names(all: &[&team::Bequest]) -> String {
    let known: Vec<_> = all.iter().filter(|b| b.known).take(3).collect();
    let mut parts: Vec<String> = known
        .iter()
        .map(|b| format!("<b>{}</b>", cut(&b.slug, 60)))
        .collect();
    match all.len() - known.len() {
        0 => {}
        1 if known.is_empty() => parts.push("1 collection".into()),
        n if known.is_empty() => parts.push(format!("{n} collections")),
        n => parts.push(format!("{n} more")),
    }
    let last = parts.pop().unwrap_or_default();
    if parts.is_empty() {
        last
    } else {
        format!("{} and {last}", parts.join(", "))
    }
}
/// Where the keys go, in words, before anything happens. Collections that the owner does not know
/// are only counted.
fn keys_go(caller: &Caller, who: &Person, all: &[team::Bequest]) -> String {
    let mut out = String::new();
    let mut heirs: Vec<&(Id, String)> = vec![];
    for heir in all.iter().filter_map(|b| b.to.as_ref()) {
        if !heirs.contains(&heir) {
            heirs.push(heir);
        }
    }
    for heir in heirs {
        let theirs: Vec<_> = all.iter().filter(|b| b.to.as_ref() == Some(heir)).collect();
        let to = if heir.0 == caller.principal.actor {
            "you".into()
        } else {
            cut(&heir.1, 80)
        };
        let _ = match theirs[..] {
            [one] => write!(out, "<p>{} goes to {to}.</p>", names(&[one])),
            _ => write!(out, "<p>{} collections go to {to}.</p>", theirs.len()),
        };
    }
    let closed: Vec<_> = all.iter().filter(|b| b.to.is_none()).collect();
    if !closed.is_empty() {
        let (only, whom) = if who.id == caller.principal.actor {
            ("you".into(), "Add")
        } else {
            (cut(&who.name, 80), "Ask them to add")
        };
        let stay = if closed.len() == 1 {
            "it stays"
        } else {
            "they stay"
        };
        let _ = write!(
            out,
            "<p>Only {only} can open {}. {whom} somebody first, or {stay} closed.</p>",
            names(&closed)
        );
    }
    out
}
fn remove_page(app: &App, caller: &Caller, who: &Person, keys: &[team::Bequest]) -> Response {
    let path = format!("/people/{}", who.id);
    let agents = match who.agents {
        0 => "Sessions and keys end now.".into(),
        1 => "Sessions, keys and 1 agent end now.".into(),
        n => format!("Sessions, keys and {n} agents end now."),
    };
    let name = cut(&who.name, 80);
    page(
        200,
        "Remove",
        &format!(
            "<h1>Remove {name}?</h1><p>{agents}</p><p>What they wrote stays, under their name.</p>{}<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button class=\"p\" name=\"action\" value=\"remove_now\">Remove {name}</button></form><a class=\"b\" href=\"{path}\">Cancel</a>",
            keys_go(caller, who, keys),
            csrf(app, &holder(caller), &path)
        ),
    )
}
fn refused(no: No) -> Response {
    match no {
        No::Code(ErrorCode::Forbidden) => notice(
            403,
            "Only an owner can do this",
            "Nothing was changed. Ask an owner of this server.",
        ),
        No::Code(code) => failed(code),
        No::Gone | No::Taken | No::LastOwner => notice(
            404,
            "Nobody by that link",
            "This person is not on the list.",
        ),
    }
}
async fn one(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            let path = format!("/people/{id}");
            return Ok(home::front(&path).show(&app, &parts, 200, None));
        };
        Ok(match team::get(&app, &caller, id).await {
            Ok((who, last)) => person_page(&app, &caller, &who, last, 200, None),
            Err(no) => refused(no),
        })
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
        let (app, caller) = (&app, &caller);
        let done = match form.action.as_str() {
            "role" => team::set_role(app, caller, id, &form.role)
                .await
                .map(|()| redirect(&path)),
            "link" => {
                let email = match form.email.trim() {
                    "" => None,
                    typed => Some(auth::address(typed)?),
                };
                team::relink(app, caller, id, email.as_deref())
                    .await
                    .map(|(who, link)| link_page(&who.name, &link))
            }
            "remove" => {
                let asked = async {
                    let (who, _) = team::get(app, caller, id).await?;
                    let keys = team::bequests(app, caller, id).await?;
                    Ok(remove_page(app, caller, &who, &keys))
                };
                asked.await
            }
            "remove_now" => team::remove(app, caller, id)
                .await
                .map(|()| redirect("/people")),
            _ => return Err(ErrorCode::InvalidInput),
        };
        let no = match done {
            Ok(reply) => return Ok(reply),
            Err(no) => no,
        };
        let message = match no {
            No::LastOwner => "Nothing was changed. The last owner has to stay one.",
            No::Taken => "Nothing was changed. This person or this address is here already.",
            no => return Ok(refused(no)),
        };
        Ok(match team::get(app, caller, id).await {
            Ok((who, last)) => person_page(app, caller, &who, last, 409, Some(message)),
            Err(no) => refused(no),
        })
    };
    run.await.unwrap_or_else(failed)
}
