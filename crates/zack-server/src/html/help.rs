//! A customer shows us their screen: the page that makes the link, the page of the person outside in
//! their language, and the page where we look. See docs/HELP.md.
use super::*;
use crate::help::{self as desk, By, INVITED, MINUTES, Stage, Visit};
use axum::extract::Query;
use qrcode::{Color, QrCode};
use zack_core::access::open_sql;

const PATH: &str = "/help";
const CSS: &str = include_str!("help/help.css");
const GUEST: &str = include_str!("help/guest.js");
const OURS: &str = include_str!("help/ours.js");
const SHOW: &str = include_str!("help/show.js");

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(start).post(make))
        .route("/help/show.js", routing::get(script))
        .route("/help/{id}", routing::get(ours))
        // `<zack>/<code>`, short enough to say on the phone. What a code is for is decided here.
        .route("/{code}", routing::any(open))
}
/// It runs beside the page and has a policy of its own: it speaks with this server and nobody else.
async fn script(State(app): AppRef) -> Response {
    let policy = format!("default-src 'none'; connect-src {}", sockets(&app));
    Response::builder()
        .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .body(SHOW.into())
        .expect("own origin only")
}
/// Where a page of ours opens its WebSocket.
fn sockets(app: &App) -> String {
    app.core.public_origin.replacen("http", "ws", 1)
}
/// The address as a person reads and types it.
fn host(app: &App) -> &str {
    let origin = &app.core.public_origin;
    origin.split_once("://").map_or(origin, |(_, host)| host)
}
/// A page with the looks of its own and, if it has one, its script. The policy names both.
fn dressed(
    app: &App,
    status: u16,
    title: &str,
    attributes: &str,
    main: &str,
    script: Option<&str>,
) -> Response {
    let head = format!("<style>{CSS}</style>");
    let mut reply = document(status, title, attributes, &head, main);
    let policy = script.map_or_else(|| POLICY.clone(), policy_with);
    let policy = policy.to_str().expect("policy characters");
    let looks = STANDARD.encode(sha256(CSS.as_bytes()));
    let policy = policy.replacen("style-src ", &format!("style-src 'sha256-{looks}' "), 1);
    let own = format!(
        "; worker-src 'self'; connect-src {}; script-src ",
        sockets(app)
    );
    let policy = policy.replacen("; script-src ", &own, 1);
    reply.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        policy.parse().expect("policy characters"),
    );
    reply
}

// The person outside

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tongue {
    De,
    En,
}
impl Tongue {
    /// The first language of the browser that we speak.
    fn of(parts: &Parts) -> Self {
        let wanted = text(&parts.headers, "accept-language").unwrap_or_default();
        let known = wanted.split(',').find_map(|one| {
            match one.trim().get(..2)?.to_ascii_lowercase().as_str() {
                "de" => Some(Self::De),
                "en" => Some(Self::En),
                _ => None,
            }
        });
        known.unwrap_or(Self::En)
    }
    fn say(self, german: &'static str, english: &'static str) -> &'static str {
        match self {
            Self::De => german,
            Self::En => english,
        }
    }
    fn attributes(self) -> &'static str {
        self.say(
            " lang=\"de\" class=\"guest\"",
            " lang=\"en\" class=\"guest\"",
        )
    }
}
fn gone(t: Tongue) -> String {
    format!(
        "<h1>{}</h1><p>{}</p>",
        t.say("Dieser Link gilt nicht mehr", "This link no longer works"),
        t.say(
            "Er gilt 15 Minuten und für einen Computer. Bitten Sie um einen neuen.",
            "It works for 15 minutes and for one computer. Ask for a new one."
        )
    )
}
/// Only shows. Mail scanners and chat previews open every link they see, and a second press on it
/// changes nothing either: the code is used up when somebody shares a screen.
async fn open(State(app): AppRef, Path(code): Path<String>, request: Request) -> Response {
    let get = matches!(
        *request.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    );
    let Some(code) = oauth::normal_code(&code).filter(|_| get) else {
        return unknown(request).await;
    };
    let (parts, _) = request.into_parts();
    let t = Tongue::of(&parts);
    if auth::throttle(&app, &parts, "code", 120).is_err() {
        return failed(ErrorCode::RateLimited);
    }
    let title = t.say("Bildschirm zeigen", "Show your screen");
    match app.help.invited(&code) {
        Some(visit) => {
            let main = guest(&app, &visit, t);
            dressed(&app, 200, title, t.attributes(), &main, Some(GUEST))
        }
        None => {
            let main = format!("<article class=\"card\">{}</article>", gone(t));
            dressed(&app, 404, title, t.attributes(), &main, None)
        }
    }
}
fn guest(app: &App, visit: &Visit, t: Tongue) -> String {
    let name = cut(visit.helper(), 80);
    let named = |german: &str, english: &str| match t {
        Tongue::De => german.replace('#', &name),
        Tongue::En => english.replace('#', &name),
    };
    let address = format!("{}/{}", esc(host(app)), visit.code);
    let mut out = format!(
        "<article class=\"card\" data-code=\"{}\" data-socket=\"{}/api/v1/help/show\" data-many=\"{}\" data-one=\"{}\">",
        visit.code,
        sockets(app),
        t.say("noch # Minuten", "# minutes left"),
        t.say("noch 1 Minute", "1 minute left")
    );
    // Before anything is shown.
    let agents = |field: &str| {
        let text = t.say(
            "Ein KI-Assistent darf mitschauen. Was er sieht, geht an einen KI-Anbieter.",
            "An AI assistant may look too. What it sees goes to an AI provider.",
        );
        let label = format!(
            "<label class=\"c\"><input type=\"checkbox\" autocomplete=\"off\" data-{field}><span>{text}</span></label>"
        );
        if visit.asks { label } else { String::new() }
    };
    let _ = write!(
        out,
        "<section data-view=\"ask\" hidden><div class=\"note\" role=\"alert\" data-hint=\"none\" hidden>{}</div><div class=\"note\" role=\"alert\" data-hint=\"mac\" hidden>{}</div><h1>{}</h1><dl><dt>{}</dt><dd><b>{}</b></dd><dt>{}</dt><dd><b>{}</b></dd></dl><p>{}</p>{}<button class=\"p\" data-minutes=\"{}\">{}</button><button data-minutes=\"{}\">{}</button><p class=\"warn\">{}</p></section>",
        t.say(
            "Es wurde nichts gezeigt. Versuchen Sie es noch einmal.",
            "Nothing was shown. Try again."
        ),
        t.say(
            "Ihr Mac erlaubt es diesem Browser noch nicht. Öffnen Sie Systemeinstellungen, Datenschutz & Sicherheit, Bildschirmaufnahme. Schalten Sie den Browser ein und versuchen Sie es noch einmal.",
            "Your Mac does not allow this browser yet. Open System Settings, Privacy & Security, Screen Recording. Turn the browser on and try again."
        ),
        named(
            "# möchte Ihren Bildschirm sehen",
            "# would like to see your screen"
        ),
        t.say("Firma", "Company"),
        cut(&visit.company, 80),
        t.say("Verbunden über", "Connected through"),
        esc(host(app)),
        t.say(
            "Nur ansehen: Niemand kann bei Ihnen klicken oder etwas ändern. Schließen Sie vorher, was niemand sehen soll.",
            "Only looking: nobody can click or change anything on your computer. First close what nobody should see."
        ),
        agents("agents"),
        MINUTES[0],
        t.say(
            "Bildschirm zeigen, 30 Minuten",
            "Show my screen, 30 minutes"
        ),
        MINUTES[1],
        t.say("Bildschirm zeigen, 1 Stunde", "Show my screen, 1 hour"),
        t.say(
            "Sie haben niemanden um Hilfe gebeten, oder jemand Fremdes hat Sie angerufen? Dann schließen Sie diese Seite.",
            "You did not ask anybody for help, or a stranger called you? Close this page."
        ),
    );
    let _ = write!(
        out,
        "<section data-view=\"choose\" hidden><h1>{}</h1><p>{}</p></section>",
        t.say("Wählen Sie, was Sie zeigen", "Choose what to show"),
        t.say(
            "Ihr Browser fragt jetzt. Klicken Sie auf den ganzen Bildschirm, dann auf „Teilen“.",
            "Your browser asks now. Click the entire screen, then “Share”."
        )
    );
    let _ = write!(
        out,
        "<section data-view=\"live\" hidden><div class=\"live\" role=\"status\"><h1 data-seen hidden><i></i>{}</h1><h1 data-unseen>{}</h1><b data-left></b></div><div class=\"note\" data-away hidden>{}</div><p>{}</p>{}<p class=\"ok\" data-looks hidden>{}</p><button class=\"p\" data-end>{}</button><button data-longer>{}</button></section>",
        named("# sieht Ihren Bildschirm", "# sees your screen"),
        t.say("Gerade schaut niemand", "Nobody is looking right now"),
        t.say(
            "Die Verbindung ist unterbrochen. Zack versucht es noch 20 Sekunden.",
            "The connection broke off. Zack keeps trying for 20 seconds."
        ),
        t.say(
            "Wechseln Sie jetzt in Ihr Programm und lassen Sie diese Seite offen. Wenn Sie sie schließen, ist es zu Ende.",
            "Now go to your program and leave this page open. Closing it ends everything."
        ),
        agents("still"),
        t.say("Der KI-Assistent schaut gerade.", "The AI assistant is looking."),
        t.say("Beenden", "End"),
        t.say("30 Minuten länger", "30 minutes longer"),
    );
    let reasons = [
        (By::Helper, named("# hat es beendet.", "# ended it.")),
        (
            By::Time,
            t.say("Die Zeit ist abgelaufen.", "The time is over.")
                .into(),
        ),
        (
            By::Lost,
            t.say(
                "Die Verbindung ist abgebrochen.",
                "The connection broke off.",
            )
            .into(),
        ),
        (
            By::Server,
            t.say(
                "Die Verbindung ist abgebrochen.",
                "The connection broke off.",
            )
            .into(),
        ),
    ];
    let reasons = reasons.map(|(by, why)| format!("<p data-by=\"{}\" hidden>{why}</p>", by.word()));
    let _ = write!(
        out,
        "<section data-view=\"ended\" hidden><h1 role=\"status\">{}</h1>{}<p>{}</p></section>",
        t.say(
            "Beendet. Niemand sieht mehr Ihren Bildschirm.",
            "It is over. Nobody sees your screen any more."
        ),
        reasons.concat(),
        t.say(
            "Nichts davon wurde gespeichert. Sie können diese Seite schließen.",
            "None of it was stored. You can close this page."
        )
    );
    let _ = write!(
        out,
        "<section data-view=\"gone\" hidden>{}</section>",
        gone(t)
    );
    for (view, title, text) in [
        (
            "phone",
            t.say(
                "Öffnen Sie das am Computer",
                "Open this on the computer",
            ),
            t.say(
                "Ein Telefon oder Tablet kann seinen Bildschirm nicht im Browser zeigen. Geben Sie am Computer diese Adresse ein:",
                "A phone or tablet cannot show its screen in the browser. Type this address on the computer:"
            ),
        ),
        (
            "browser",
            t.say(
                "Mit diesem Browser geht es nicht",
                "It does not work in this browser",
            ),
            t.say(
                "Öffnen Sie diese Adresse in Chrome, Edge oder Firefox. Mit Safari geht es nicht.",
                "Open this address in Chrome, Edge or Firefox. It does not work in Safari."
            ),
        ),
    ] {
        let _ = write!(
            out,
            "<section data-view=\"{view}\" hidden><h1>{title}</h1><p>{text}</p><pre class=\"line\">{address}</pre></section>"
        );
    }
    let _ = write!(
        out,
        "<noscript><h1>{}</h1></noscript></article><script>{GUEST}</script>",
        t.say(
            "Diese Seite braucht JavaScript",
            "This page needs JavaScript"
        )
    );
    out
}

// Our side

#[derive(Deserialize, Default)]
#[serde(default)]
struct For {
    contact: Option<Id>,
}
fn sign_in(parts: &Parts) -> SignIn<'_> {
    SignIn {
        path: parts.uri.path_and_query().map_or(PATH, |p| p.as_str()),
        intro: "<h1>Sign in to help a customer</h1>",
        front: false,
        kept: String::new(),
    }
}
async fn start(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).show(&app, &parts, 200, None));
        };
        let Query(asked) = Query::<For>::try_from_uri(&parts.uri).unwrap_or_default();
        first_page(&app, &caller, asked.contact, 200, None).await
    };
    run.await.unwrap_or_else(failed)
}
async fn first_page(
    app: &App,
    caller: &Caller,
    contact: Option<Id>,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    // One that is gone or private is simply not there. The help still works.
    let contact = match contact {
        Some(id) => desk::contact_name(app, p, id).await?.map(|name| (id, name)),
        None => None,
    };
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let company: Option<String> = sqlx::query_scalar("SELECT company FROM workspaces WHERE id=$1")
        .bind(p.workspace)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    let mut form = format!(
        "<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">",
        csrf(app, &holder(caller), PATH)
    );
    if let Some((id, _)) = &contact {
        let _ = write!(form, "<input type=\"hidden\" name=\"key\" value=\"{id}\">");
    }
    let field = format!(
        "<label class=\"f\">Your company, as the customer reads it<input class=\"t\" name=\"name\" value=\"{}\" autocomplete=\"organization\" required maxlength=\"80\"></label>",
        cut(company.as_deref().unwrap_or_default(), 80)
    );
    match &company {
        Some(company) => {
            let _ = write!(
                form,
                "<details><summary>They read: {}, {}</summary>{field}</details>",
                cut(&caller.name, 80),
                cut(company, 80)
            );
        }
        None => form += &field,
    }
    let whom = contact.map_or(String::new(), |(_, name)| {
        format!("<p>For <b>{}</b></p>", cut(&name, 180))
    });
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← Back to home</a></p></div><section class=\"card\">{}<h1>Help a customer</h1>{whom}<p>They open a link and show you their screen in the browser. You only look, and nothing is installed.</p>{form}<label class=\"c\"><input type=\"checkbox\" name=\"told\" value=\"agents\"><span>My AI agents may look too, if the customer allows it</span></label><button class=\"p\" name=\"action\" value=\"make\">Create link</button></form></section>",
        note(message),
    );
    let mut open = String::new();
    for visit in app.help.of(p) {
        let what = match visit.state().stage {
            Stage::Invited => "Waits for the customer",
            Stage::Live => "Shows the screen now",
            Stage::Ended(_) => continue,
        };
        let name = visit
            .contact
            .as_ref()
            .map_or(&*visit.code, |(_, name)| name);
        let _ = write!(
            open,
            "<li><div><a href=\"{PATH}/{}\"><span><b>{}</b><small>{what}</small></span></a><button name=\"action\" value=\"end:{0}\">End</button></div></li>",
            visit.id,
            cut(name, 120)
        );
    }
    if !open.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Open now</h2><form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><ul class=\"rows ends\">{open}</ul></form></section>",
            csrf(app, &holder(caller), PATH)
        );
    }
    let viewer = Viewer::load(&mut tx, p).await?;
    let rows = sqlx::query(&format!(
        "SELECT v.created_at,v.ended_by,v.agents,(extract(epoch FROM v.ended_at-v.created_at)/60)::int AS minutes,
                CASE WHEN {} THEN (SELECT c.name FROM contacts c WHERE c.workspace_id=$1 AND c.id=v.contact_id) END AS contact
         FROM visits v WHERE v.workspace_id=$1 AND v.actor_id=$2 AND v.ended_at IS NOT NULL
         ORDER BY v.created_at DESC LIMIT 10",
        open_sql("'contact'", "v.contact_id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut past = Bounded::new(8_000);
    for row in &rows {
        let name: Option<&str> = row.get("contact");
        let agents = if row.get("agents") {
            ", an AI agent was allowed"
        } else {
            ""
        };
        past.push(&format!(
            "<li><div><span><b>{}</b><small>{}, {} min, {}{agents}</small></span></div></li>",
            cut(name.unwrap_or("Without a contact"), 120),
            home::ago(row.get("created_at")),
            row.get::<i32, _>("minutes").max(1),
            ending(row.get("ended_by"))
        ));
    }
    if !rows.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Before</h2><ul class=\"rows\">{}</ul></section>",
            past.html
        );
    }
    Ok(layout(status, "Help a customer", " class=\"wide\"", &main))
}
/// How a stored end reads.
fn ending(by: &str) -> &'static str {
    match by {
        "customer" => "the customer ended it",
        "helper" => "we ended it",
        "time" => "the time was over",
        "lost" => "the connection broke off",
        _ => "the server restarted",
    }
}
async fn make(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        if let Some(id) = form.action.strip_prefix("end:") {
            let id = id.parse().map_err(|_| ErrorCode::NotFound)?;
            // Twice is as good as once.
            if let Some(visit) = app.help.one(caller.principal, id) {
                visit.end(By::Helper);
            }
            return Ok(redirect(PATH));
        }
        let contact = form.key.parse().ok();
        let company = form.name.trim();
        if company.is_empty() || company.chars().count() > 80 || crate::deceives(company) {
            let text = "Write the name of your company in up to 80 characters.";
            return first_page(&app, &caller, contact, 400, Some(text)).await;
        }
        let asks = form.told.as_deref() == Some("agents");
        match desk::invite(&app, &caller, company, contact, asks).await {
            Ok(visit) => Ok(redirect(&format!("{PATH}/{}", visit.id))),
            Err(ErrorCode::RateLimited) => {
                let text = "Ten links are open. End one of them first.";
                first_page(&app, &caller, contact, 429, Some(text)).await
            }
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
/// One path of black squares, with the white edge that readers need.
fn qr(link: &str) -> String {
    let Ok(code) = QrCode::new(link) else {
        return String::new();
    };
    let width = code.width();
    let mut path = String::new();
    for (at, color) in code.to_colors().into_iter().enumerate() {
        if color == Color::Dark {
            let _ = write!(path, "M{} {}h1v1h-1z", at % width + 4, at / width + 4);
        }
    }
    let side = width + 8;
    format!(
        "<svg class=\"qr\" viewBox=\"0 0 {side} {side}\" role=\"img\" aria-label=\"The link as a QR code\" shape-rendering=\"crispEdges\"><path d=\"{path}\"/></svg>"
    )
}
async fn ours(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).show(&app, &parts, 200, None));
        };
        let Some(visit) = app.help.one(caller.principal, id) else {
            let body = format!(
                "<h1>This is over</h1><p class=\"more\"><a href=\"{PATH}\">Help a customer</a></p>"
            );
            return Ok(page(404, "This is over", &body));
        };
        let whom = visit
            .contact
            .as_ref()
            .map_or_else(|| "The customer".into(), |(_, name)| cut(name, 120));
        let link = format!("{}/{}", app.core.public_origin, visit.code);
        let ends = [By::Customer, By::Helper, By::Time, By::Lost, By::Server].map(|by| {
            format!(
                "<p data-by=\"{0}\" hidden>Because {1}.</p>",
                by.word(),
                ending(by.word())
            )
        });
        let kept = match visit.contact {
            Some(_) => "<p>A short note is on the contact. No picture was stored.</p>",
            None => "<p>No picture was stored.</p>",
        };
        let main = format!(
            "<article class=\"card\" data-socket=\"{}/api/v1/help/{}/watch\"><div class=\"note\" data-away hidden>Connecting again</div>
<section data-view=\"invited\"><h1>Send this link</h1><p>{whom} opens it on a computer and presses “Show my screen”. You see it here.</p><pre class=\"line\" data-link>{}</pre><button class=\"p\" data-copy hidden>Copy link</button><div class=\"say\"><p>On a call? They open <b>{}</b> and type</p><p class=\"code\">{}</p></div>{}<p class=\"fine\">Works for {} minutes, on one computer. <span data-left></span></p></section>
<section data-view=\"live\" hidden><div class=\"bar\"><p><b>{whom}</b> <span data-left></span> <span class=\"chip\" data-agents hidden>AI agents may look</span></p><button data-end>End</button></div><p data-wait role=\"status\">The first picture is on its way</p><div class=\"seen\"><canvas hidden width=\"1\" height=\"1\" title=\"Click for the actual size\" aria-label=\"The screen of the customer\"></canvas></div></section>
<section data-view=\"ended\" hidden><h1 role=\"status\">It is over</h1>{}{kept}<p class=\"more\"><a href=\"{PATH}\">New link</a></p></section></article><script>{OURS}</script>",
            sockets(&app),
            visit.id,
            esc(&link),
            esc(host(&app)),
            visit.code,
            qr(&link),
            INVITED.num_minutes(),
            ends.concat()
        );
        Ok(dressed(&app, 200, "Help a customer", "", &main, Some(OURS)))
    };
    run.await.unwrap_or_else(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_chooses_between_two_languages() {
        let tongue = |wanted: &str| {
            let request = Request::get("/").header("accept-language", wanted);
            let request = request.body(axum::body::Body::empty()).unwrap();
            Tongue::of(&request.into_parts().0)
        };
        for german in [
            "de",
            "de-AT,de;q=0.9,en;q=0.8",
            "fr-FR,fr;q=0.9,de;q=0.5",
            "DE-ch",
        ] {
            assert_eq!(tongue(german), Tongue::De, "{german}");
        }
        for english in ["en-GB,en;q=0.9,de;q=0.8", "fr", "", "*", "d"] {
            assert_eq!(tongue(english), Tongue::En, "{english}");
        }
    }
}
