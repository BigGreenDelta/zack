//! Who may use what, until when, in one list, and every line ends with one press. What there is
//! comes from `crate::access`. This page knows no thing of its own.
use super::*;
use crate::{access, hub};
use zack_proto::{
    PassKind,
    access::{End, Receiver, Stands, Thing, Way},
};

pub(super) const PATH: &str = "/access";

pub(super) fn routes() -> Router<Arc<App>> {
    let here = || routing::get(async || redirect(PATH));
    Router::new()
        .route(PATH, routing::get(show).post(save))
        // What was a list of its own once.
        .route("/tools", here())
        .route("/computers", here())
}
fn sign_in() -> SignIn<'static> {
    SignIn {
        path: PATH,
        intro: "<h1>Sign in to see who may use what</h1>",
        front: false,
        kept: String::new(),
    }
}
/// The words above a kind of thing, and what stands there while there is none.
const KINDS: [(PassKind, &str, &str); 5] = [
    (
        PassKind::Machine,
        "Computers",
        "None yet. In a terminal on a computer that is signed in, run <code>zack computer add</code>. From then on your computers reach each other, through this server.",
    ),
    (PassKind::Screen, "Screens", ""),
    (PassKind::Service, "Services", "None is open to you."),
    (PassKind::Shelf, "Folders", ""),
    (
        PassKind::Visit,
        "Visitors",
        "Nobody shows you their screen.",
    ),
];
/// To whom. Escaped.
fn who(to: &Receiver) -> String {
    cut(&to.words(), 140)
}
/// How far a way goes and when it ends. Escaped.
fn terms(thing: &Thing, way: &Way) -> String {
    let mut all = vec![thing.may(way.level).to_owned()];
    all.extend(
        way.part
            .as_ref()
            .map(|part| format!("Only {}", cut(part, 120))),
    );
    all.push(match (way.until, way.issue) {
        (Some(until), _) => format!("Until {}", home::clock(until)),
        (None, Some(issue)) => format!("Until Z-{issue} is closed"),
        (None, None) => "Until somebody ends it".into(),
    });
    all.extend(way.used.map(|at| format!("Last used {}", home::ago(at))));
    all.join(" · ")
}
/// How a button names what it ends.
fn value(action: &str, thing: &Thing, way: Option<&Way>) -> String {
    let way = way.map_or(String::new(), |way| way.id.to_string());
    let kind = zack_core::access::wire(&thing.kind);
    format!("{action}:{kind}:{}:{way}", thing.id)
}
fn pressed(action: &str) -> Option<End> {
    let mut parts = action.splitn(4, ':');
    let what = parts.next()?;
    let end = End {
        kind: zack_core::access::unwire(parts.next()?).ok()?,
        thing: parts.next()?.parse().ok()?,
        way: match (what, parts.next()?) {
            ("end", way) => Some(way.parse().ok()?),
            ("remove", "") => None,
            _ => return None,
        },
    };
    Some(end)
}
fn block(thing: &Thing) -> String {
    let name = cut(thing.title(), 120);
    let name = match &thing.page {
        Some(page) => format!("<a href=\"{}\">{name}</a>", esc(page)),
        None => name,
    };
    let about = match thing.about.as_str() {
        "" => String::new(),
        about => format!("{} · ", cut(about, 120)),
    };
    let mut out = format!(
        "<li class=\"thing\"><p><b>{name}</b><small>{about}{}</small></p>",
        thing.says()
    );
    for way in &thing.ways {
        let end = match way.ends {
            true => format!(
                "<button name=\"action\" value=\"{}\" aria-label=\"End: {}, {}\">End</button>",
                value("end", thing, Some(way)),
                cut(thing.title(), 60),
                who(&way.to)
            ),
            false => String::new(),
        };
        let _ = write!(
            out,
            "<div><span>{}<small>{}</small></span>{end}</div>",
            who(&way.to),
            terms(thing, way)
        );
    }
    if thing.ways.is_empty() && !matches!(thing.state, Stands::Leaving) {
        out += "<div><small>Nobody may use it.</small></div>";
    }
    if thing.removable {
        let _ = write!(
            out,
            "<details><summary>Remove…</summary><p>It is signed out and no longer reaches your others. To have it back, add it again.</p><button name=\"action\" value=\"{}\">Remove {name}</button></details>",
            value("remove", thing, None)
        );
    }
    out + "</li>"
}

async fn page(app: &App, caller: &Caller) -> Result<Response, ErrorCode> {
    let all = access::all(app, caller).await?.things;
    let token = csrf(app, &holder(caller), PATH);
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← Back to home</a></p></div><section class=\"card\" id=\"access\"><h1>Access</h1><p>Who may use what, and until when. Every line ends with one press.</p><p class=\"fine\">As of {}.</p></section>",
        home::clock(Utc::now())
    );
    let mut room = Bounded::new(30_000);
    for (kind, title, none) in KINDS {
        let things: Vec<&Thing> = all.iter().filter(|thing| thing.kind == kind).collect();
        let more = match kind {
            PassKind::Service if caller.admin => offers(&things),
            PassKind::Machine if !things.is_empty() => "<p class=\"fine\">Everything between them goes through this server, which cannot read it. To add one, run <code>zack computer add</code> in a terminal on one of them.</p>".into(),
            PassKind::Visit => "<p class=\"more\"><a href=\"/help\">Help a customer</a></p>".into(),
            _ => String::new(),
        };
        if things.is_empty() && none.is_empty() {
            continue;
        }
        let mut card = format!("<section class=\"card\"><h2>{title}</h2>");
        if things.is_empty() {
            if more.is_empty() || kind != PassKind::Service {
                let _ = write!(card, "<p>{none}</p>");
            }
        } else {
            let mut rows = String::new();
            for thing in &things {
                let row = block(thing);
                if !room.push(&row) {
                    break;
                }
                rows += &row;
            }
            let _ = write!(
                card,
                "<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><ul class=\"rows ends\">{rows}</ul></form>"
            );
            if room.full {
                card += "<p>There are more. The Zack app shows all of them.</p>";
            }
        }
        main += &card;
        main += &more;
        main += "</section>";
    }
    main += "<p class=\"more\"><a href=\"/keys\">Keys</a></p>";
    let main = format!("{main}<script>{}</script>", home::FRESH);
    let mut page = layout(200, "Access", " class=\"wide\"", &main);
    page.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, home::WITH_FRESH.clone());
    Ok(page)
}
/// What an owner or admin can still connect.
fn offers(connected: &[&Thing]) -> String {
    let mut rows = String::new();
    for known in &hub::KNOWN {
        let page = format!("/tools/{}", known.slug);
        if connected.iter().all(|one| one.page.as_ref() != Some(&page)) {
            let _ = write!(
                rows,
                "<li><a href=\"{page}\"><span><b>{}</b><small>{}</small></span><span class=\"chip\">Connect</span></a></li>",
                known.name, known.about
            );
        }
    }
    let own = format!(
        "<p class=\"more\"><a href=\"{}\">Another service…</a></p>",
        tools::OWN
    );
    match rows.is_empty() {
        true => own,
        false => format!("<ul class=\"rows\">{rows}</ul>{own}"),
    }
}
async fn show(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, _) = request.into_parts();
        match person(&app, &parts).await? {
            Some(caller) => page(&app, &caller).await,
            None => Ok(sign_in().show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in().post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let what = pressed(&form.action).ok_or(ErrorCode::InvalidInput)?;
        match access::end(&app, &caller, what).await {
            // It ended by itself in between, or in another window. That is what they wanted.
            Ok(()) | Err(ErrorCode::NotFound) => Ok(redirect(PATH)),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
