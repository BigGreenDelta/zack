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
        .route("/help/{id}", routing::get(ours).post(sign_in_at))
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

// What both sides read

/// The only thing that both sides are promised about their pictures, and what it does not cover.
fn kept() -> &'static str {
    t!("visit.zack_does_not_save_screen_pictures")
}
fn given() -> &'static str {
    t!("visit.pictures_that_the_ai_assistant_received")
}
/// How a stored end reads.
fn ending(by: &str) -> &'static str {
    match by {
        "customer" => t!("visit.the_customer_ended_it"),
        "helper" => t!("visit.we_ended_it"),
        "time" => t!("visit.the_time_was_over"),
        "lost" => t!("visit.the_connection_was_lost"),
        "blank" => t!("visit.the_browser_gave_no_picture"),
        _ => t!("visit.the_server_restarted"),
    }
}

// The person outside

fn gone() -> String {
    format!(
        "<h1>{}</h1><p>{}</p>",
        t!("visit.this_link_no_longer_works"),
        t!("visit.it_works_for_15_minutes_and")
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
    if auth::throttle(&app, &parts, "code", 120).is_err() {
        return failed(ErrorCode::RateLimited);
    }
    let title = t!("visit.show_your_screen");
    if let Some(visit) = app.help.invited(&code)
        && desk::still_ours(&app, &visit).await
    {
        let main = guest(&app, &visit);
        return dressed(&app, 200, title, " class=\"guest\"", &main, Some(GUEST));
    }
    let main = format!("<article class=\"card\">{}</article>", gone());
    dressed(&app, 404, title, " class=\"guest\"", &main, None)
}
fn guest(app: &App, visit: &Visit) -> String {
    let name = cut(visit.helper(), 80);
    let address = format!("{}/{}", esc(host(app)), visit.code);
    let mut out = format!(
        "<article class=\"card\" data-code=\"{}\" data-socket=\"{}/api/v1/help/show\" data-many=\"{}\" data-one=\"{}\" data-gave=\"{}\">",
        visit.code,
        sockets(app),
        t!("visit.minutes_left"),
        t!("visit.1_minute_left"),
        t!("visit.picture_sent_to_the_ai_assistant")
    );
    // Before anything is shown.
    let agents = |field: &str| {
        let text = t!("visit.an_ai_assistant_may_look_too");
        let label = format!(
            "<label class=\"c\"><input type=\"checkbox\" autocomplete=\"off\" data-{field}><span>{text}</span></label>"
        );
        if visit.asks { label } else { String::new() }
    };
    let hints = [
        ("none", t!("visit.nothing_was_shown_try_again")),
        ("mac", t!("visit.your_mac_does_not_allow_this")),
        ("failed", t!("visit.nothing_was_shown_the_connection_did")),
        ("full", t!("visit.too_many_people_are_showing_their")),
    ];
    let hints = hints.map(|(name, text)| {
        format!("<div class=\"note\" role=\"alert\" data-hint=\"{name}\" hidden>{text}</div>")
    });
    // The name of the company is what somebody typed. The address is not.
    let company = visit.company.as_ref().map_or(String::new(), |company| {
        format!(
            "<dt>{}</dt><dd><b>{}</b></dd>",
            t!("visit.company_as_states_it", name = name),
            cut(company, 80)
        )
    });
    let _ = write!(
        out,
        "<section data-view=\"ask\" hidden>{}<h1>{}</h1><dl>{company}<dt>{}</dt><dd><b>{}</b></dd></dl><p>{}</p>{}<button class=\"p\" data-minutes=\"{}\">{}</button><button data-minutes=\"{}\">{}</button><p class=\"warn\">{}</p></section>",
        hints.concat(),
        t!("visit.would_like_to_see_your_screen", name = name),
        t!("visit.real_address_of_this_page"),
        esc(host(app)),
        t!("visit.only_looking_nobody_can_click_or"),
        agents("agents"),
        MINUTES[0],
        t!("visit.show_my_screen_30_minutes"),
        MINUTES[1],
        t!("visit.show_my_screen_1_hour"),
        t!("visit.does_this_address_not_belong_to"),
    );
    for (view, title, text) in [
        (
            "choose",
            t!("visit.choose_what_to_show"),
            t!("visit.your_browser_asks_now_choose_your"),
        ),
        (
            "joining",
            t!("visit.one_moment"),
            t!("visit.the_connection_is_being_made"),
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
        t!("visit.sees_your_screen", name = name),
        t!("visit.connected"),
        t!("visit.nobody_is_looking_right_now"),
        t!("visit.the_connection_broke_off_zack_keeps"),
        t!("visit.now_go_to_your_program_and"),
        agents("still"),
        t!("visit.end"),
        t!("visit.30_minutes_longer"),
    );
    let broken = t!("visit.the_connection_broke_off");
    let reasons = [
        (By::Helper, t!("visit.ended_it", name = name)),
        (By::Time, t!("visit.the_time_is_over").into()),
        (By::Lost, broken.into()),
        (By::Server, broken.into()),
        (
            By::Blank,
            t!("visit.your_browser_gave_no_picture_ask").into(),
        ),
    ];
    let reasons = reasons.map(|(by, why)| format!("<p data-by=\"{}\" hidden>{why}</p>", by.word()));
    let _ = write!(
        out,
        "<section data-view=\"ended\" hidden><h1 role=\"status\">{}</h1>{}<p>{} {}</p><p data-given hidden>{}</p></section><section data-view=\"gone\" hidden>{}</section>",
        t!("visit.it_is_over_nobody_sees_your"),
        reasons.concat(),
        kept(),
        t!("visit.you_can_close_this_page"),
        given(),
        gone()
    );
    // The last one stands there from the start. A browser that is too old to read the script shows it.
    for (view, hidden, title, text) in [
        (
            "phone",
            " hidden",
            t!("visit.open_this_on_the_computer"),
            t!("visit.a_phone_or_tablet_cannot_show"),
        ),
        (
            "browser",
            "",
            t!("visit.it_does_not_work_in_this"),
            t!("visit.open_this_address_in_an_up"),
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
    SignIn {
        path: parts.uri.path_and_query().map_or(PATH, |p| p.as_str()),
        intro: Words(|| format!("<h1>{}</h1>", t!("visit.sign_in_to_help_a_customer"))),
        front: false,
        kept: String::new(),
    }
}
/// The page of a visit has no form of its own but this one.
async fn sign_in_at(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        if person(&app, &parts).await?.is_none() {
            return Ok(sign_in(&parts).post(&app, &parts, &form).await);
        }
        Ok(redirect(&format!("{PATH}/{id}")))
    };
    run.await.unwrap_or_else(failed)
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
        t!("visit.your_company_as_the_customer_reads"),
        cut(company.as_deref().unwrap_or_default(), 80)
    );
    let read = match &company {
        Some(company) => t!(
            "visit.the_customer_reads",
            name = format!("{}, {}", cut(&caller.name, 80), cut(company, 80))
        ),
        None => t!(
            "visit.the_customer_reads_an_owner_or",
            name = cut(&caller.name, 80)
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
                t!("visit.change_it_for_everybody")
            ),
        ),
        (_, false) => (String::new(), format!("<p class=\"fine\">{read}</p>")),
    };
    let whom = contact.map_or(String::new(), |(_, name)| {
        let name = format!("<b>{}</b>", cut(&name, 180));
        format!("<p>{}</p>", t!("visit.for", name = name))
    });
    let title = t!("visit.help_a_customer");
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← {}</a></p></div><section class=\"card\">{}<h1>{title}</h1>{whom}<p>{}</p>{form}{ask}<label class=\"c\"><input type=\"checkbox\" name=\"told\" value=\"agents\"><span>{}</span></label><button class=\"p\" name=\"action\" value=\"make\">{}</button></form>{change}</section>",
        t!("visit.back_to_home"),
        note(message),
        t!("visit.they_open_a_link_and_show"),
        t!("visit.my_ai_agents_may_look_too"),
        t!("visit.create_link")
    );
    let mut open = String::new();
    for visit in app.help.of(p) {
        let what = match visit.state().stage {
            Stage::Invited => t!("visit.waits_for_the_customer"),
            Stage::Live => t!("visit.shows_the_screen_now"),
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
            t!("visit.end")
        );
    }
    if !open.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2><form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><ul class=\"rows ends\">{open}</ul></form></section>",
            t!("visit.open_now"),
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
            t!("visit.an_ai_agent_was_allowed")
        } else {
            ""
        };
        let nobody = t!("visit.without_a_contact");
        past.push(&format!(
            "<li><div><span><b>{}</b><small>{}, {} min, {}{agents}</small></span></div></li>",
            cut(name.unwrap_or(nobody), 120),
            home::ago(row.get("created_at")),
            row.get::<i32, _>("minutes").max(1),
            ending(row.get("ended_by"))
        ));
    }
    if !rows.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2><ul class=\"rows\">{}</ul></section>",
            t!("visit.before"),
            past.html
        );
    }
    Ok(layout(status, title, " class=\"wide\"", &main))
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
        let again =
            async |status, text| first_page(&app, &caller, contact, status, Some(text)).await;
        let change = form.action == "company";
        if change && !caller.admin {
            return Err(ErrorCode::Forbidden);
        }
        let first = caller.admin && desk::company(&app, caller.principal).await?.is_none();
        if change || first {
            let company = form.name.trim();
            if company.is_empty() || company.chars().count() > 80 || crate::deceives(company) {
                let text = t!("visit.write_the_name_of_your_company");
                return again(400, text).await;
            }
            desk::call_us(&app, &caller, company, !change).await?;
        }
        if change {
            return Ok(redirect(&path_for(contact)));
        }
        if auth::throttle(&app, &parts, "help-make", 60).is_err() {
            let text = t!("visit.these_were_many_links_in_a");
            return again(429, text).await;
        }
        let asks = form.told.as_deref() == Some("agents");
        match desk::invite(&app, &caller, contact, asks).await {
            Ok(visit) => Ok(redirect(&format!("{PATH}/{}", visit.id))),
            Err(ErrorCode::RateLimited) => {
                let text = t!("visit.ten_links_are_open_end_one");
                again(429, text).await
            }
            Err(ErrorCode::TooLarge) => {
                let text = t!("visit.too_many_links_are_open_on");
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
        let title = t!("visit.help_a_customer");
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).show(&app, &parts, 200, None));
        };
        let Some(visit) = app.help.one(caller.principal, id) else {
            let over = t!("visit.this_is_over");
            let main = format!(
                "<article class=\"card\"><h1>{over}</h1><p class=\"more\"><a href=\"{PATH}\">{title}</a></p></article>"
            );
            return Ok(layout(404, over, "", &main));
        };
        let whom = visit.contact.as_ref().map_or_else(
            || t!("visit.the_customer").into(),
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
            let why = ending(by.word());
            let why = t!("visit.because", name = why);
            format!("<p data-by=\"{}\" hidden>{why}</p>", by.word())
        });
        let again = path_for(visit.contact.as_ref().map(|c| c.0));
        let again = format!("<a href=\"{again}\">{}</a>", t!("visit.new_link"));
        let end = t!("visit.end");
        let mut main = format!(
            "<article class=\"card\" data-socket=\"{}/api/v1/help/{}/watch\" data-copied=\"{}\" data-rest=\"{}\" data-real=\"{}\" data-fit=\"{}\"><div class=\"note\" role=\"status\" data-away hidden>{}</div>",
            sockets(&app),
            visit.id,
            t!("visit.link_copied"),
            t!("visit.min_left"),
            t!("visit.actual_size"),
            t!("visit.fit"),
            t!("visit.connecting_again")
        );
        let _ = write!(
            main,
            "<section data-view=\"invited\"><h1>{}</h1><p>{}</p><pre class=\"line\" data-link>{}</pre><button class=\"p\" data-copy hidden>{}</button><p class=\"fine\" data-keys hidden>{}</p><div class=\"say\"><p>{}</p><p class=\"code\">{}/{}</p></div>{}<p class=\"fine\">{} <span data-left></span></p></section>",
            t!("visit.send_this_link"),
            t!("visit.opens_it_on_a_computer_and", name = whom),
            esc(&link),
            t!("visit.copy_link"),
            t!("visit.your_browser_does_not_allow_copying"),
            t!("visit.on_a_call_type_this_whole"),
            esc(host(&app)),
            visit.code,
            qr(&link, t!("visit.the_link_as_a_qr_code")),
            t!("visit.works_on_one_computer")
        );
        let _ = write!(
            main,
            "<section data-view=\"live\" hidden><div class=\"bar\"><p><b>{whom}</b> <span data-left></span> <span class=\"chip\" data-agents hidden>{}</span></p><button data-size hidden>{}</button><button data-end>{end}</button></div><p data-gap role=\"status\" hidden>{}</p><p data-wait role=\"status\">{}</p><p data-late role=\"status\" hidden>{} {again}</p><div class=\"seen\"><canvas hidden width=\"1\" height=\"1\" aria-label=\"{}\"></canvas></div></section>",
            t!("visit.ai_agents_may_look"),
            t!("visit.actual_size"),
            t!("visit.the_connection_to_the_customer_broke"),
            t!("visit.the_picture_is_on_its_way"),
            t!("visit.no_picture_comes_reload_this_page"),
            t!("visit.the_screen_of_the_customer")
        );
        let _ = write!(
            main,
            "<section data-view=\"ended\" hidden><h1 role=\"status\">{}</h1>{}<p>{}</p><p data-given hidden>{}</p><p class=\"more\">{again}</p></section>",
            t!("visit.it_is_over"),
            ends.concat(),
            kept(),
            given()
        );
        let _ = write!(
            main,
            "<section data-view=\"failed\" hidden><h1 role=\"status\">{}</h1><p>{}</p><form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button type=\"button\" class=\"p\" data-again>{}</button><button name=\"action\" value=\"end:{}\" data-stop>{end}</button></form></section><section data-view=\"full\" hidden><h1 role=\"status\">{}</h1><p>{}</p></section></article><script>{OURS}</script>",
            t!("visit.no_connection_to_zack"),
            t!("visit.this_page_tried_six_times_some"),
            csrf(&app, &holder(&caller), PATH),
            t!("visit.try_again"),
            visit.id,
            t!("visit.four_windows_show_this_already"),
            t!("visit.close_one_of_them_then_reload")
        );
        Ok(dressed(&app, 200, title, "", &main, Some(OURS)))
    };
    run.await.unwrap_or_else(failed)
}
