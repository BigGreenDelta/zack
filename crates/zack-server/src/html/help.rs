//! A customer shows us their screen: the page that makes the link, the page of the person outside in
//! their language, and the page where we look. See docs/HELP.md.
use super::*;
use crate::help::{self as desk, By, MINUTES, Stage, Visit};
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

// Two languages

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
    fn say<'a>(self, german: &'a str, english: &'a str) -> &'a str {
        match self {
            Self::De => german,
            Self::En => english,
        }
    }
    /// With `name`, which is escaped already, in place of `#`.
    fn named(self, name: &str, german: &str, english: &str) -> String {
        self.say(german, english).replace('#', name)
    }
    /// What the body element says about itself.
    fn body(self, class: &str) -> String {
        format!(" lang=\"{}\" class=\"{class}\"", self.say("de", "en"))
    }
    /// The only thing that both sides are promised about their pictures, and what it does not cover.
    fn kept(self) -> &'static str {
        match self {
            Self::De => "Zack speichert keine Bildschirmbilder.",
            Self::En => "Zack does not save screen pictures.",
        }
    }
    fn given(self) -> &'static str {
        match self {
            Self::De => {
                "Bilder, die der KI-Assistent bekommen hat, können bei ihm und bei dessen Anbieter bleiben."
            }
            Self::En => {
                "Pictures that the AI assistant received may stay with it, and they may stay with its provider."
            }
        }
    }
    /// How a stored end reads.
    fn ending(self, by: &str) -> &'static str {
        let (german, english) = match by {
            "customer" => ("der Kunde hat es beendet", "the customer ended it"),
            "helper" => ("wir haben es beendet", "we ended it"),
            "time" => ("die Zeit war um", "the time was over"),
            "lost" => ("die Verbindung brach ab", "the connection broke off"),
            "blank" => (
                "der Browser des Kunden gab kein Bild",
                "the browser of the customer gave no picture",
            ),
            _ => ("der Server startete neu", "the server restarted"),
        };
        match self {
            Self::De => german,
            Self::En => english,
        }
    }
    fn ago(self, at: Time) -> String {
        let minutes = (Utc::now() - at).num_minutes();
        let (n, one, many) = match minutes {
            _ if self == Self::En => return home::ago(at),
            ..=0 => return "gerade eben".into(),
            1..=59 => (minutes, "Minute", "Minuten"),
            60..=1439 => (minutes / 60, "Stunde", "Stunden"),
            _ => (minutes / 1440, "Tag", "Tagen"),
        };
        format!("vor {n} {}", if n == 1 { one } else { many })
    }
}

// The person outside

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
    if let Some(visit) = app.help.invited(&code)
        && desk::still_ours(&app, &visit).await
    {
        let main = guest(&app, &visit, t);
        return dressed(&app, 200, title, &t.body("guest"), &main, Some(GUEST));
    }
    let main = format!("<article class=\"card\">{}</article>", gone(t));
    dressed(&app, 404, title, &t.body("guest"), &main, None)
}
fn guest(app: &App, visit: &Visit, t: Tongue) -> String {
    let name = cut(visit.helper(), 80);
    let named = |german, english| t.named(&name, german, english);
    let address = format!("{}/{}", esc(host(app)), visit.code);
    let mut out = format!(
        "<article class=\"card\" data-code=\"{}\" data-socket=\"{}/api/v1/help/show\" data-many=\"{}\" data-one=\"{}\" data-gave=\"{}\">",
        visit.code,
        sockets(app),
        t.say("noch # Minuten", "# minutes left"),
        t.say("noch 1 Minute", "1 minute left"),
        t.say(
            "Bild an den KI-Assistenten gesendet, #",
            "Picture sent to the AI assistant, #"
        )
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
    let hints = [
        (
            "none",
            t.say(
                "Es wurde nichts gezeigt. Versuchen Sie es noch einmal.",
                "Nothing was shown. Try again.",
            ),
        ),
        (
            "mac",
            t.say(
                "Ihr Mac erlaubt es diesem Browser noch nicht. Öffnen Sie Systemeinstellungen, Datenschutz & Sicherheit, Bildschirmaufnahme. Schalten Sie den Browser ein und versuchen Sie es noch einmal.",
                "Your Mac does not allow this browser yet. Open System Settings, Privacy & Security, Screen Recording. Turn the browser on and try again.",
            ),
        ),
        (
            "failed",
            t.say(
                "Es wurde nichts gezeigt, die Verbindung kam nicht zustande. Versuchen Sie es noch einmal. Manche Firmennetze sperren solche Verbindungen, dann hilft ein anderes Netz.",
                "Nothing was shown, the connection did not work. Try again. Some company networks block such connections, then another network helps.",
            ),
        ),
        (
            "full",
            t.say(
                "Gerade zeigen zu viele Menschen ihren Bildschirm. Es wurde nichts gezeigt. Versuchen Sie es in ein paar Minuten noch einmal.",
                "Too many people are showing their screens right now. Nothing was shown. Try again in a few minutes.",
            ),
        ),
    ];
    let hints = hints.map(|(name, text)| {
        format!("<div class=\"note\" role=\"alert\" data-hint=\"{name}\" hidden>{text}</div>")
    });
    // The name of the company is what somebody typed. The address is not.
    let company = visit.company.as_ref().map_or(String::new(), |company| {
        format!(
            "<dt>{}</dt><dd><b>{}</b></dd>",
            named("Firma, nach Angabe von #", "Company, as # states it"),
            cut(company, 80)
        )
    });
    let _ = write!(
        out,
        "<section data-view=\"ask\" hidden>{}<h1>{}</h1><dl>{company}<dt>{}</dt><dd><b>{}</b></dd></dl><p>{}</p>{}<button class=\"p\" data-minutes=\"{}\">{}</button><button data-minutes=\"{}\">{}</button><p class=\"warn\">{}</p></section>",
        hints.concat(),
        named(
            "# möchte Ihren Bildschirm sehen",
            "# would like to see your screen"
        ),
        t.say("Echte Adresse dieser Seite", "Real address of this page"),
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
            "Gehört diese Adresse nicht zu der Firma, mit der Sie sprechen? Oder hat jemand Fremdes Sie angerufen? Dann schließen Sie diese Seite.",
            "Does this address not belong to the company you are talking to? Or did a stranger call you? Close this page."
        ),
    );
    for (view, title, text) in [
        (
            "choose",
            t.say("Wählen Sie, was Sie zeigen", "Choose what to show"),
            t.say(
                "Ihr Browser fragt jetzt. Wählen Sie das Fenster Ihrer Praxissoftware und klicken Sie auf „Teilen“.",
                "Your browser asks now. Choose your practice window, then “Share”.",
            ),
        ),
        (
            "joining",
            t.say("Einen Moment", "One moment"),
            t.say(
                "Die Verbindung wird aufgebaut.",
                "The connection is being made.",
            ),
        ),
    ] {
        let _ = write!(
            out,
            "<section data-view=\"{view}\" hidden><h1 role=\"status\">{title}</h1><p>{text}</p></section>"
        );
    }
    let _ = write!(
        out,
        "<section data-view=\"live\" hidden><div class=\"live\" role=\"status\"><h1 data-seen hidden><i></i>{}</h1><h1 data-linked hidden>{}</h1><h1 data-unseen>{}</h1><b data-left></b></div><div class=\"note\" data-away hidden>{}</div><p>{}</p>{}<p class=\"ok\" data-looks role=\"status\" hidden></p><button class=\"p\" data-end>{}</button><button data-longer>{}</button></section>",
        named("# sieht Ihren Bildschirm", "# sees your screen"),
        t.say("Verbunden", "Connected"),
        t.say("Gerade schaut niemand", "Nobody is looking right now"),
        t.say(
            "Die Verbindung ist unterbrochen. Zack versucht es noch 20 Sekunden.",
            "The connection broke off. Zack keeps trying for 20 seconds."
        ),
        t.say(
            "Wechseln Sie jetzt in Ihr Programm und lassen Sie diese Seite offen. Wenn Sie sie schließen, ist es zu Ende. Ist es das falsche Fenster? Beenden Sie es und bitten Sie um einen neuen Link.",
            "Now go to your program and leave this page open. Closing it ends everything. Is it the wrong window? End it and ask for a new link."
        ),
        agents("still"),
        t.say("Beenden", "End"),
        t.say("30 Minuten länger", "30 minutes longer"),
    );
    let broken = t.say(
        "Die Verbindung ist abgebrochen.",
        "The connection broke off.",
    );
    let reasons = [
        (By::Helper, named("# hat es beendet.", "# ended it.")),
        (
            By::Time,
            t.say("Die Zeit ist abgelaufen.", "The time is over.")
                .into(),
        ),
        (By::Lost, broken.into()),
        (By::Server, broken.into()),
        (
            By::Blank,
            t.say(
                "Ihr Browser hat kein Bild geliefert. Bitten Sie um einen neuen Link und nehmen Sie einen anderen Browser.",
                "Your browser gave no picture. Ask for a new link and use another browser.",
            )
            .into(),
        ),
    ];
    let reasons = reasons.map(|(by, why)| format!("<p data-by=\"{}\" hidden>{why}</p>", by.word()));
    let _ = write!(
        out,
        "<section data-view=\"ended\" hidden><h1 role=\"status\">{}</h1>{}<p>{} {}</p><p data-given hidden>{}</p></section><section data-view=\"gone\" hidden>{}</section>",
        t.say(
            "Beendet. Niemand sieht mehr Ihren Bildschirm.",
            "It is over. Nobody sees your screen any more."
        ),
        reasons.concat(),
        t.kept(),
        t.say(
            "Sie können diese Seite schließen.",
            "You can close this page."
        ),
        t.given(),
        gone(t)
    );
    // The last one stands there from the start. A browser that is too old to read the script shows it.
    for (view, hidden, title, text) in [
        (
            "phone",
            " hidden",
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
            "",
            t.say(
                "Mit diesem Browser geht es nicht",
                "It does not work in this browser",
            ),
            t.say(
                "Öffnen Sie diese Adresse in einem neuen Chrome, Edge oder Firefox, mit JavaScript. Mit Safari geht es nicht.",
                "Open this address in an up-to-date Chrome, Edge or Firefox, with JavaScript. It does not work in Safari."
            ),
        ),
    ] {
        let _ = write!(
            out,
            "<section data-view=\"{view}\"{hidden}><h1>{title}</h1><p>{text}</p><pre class=\"line\">{address}</pre></section>"
        );
    }
    let _ = write!(out, "</article><script>{GUEST}</script>");
    out
}

// Our side

#[derive(Deserialize, Default)]
#[serde(default)]
struct For {
    contact: Option<Id>,
}
/// The page that makes a link, for this contact.
fn path_for(contact: Option<Id>) -> String {
    contact.map_or(PATH.into(), |id| format!("{PATH}?contact={id}"))
}
fn sign_in(parts: &Parts) -> SignIn<'_> {
    let intro = match Tongue::of(parts) {
        Tongue::De => "<h1>Anmelden, um einem Kunden zu helfen</h1>",
        Tongue::En => "<h1>Sign in to help a customer</h1>",
    };
    SignIn {
        path: parts.uri.path_and_query().map_or(PATH, |p| p.as_str()),
        intro,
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
        first_page(&app, &caller, Tongue::of(&parts), asked.contact, 200, None).await
    };
    run.await.unwrap_or_else(failed)
}
async fn first_page(
    app: &App,
    caller: &Caller,
    t: Tongue,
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
    let company = desk::company(app, p).await?;
    let form = format!(
        "<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">{}",
        csrf(app, &holder(caller), PATH),
        contact.as_ref().map_or(String::new(), |(id, _)| format!(
            "<input type=\"hidden\" name=\"key\" value=\"{id}\">"
        ))
    );
    let field = format!(
        "<label class=\"f\">{}<input class=\"t\" name=\"name\" value=\"{}\" autocomplete=\"organization\" required maxlength=\"80\"></label>",
        t.say(
            "Ihre Firma, so wie der Kunde sie liest",
            "Your company, as the customer reads it"
        ),
        cut(company.as_deref().unwrap_or_default(), 80)
    );
    let read = match &company {
        Some(company) => t.named(
            &format!("{}, {}", cut(&caller.name, 80), cut(company, 80)),
            "Der Kunde liest: #",
            "The customer reads: #",
        ),
        None => t.named(
            &cut(&caller.name, 80),
            "Der Kunde liest: #. Den Namen Ihrer Firma trägt ein Owner oder Admin hier ein.",
            "The customer reads: #. An owner or admin adds the name of your company here.",
        ),
    };
    // The first link of an owner asks for the company. After that it has a form of its own, so that no
    // link changes what the customers of everybody else read.
    let (ask, change) = match (&company, caller.admin) {
        (None, true) => (field, String::new()),
        (Some(_), true) => (
            String::new(),
            format!(
                "<details><summary>{read}</summary>{form}{field}<button name=\"action\" value=\"company\">{}</button></form></details>",
                t.say("Für alle ändern", "Change it for everybody")
            ),
        ),
        (_, false) => (String::new(), format!("<p class=\"fine\">{read}</p>")),
    };
    let whom = contact.map_or(String::new(), |(_, name)| {
        let name = format!("<b>{}</b>", cut(&name, 180));
        format!("<p>{}</p>", t.named(&name, "Für #", "For #"))
    });
    let title = t.say("Einem Kunden helfen", "Help a customer");
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← {}</a></p></div><section class=\"card\">{}<h1>{title}</h1>{whom}<p>{}</p>{form}{ask}<label class=\"c\"><input type=\"checkbox\" name=\"told\" value=\"agents\"><span>{}</span></label><button class=\"p\" name=\"action\" value=\"make\">{}</button></form>{change}</section>",
        t.say("Zur Startseite", "Back to home"),
        note(message),
        t.say(
            "Er öffnet einen Link und zeigt Ihnen seinen Bildschirm im Browser. Sie sehen nur zu, und er installiert nichts.",
            "They open a link and show you their screen in the browser. You only look, and they install nothing."
        ),
        t.say(
            "Meine KI-Agenten dürfen mitschauen, wenn der Kunde es erlaubt",
            "My AI agents may look too, if the customer allows it"
        ),
        t.say("Link erstellen", "Create link")
    );
    let mut open = String::new();
    for visit in app.help.of(p) {
        let what = match visit.state().stage {
            Stage::Invited => t.say("Wartet auf den Kunden", "Waits for the customer"),
            Stage::Live => t.say("Zeigt gerade den Bildschirm", "Shows the screen now"),
            Stage::Ended(_) => continue,
        };
        let name = visit
            .contact
            .as_ref()
            .map_or(&*visit.code, |(_, name)| name);
        let _ = write!(
            open,
            "<li><div><a href=\"{PATH}/{}\"><span><b>{}</b><small>{what}</small></span></a><button name=\"action\" value=\"end:{0}\">{}</button></div></li>",
            visit.id,
            cut(name, 120),
            t.say("Beenden", "End")
        );
    }
    if !open.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2><form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><ul class=\"rows ends\">{open}</ul></form></section>",
            t.say("Jetzt offen", "Open now"),
            csrf(app, &holder(caller), PATH)
        );
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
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
            t.say(", ein KI-Agent durfte zusehen", ", an AI agent was allowed")
        } else {
            ""
        };
        let nobody = t.say("Ohne Kontakt", "Without a contact");
        past.push(&format!(
            "<li><div><span><b>{}</b><small>{}, {} min, {}{agents}</small></span></div></li>",
            cut(name.unwrap_or(nobody), 120),
            t.ago(row.get("created_at")),
            row.get::<i32, _>("minutes").max(1),
            t.ending(row.get("ended_by"))
        ));
    }
    if !rows.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2><ul class=\"rows\">{}</ul></section>",
            t.say("Früher", "Before"),
            past.html
        );
    }
    Ok(layout(status, title, &t.body("wide"), &main))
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
        let (t, contact) = (Tongue::of(&parts), form.key.parse().ok());
        let again =
            async |status, text| first_page(&app, &caller, t, contact, status, Some(text)).await;
        let change = form.action == "company";
        if change && !caller.admin {
            return Err(ErrorCode::Forbidden);
        }
        let first = caller.admin && desk::company(&app, caller.principal).await?.is_none();
        if change || first {
            let company = form.name.trim();
            if company.is_empty() || company.chars().count() > 80 || crate::deceives(company) {
                let text = t.say(
                    "Schreiben Sie den Namen Ihrer Firma in höchstens 80 Zeichen.",
                    "Write the name of your company in up to 80 characters.",
                );
                return again(400, text).await;
            }
            desk::call_us(&app, &caller, company, !change).await?;
        }
        if change {
            return Ok(redirect(&path_for(contact)));
        }
        if auth::throttle(&app, &parts, "help-make", 60).is_err() {
            let text = t.say(
                "Das waren viele Links in kurzer Zeit. Versuchen Sie es in zehn Minuten noch einmal.",
                "These were many links in a short time. Try again in ten minutes.",
            );
            return again(429, text).await;
        }
        let asks = form.told.as_deref() == Some("agents");
        match desk::invite(&app, &caller, contact, asks).await {
            Ok(visit) => Ok(redirect(&format!("{PATH}/{}", visit.id))),
            Err(ErrorCode::RateLimited) => {
                let text = t.say(
                    "Zehn Links sind offen. Beenden Sie zuerst einen davon.",
                    "Ten links are open. End one of them first.",
                );
                again(429, text).await
            }
            Err(ErrorCode::TooLarge) => {
                let text = t.say(
                    "Auf diesem Server sind zu viele Links offen. Versuchen Sie es in ein paar Minuten noch einmal.",
                    "Too many links are open on this server. Try again in a few minutes.",
                );
                again(503, text).await
            }
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
/// One path of black squares, with the white edge that readers need.
fn qr(link: &str, label: &str) -> String {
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
        "<svg class=\"qr\" viewBox=\"0 0 {side} {side}\" role=\"img\" aria-label=\"{label}\" shape-rendering=\"crispEdges\"><path d=\"{path}\"/></svg>"
    )
}
async fn ours(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let t = Tongue::of(&parts);
        let title = t.say("Einem Kunden helfen", "Help a customer");
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).show(&app, &parts, 200, None));
        };
        let Some(visit) = app.help.one(caller.principal, id) else {
            let over = t.say("Das ist vorbei", "This is over");
            let main = format!(
                "<article class=\"card\"><h1>{over}</h1><p class=\"more\"><a href=\"{PATH}\">{title}</a></p></article>"
            );
            return Ok(layout(404, over, &t.body(""), &main));
        };
        let whom = visit.contact.as_ref().map_or_else(
            || t.say("Der Kunde", "The customer").into(),
            |(_, name)| cut(name, 120),
        );
        let link = format!("{}/{}", app.core.public_origin, visit.code);
        let all = [
            By::Customer,
            By::Helper,
            By::Time,
            By::Lost,
            By::Blank,
            By::Server,
        ];
        let ends = all.map(|by| {
            let why = t.ending(by.word());
            let why = t.named(why, "Grund: #.", "Because #.");
            format!("<p data-by=\"{}\" hidden>{why}</p>", by.word())
        });
        let again = path_for(visit.contact.as_ref().map(|c| c.0));
        let again = format!(
            "<a href=\"{again}\">{}</a>",
            t.say("Neuer Link", "New link")
        );
        let end = t.say("Beenden", "End");
        let mut main = format!(
            "<article class=\"card\" data-socket=\"{}/api/v1/help/{}/watch\" data-copied=\"{}\" data-rest=\"{}\" data-real=\"{}\" data-fit=\"{}\"><div class=\"note\" role=\"status\" data-away hidden>{}</div>",
            sockets(&app),
            visit.id,
            t.say("Link kopiert", "Link copied"),
            t.say("noch # min", "# min left"),
            t.say("Volle Größe", "Actual size"),
            t.say("Einpassen", "Fit"),
            t.say("Die Verbindung wird neu aufgebaut", "Connecting again")
        );
        let _ = write!(
            main,
            "<section data-view=\"invited\"><h1>{}</h1><p>{}</p><pre class=\"line\" data-link>{}</pre><button class=\"p\" data-copy hidden>{}</button><p class=\"fine\" data-keys hidden>{}</p><div class=\"say\"><p>{}</p><p class=\"code\">{}/{}</p></div>{}<p class=\"fine\">{} <span data-left></span></p></section>",
            t.say("Schicken Sie diesen Link", "Send this link"),
            t.named(
                &whom,
                "# öffnet ihn an einem Computer und drückt „Bildschirm zeigen“. Hier sehen Sie ihn dann.",
                "# opens it on a computer and presses “Show my screen”. You see it here."
            ),
            esc(&link),
            t.say("Link kopieren", "Copy link"),
            t.say(
                "Ihr Browser erlaubt das Kopieren nicht. Der Link ist markiert: Strg+C, am Mac Cmd+C.",
                "Your browser does not allow copying. The link is selected: Ctrl+C, on a Mac Cmd+C."
            ),
            t.say(
                "Am Telefon? „Diese ganze Adresse im Browser eintippen:“",
                "On a call? “Type this whole address in your browser:”"
            ),
            esc(host(&app)),
            visit.code,
            qr(
                &link,
                t.say("Der Link als QR-Code", "The link as a QR code")
            ),
            t.say("Gilt für einen Computer,", "Works on one computer,")
        );
        let _ = write!(
            main,
            "<section data-view=\"live\" hidden><div class=\"bar\"><p><b>{whom}</b> <span data-left></span> <span class=\"chip\" data-agents hidden>{}</span></p><button data-size hidden>{}</button><button data-end>{end}</button></div><p data-gap role=\"status\" hidden>{}</p><p data-wait role=\"status\">{}</p><p data-late role=\"status\" hidden>{} {again}</p><div class=\"seen\"><canvas hidden width=\"1\" height=\"1\" aria-label=\"{}\"></canvas></div></section>",
            t.say("KI-Agenten dürfen mitschauen", "AI agents may look"),
            t.say("Volle Größe", "Actual size"),
            t.say(
                "Die Verbindung zum Kunden ist unterbrochen. Zack wartet 20 Sekunden.",
                "The connection to the customer broke off. Zack waits for 20 seconds."
            ),
            t.say("Das Bild kommt gleich", "The picture is on its way"),
            t.say(
                "Es kommt kein Bild. Laden Sie diese Seite neu, oder schicken Sie einen neuen Link.",
                "No picture comes. Reload this page, or send a new link."
            ),
            t.say("Der Bildschirm des Kunden", "The screen of the customer")
        );
        let _ = write!(
            main,
            "<section data-view=\"ended\" hidden><h1 role=\"status\">{}</h1>{}<p>{}</p><p data-given hidden>{}</p><p class=\"more\">{again}</p></section>",
            t.say("Beendet", "It is over"),
            ends.concat(),
            t.kept(),
            t.given()
        );
        let _ = write!(
            main,
            "<section data-view=\"failed\" hidden><h1 role=\"status\">{}</h1><p>{}</p><form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button type=\"button\" class=\"p\" data-again>{}</button><button name=\"action\" value=\"end:{}\" data-stop>{end}</button></form></section><section data-view=\"full\" hidden><h1 role=\"status\">{}</h1><p>{}</p></section></article><script>{OURS}</script>",
            t.say("Keine Verbindung zu Zack", "No connection to Zack"),
            t.say(
                "Diese Seite hat es sechsmal versucht. Manche Firmennetze sperren solche Verbindungen.",
                "This page tried six times. Some company networks block such connections."
            ),
            csrf(&app, &holder(&caller), PATH),
            t.say("Noch einmal versuchen", "Try again"),
            visit.id,
            t.say(
                "Vier Fenster zeigen das schon",
                "Four windows show this already"
            ),
            t.say(
                "Schließen Sie eines davon und laden Sie diese Seite neu.",
                "Close one of them, then reload this page."
            )
        );
        Ok(dressed(&app, 200, title, &t.body(""), &main, Some(OURS)))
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
