//! Folders that people share with agents and colleagues: from Google Drive, by a link, or from their
//! own computer. Only the browser session of a person gets here. A folder starts open to its owner
//! alone, and only the owner decides about it.
use super::{
    google::card,
    tools::{chosen, receiver, wide},
    *,
};
use crate::{
    folders::{self, Item, Trouble, meetings},
    google::Purpose,
    hub::setup::{Mine, Somebody, mine, team},
};
use axum::extract::Query;
use zack_core::{
    rights::{Ends, Give, Given, end_pass, give_pass, given, reads, says},
    shelves::{self, Held, Meetings, Place, Shelf},
};
use zack_proto::{Level, PassKind, PassTo, mark as marks};

const PATH: &str = "/folders";
const NEW: &str = "/folders/new";
const DRIVE: &str = "/folders/drive";
const INTRO: Words = Words(|| intro(t!("files.intro_title"), t!("files.intro_text")));
/// The room for one list, in bytes.
const LIST: usize = 9_000;
/// How long access can last, in minutes. None of them is for ever.
const TIMES: [u16; 4] = [60, 24 * 60, 7 * 24 * 60, 31 * 24 * 60];
fn time(minutes: u16) -> &'static str {
    match minutes {
        60 => t!("files.hour"),
        1440 => t!("files.day"),
        10_080 => t!("files.week"),
        _ => t!("files.month"),
    }
}

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(all).post(all_post))
        .route(DRIVE, routing::get(drive))
        .route(NEW, routing::get(new).post(new_post))
        .route("/folders/{id}", routing::get(one).post(one_post))
}
fn sign_in(path: &str) -> SignIn<'_> {
    SignIn {
        path,
        intro: INTRO,
        front: false,
        kept: String::new(),
    }
}
fn path(id: Id) -> String {
    format!("{PATH}/{id}")
}
/// The logo of a service before its name, if there is one.
fn logo(name: &str) -> String {
    let mark = marks::of(name).map(|mark| mark.id);
    mark.map_or(String::new(), |id| {
        format!("<i class=\"mk mk-{id}\" aria-hidden=\"true\"></i>")
    })
}
/// Whose folder this is may be somebody else, so the text only says where it lies.
fn place(place: &Place) -> &'static str {
    match place {
        Place::Drive(_) => "Google Drive",
        Place::Link(_) => t!("files.by_link"),
        Place::Computer { .. } => t!("files.a_computer"),
    }
}
fn form(token: &str, action: &str, inner: &str) -> String {
    format!(
        "<form method=\"post\" action=\"{action}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{inner}</form>"
    )
}
fn hidden(name: &str, value: &str) -> String {
    format!(
        "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
        esc(value)
    )
}

/// What a write here needs: the workspace held still, and the hint for everybody afterwards.
struct Change {
    tx: Tx<'static>,
    workspace: Id,
    me: Id,
    connection: Id,
}
impl Change {
    async fn begin(app: &App, caller: &Caller) -> Result<Self, ErrorCode> {
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        oauth::lock_workspace(&mut tx, p.workspace).await?;
        // Read again under the lock. They may have been removed a moment ago.
        Viewer::load(&mut tx, p).await?;
        Ok(Self {
            tx,
            workspace: p.workspace,
            me: p.actor,
            connection: p.connection,
        })
    }
    async fn done(mut self, app: &App, op: &str, shelf: Id) -> Result<(), ErrorCode> {
        let (by, subject) = (Some(self.connection), [("shelf", shelf)]);
        let hint = oauth::record(&mut self.tx, self.workspace, self.me, by, op, &subject).await?;
        self.tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
        Ok(())
    }
}

// All folders

struct Everything {
    mine: Vec<Shelf>,
    given: Vec<Given>,
    others: Vec<Held>,
}
async fn everything(app: &App, caller: &Caller) -> Result<Everything, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let mine = shelves::of(&mut tx, p.workspace, p.actor).await?;
    let ids: Vec<Id> = mine.iter().map(|shelf| shelf.id).collect();
    let given = given(&mut tx, p.workspace, PassKind::Shelf, &ids).await?;
    let mut others = shelves::held(&mut tx, p.workspace, p.actor).await?;
    others.retain(|held| held.shelf.owner != p.actor);
    Ok(Everything {
        mine,
        given,
        others,
    })
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Openness {
    Me,
    /// And so many passes for others.
    Few(usize),
    Ask,
    Everyone,
}
fn openness(given: &[Given], shelf: &Shelf) -> Openness {
    let here = || given.iter().filter(|pass| pass.object.id == shelf.id);
    let all = here().filter(|pass| pass.to == PassTo::Everyone);
    let own = [PassTo::Everyone, PassTo::Person(shelf.owner)];
    let few = here().filter(|pass| !own.contains(&pass.to)).count();
    match all.map(|pass| pass.level).max() {
        None if few > 0 => Openness::Few(few),
        None => Openness::Me,
        Some(Level::Ask) => Openness::Ask,
        Some(_) => Openness::Everyone,
    }
}

async fn list_page(
    app: &App,
    caller: &Caller,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let all = everything(app, caller).await?;
    let Mine { client, signed_in } = mine(app, caller, Purpose::Files).await?;
    let token = csrf(app, &holder(caller), PATH);
    let mut main = format!(
        "<section class=\"card\">{}<h1>{}</h1><p>{}</p>",
        note(message),
        t!("files.title"),
        t!("files.about")
    );
    let mut rows = Bounded::new(LIST);
    for shelf in &all.mine {
        let chip = match openness(&all.given, shelf) {
            Openness::Me => t!("files.only_you").into(),
            Openness::Few(1) => t!("files.you_and_one").into(),
            Openness::Few(more) => t!("files.you_and_more", n = more),
            Openness::Ask => t!("files.others_ask").into(),
            Openness::Everyone => t!("hub.everyone").into(),
        };
        rows.push(&row(shelf, place(&shelf.place), &chip));
    }
    if !rows.html.is_empty() {
        let _ = write!(main, "<ul class=\"rows\">{}</ul>", rows.html);
    }
    main += "</section>";
    let mut rows = Bounded::new(LIST);
    for held in &all.others {
        let chip = match (held.level(), held.whole) {
            (Level::Ask, _) => t!("hub.may_ask_you"),
            (_, true) => t!("hub.open_to_you"),
            (_, false) => t!("files.partly_open"),
        };
        rows.push(&row(
            &held.shelf,
            &t!("files.of", who = held.shelf.of),
            chip,
        ));
    }
    if !rows.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2><ul class=\"rows\">{}</ul></section>",
            t!("files.of_others"),
            rows.html
        );
    }
    let post = |inner: &str| form(&token, PATH, inner);
    if signed_in.as_ref().is_some_and(|mine| !mine.ended) {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}{}</h2><p>{}</p><a class=\"p\" href=\"{DRIVE}\">{}</a>{}</section>",
            logo("google drive"),
            t!("files.from_drive"),
            t!("files.closed_until"),
            t!("files.choose"),
            match caller.admin {
                true => format!(
                    "<p class=\"fine\">{} <a href=\"https://console.cloud.google.com/flows/enableapi?apiid=drive.googleapis.com\" target=\"_blank\" rel=\"noreferrer\">{}</a></p>",
                    t!("files.if_refused"),
                    t!("files.drive_api")
                ),
                false => String::new(),
            }
        );
    }
    let drive = card(
        app,
        caller,
        Purpose::Files,
        client.as_deref(),
        signed_in.as_ref(),
        None,
    );
    main += &drive;
    let link = form(
        &token,
        PATH,
        &format!(
            "<label class=\"f\">{}<input class=\"t\" type=\"url\" name=\"place\" placeholder=\"https://drive.google.com/drive/folders/…\" required maxlength=\"400\"></label><button name=\"action\" value=\"link\">{}</button>",
            t!("files.link"),
            t!("files.continue")
        ),
    );
    let _ = write!(
        main,
        "<section class=\"card\"><h2>{}</h2><p>{}</p>{link}</section>\
         <section class=\"card\"><h2>{}</h2><p>{}</p><pre class=\"line\">zack share .</pre><p class=\"fine\">{}</p></section>\
         <section class=\"card\">{}</section>",
        t!("files.by_a_link"),
        t!("files.by_a_link_about"),
        t!("files.from_computer"),
        t!("files.from_computer_how"),
        t!(
            "files.from_computer_about",
            command = "<code>zack share --stop .</code>"
        ),
        post(&signed_in_as(caller))
    );
    Ok(wide(
        status,
        t!("files.title"),
        ("/", t!("hub.back_home")),
        &main,
    ))
}
fn row(shelf: &Shelf, about: &str, chip: &str) -> String {
    format!(
        "<li><a href=\"{}\"><span><b>{}</b><small>{}</small></span><span class=\"chip\">{chip}</span></a></li>",
        path(shelf.id),
        esc(&shelf.name),
        cut(about, 100)
    )
}
async fn all(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(PATH).show(&app, &parts, 200, None)),
            Some(caller) => list_page(&app, &caller, 200, None).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn all_post(State(app): AppRef, request: Request) -> Response {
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
            "link" => match folders::linked(&form.place) {
                Some(id) => Ok(redirect(&format!("{NEW}?link={id}"))),
                None => {
                    let wrong = t!("files.bad_link");
                    list_page(&app, &caller, 400, Some(wrong)).await
                }
            },
            _ => Err(ErrorCode::InvalidInput),
        }
    };
    run.await.unwrap_or_else(failed)
}

// Choosing a folder in Drive

#[derive(Deserialize, Default)]
struct Inside {
    #[serde(rename = "in")]
    folder: Option<String>,
}
async fn drive(State(app): AppRef, Query(inside): Query<Inside>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(PATH).show(&app, &parts, 200, None));
        };
        let p = caller.principal;
        let inside = inside.folder.as_deref();
        let (folder, below) = match folders::browse(&app, p.workspace, p.actor, inside).await {
            Ok(found) => found,
            Err(Trouble::Code(code)) => return Err(code),
            Err(trouble) => return list_page(&app, &caller, 200, Some(yours(&trouble))).await,
        };
        let up = match &folder {
            None => (PATH.to_owned(), t!("files.back")),
            Some(_) => (DRIVE.to_owned(), t!("files.back_drive")),
        };
        let title = folder
            .as_ref()
            .map_or("Google Drive", |folder| &folder.name);
        let mut rows = Bounded::new(2 * LIST);
        for item in &below {
            if !rows.push(&choice(item)) {
                break;
            }
        }
        let mut main = format!("<section class=\"card\"><h1>{}</h1>", cut(title, 160));
        if let Some(folder) = &folder {
            let _ = write!(
                main,
                "<a class=\"p\" href=\"{NEW}?drive={}\">{}</a>",
                esc(&folder.id),
                t!("files.share_this")
            );
        }
        let _ = match rows.html.is_empty() {
            true => write!(main, "<p>{}</p>", t!("files.no_folder")),
            false => write!(main, "<ul class=\"rows\">{}</ul>", rows.html),
        };
        if rows.full {
            let more = t!("files.more_folders");
            main += &format!("<p class=\"fine\">{more}</p>");
        }
        main += "</section>";
        Ok(wide(200, t!("files.choose"), (&up.0, up.1), &main))
    };
    run.await.unwrap_or_else(failed)
}
fn choice(item: &Item) -> String {
    let of = match &item.owner {
        Some(owner) => format!(
            "<small>{}</small>",
            t!("files.shared_by", who = cut(owner, 100))
        ),
        None => String::new(),
    };
    format!(
        "<li><a href=\"{DRIVE}?in={}\"><span><b>{}</b>{of}</span><span class=\"chip\">{}</span></a></li>",
        esc(&item.id),
        cut(&item.name, 160),
        t!("files.open")
    )
}
/// For the person whose sign-in it is.
fn yours(trouble: &Trouble) -> &'static str {
    match trouble {
        Trouble::SignIn => t!("files.sign_in_first"),
        Trouble::Gone => t!("files.not_there"),
        Trouble::Refused => {
            t!("files.google_refused")
        }
        Trouble::NoAgents => t!("files.no_agents"),
        Trouble::Unshared => t!("files.not_shared"),
        Trouble::Folder => t!("files.is_folder"),
        Trouble::Off => t!("files.off"),
        _ => t!("hub.google_away"),
    }
}

// A new folder

/// What is shared stands in the address, so the sign-in keeps it.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Asked {
    drive: Option<String>,
    link: Option<String>,
    connection: Option<Id>,
    folder: Option<String>,
    name: Option<String>,
}
/// Where it is, what it is called there, and what to say about it.
struct Found {
    place: Place,
    name: String,
    about: String,
}
/// Looks at the place itself. Nobody shares what they cannot open.
async fn found(app: &Arc<App>, caller: &Caller, asked: &Asked) -> Result<Found, Trouble> {
    let p = caller.principal;
    if let Some(id) = &asked.drive {
        let (folder, _) = folders::browse(app, p.workspace, p.actor, Some(id)).await?;
        let folder = folder.ok_or(Trouble::Gone)?;
        return Ok(Found {
            about: match &folder.owner {
                Some(owner) => t!("files.drive_of", owner = owner),
                None => t!("files.drive_yours").into(),
            },
            place: Place::Drive(folder.id),
            name: folder.name,
        });
    }
    if let Some(id) = &asked.link {
        let (name, _) = folders::open_link(app, id).await?;
        return Ok(Found {
            place: Place::Link(id.clone()),
            name,
            about: t!("files.drive_link").into(),
        });
    }
    let (Some(connection), Some(folder)) = (asked.connection, &asked.folder) else {
        return Err(Trouble::Gone);
    };
    if !full_path(folder) {
        return Err(Trouble::Code(ErrorCode::InvalidInput));
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    // The computer has to be this person's own, over an agent of theirs that works there.
    let computer: Option<String> = sqlx::query_scalar(
        "SELECT coalesce(c.host,c.device_label) FROM connections c
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
         WHERE c.workspace_id=$1 AND c.id=$3 AND a.owner_id=$2 AND a.kind='agent' AND a.enabled
           AND a.archived_at IS NULL AND c.revoked_at IS NULL AND c.archived_at IS NULL",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(connection)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let computer = computer.ok_or(Trouble::Gone)?;
    let last = folder.rsplit(['/', '\\']).find(|part| !part.is_empty());
    Ok(Found {
        name: asked
            .name
            .clone()
            .or_else(|| last.map(str::to_owned))
            .unwrap_or_default(),
        about: t!("files.on_computer", folder = folder, computer = computer),
        place: Place::Computer {
            connection,
            path: folder.clone(),
        },
    })
}
/// A full path of which a person sees everything.
fn full_path(folder: &str) -> bool {
    let bytes = folder.as_bytes();
    let drive = bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    (folder.starts_with('/') || drive)
        && (2..=1024).contains(&folder.len())
        && !folder.split(['/', '\\']).any(|part| part == "..")
        && crate::spelled(folder) == folder
        && !folder.chars().any(char::is_control)
}
fn new_page(
    app: &App,
    caller: &Caller,
    found: &Found,
    name: &str,
    message: Option<&str>,
) -> Response {
    let mut fields = String::new();
    match &found.place {
        Place::Drive(id) => fields += &hidden("place", &format!("drive:{id}")),
        Place::Link(id) => fields += &hidden("place", &format!("link:{id}")),
        Place::Computer { connection, path } => {
            fields += &hidden("connection", &connection.to_string());
            fields += &hidden("folder", path);
        }
    }
    let name: String = name.chars().take(80).collect();
    let inner = format!(
        "{fields}<label class=\"f\">{}<input class=\"t\" name=\"name\" required maxlength=\"80\" value=\"{}\"></label><p class=\"fine\">{}</p><button class=\"p\" name=\"action\" value=\"add\">{}</button>",
        t!("files.name_seen"),
        esc(&name),
        t!("files.starts_closed"),
        t!("files.add")
    );

    let main = format!(
        "<article class=\"card\">{}<h1>{}</h1><p><b>{}</b></p><p>{}</p>{}</article>",
        note(message),
        t!("files.add_this"),
        cut(&found.name, 160),
        cut(&found.about, 1200),
        form(&csrf(app, &holder(caller), NEW), NEW, &inner)
    );
    wide(200, t!("files.add_title"), (PATH, t!("files.back")), &main)
}
async fn new(State(app): AppRef, Query(asked): Query<Asked>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let here = parts.uri.path_and_query().map_or(NEW, |path| path.as_str());
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(here).show(&app, &parts, 200, None));
        };
        match found(&app, &caller, &asked).await {
            Ok(found) => Ok(new_page(&app, &caller, &found, &found.name, None)),
            Err(Trouble::Code(code)) => Err(code),
            Err(trouble) => list_page(&app, &caller, 200, Some(yours(&trouble))).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn new_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let here = parts.uri.path_and_query().map_or(NEW, |path| path.as_str());
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(here).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), NEW, &form.csrf) || form.action != "add" {
            return Err(ErrorCode::Forbidden);
        }
        let mut asked = Asked::default();
        match form.place.split_once(':') {
            Some(("drive", id)) => asked.drive = Some(id.into()),
            Some(("link", id)) => asked.link = Some(id.into()),
            _ => {
                asked.connection = form.connection;
                asked.folder = Some(form.folder.clone());
            }
        }
        // Read again. A form is only what a browser says.
        let found = match found(&app, &caller, &asked).await {
            Ok(found) => found,
            Err(Trouble::Code(code)) => return Err(code),
            Err(trouble) => {
                return list_page(&app, &caller, 200, Some(yours(&trouble))).await;
            }
        };
        let mut change = Change::begin(&app, &caller).await?;
        let (workspace, me) = (change.workspace, change.me);
        let added = shelves::add(&mut change.tx, workspace, me, &form.name, &found.place).await;
        let said = match added {
            Ok(id) => {
                change.done(&app, "shelf.add", id).await?;
                return Ok(redirect(&path(id)));
            }
            Err(ErrorCode::IdempotencyConflict) => t!("files.name_taken"),
            Err(ErrorCode::InvalidInput) => t!("files.name_long"),
            Err(code) => return Err(code),
        };
        Ok(new_page(&app, &caller, &found, &form.name, Some(said)))
    };
    run.await.unwrap_or_else(failed)
}

// One folder

struct Shown {
    shelf: Shelf,
    given: Vec<Given>,
    team: Vec<Somebody>,
    reads: Vec<shelves::Read>,
    projects: Vec<(Id, String)>,
}
async fn load(app: &App, caller: &Caller, shelf: Shelf) -> Result<Shown, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let projects = sqlx::query_as(
        "SELECT id,name FROM projects WHERE workspace_id=$1 AND archived_at IS NULL ORDER BY lower(name),id LIMIT 200",
    )
    .bind(p.workspace)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    Ok(Shown {
        given: given(&mut tx, p.workspace, PassKind::Shelf, &[shelf.id]).await?,
        team: team(&mut tx, p.workspace, p.actor).await?,
        reads: shelves::reads(&mut tx, p.workspace, shelf.id).await?,
        projects,
        shelf,
    })
}
fn when(at: Time) -> String {
    format!(
        "{}, {}",
        worded(&at.format("%b %-d").to_string()),
        at.format("%H:%M UTC")
    )
}
/// The page for its owner.
fn owner_page(app: &App, caller: &Caller, shown: &Shown, message: Option<&str>) -> Response {
    let me = caller.principal.actor;
    let shelf = &shown.shelf;
    let here = path(shelf.id);
    let token = csrf(app, &holder(caller), &here);
    let post = |inner: &str| form(&token, &here, inner);
    let on = match &shelf.place {
        Place::Computer { connection, .. } if !app.folders.on(*connection) => {
            let off = t!("files.computer_off");
            format!("<p class=\"fine\">{off}</p>")
        }
        _ => String::new(),
    };
    let mut main = format!(
        "<section class=\"card\">{}<h1>{}</h1><p>{}</p>{on}<h2>{}</h2>",
        note(message),
        esc(&shelf.name),
        place(&shelf.place),
        t!("files.who")
    );
    let now = openness(&shown.given, shelf);
    let choice = |state, action: &str, title: &str, about: &str| {
        let button = match now == state {
            true => format!("<span class=\"chip\">{}</span>", t!("files.now")),
            false => post(&format!(
                "<button name=\"action\" value=\"{action}\">{}</button>",
                t!("files.pick")
            )),
        };
        format!("<li><div><span><b>{title}</b><small>{about}</small></span>{button}</div></li>")
    };
    let _ = write!(
        main,
        "<ul class=\"rows\">{}{}{}</ul></section>",
        choice(
            Openness::Me,
            "me",
            t!("files.only_me"),
            t!("files.only_me_about")
        ),
        choice(
            Openness::Ask,
            "asks",
            t!("files.may_ask"),
            t!("files.may_ask_about")
        ),
        choice(
            Openness::Everyone,
            "everyone",
            t!("files.everyone"),
            t!("files.everyone_about")
        )
    );
    // Whoever has access besides that. The owner has it as long as the folder is here.
    let mut rows = Bounded::new(LIST);
    for pass in &shown.given {
        if pass.to == PassTo::Everyone || matches!(pass.to, PassTo::Person(id) if id == me) {
            continue;
        }
        let what = match (&pass.scope, pass.level) {
            (_, Level::Ask) => t!("hub.may_ask"),
            (Some(_), _) => t!("files.reads_picked"),
            (None, _) => t!("files.reads_all"),
        };
        let until = pass
            .until
            .map_or(String::new(), |until| t!("files.until", when = when(until)));
        let row = format!(
            "<li><div><span><b>{}</b><small>{what}{until}</small></span>{}</div></li>",
            esc(&receiver(&shown.team, me, &pass.to)),
            post(&format!(
                "{}<button name=\"action\" value=\"end\">{}</button>",
                hidden("value", &pass.id.to_string()),
                t!("hub.end")
            ))
        );
        if !rows.push(&row) {
            break;
        }
    }
    let mut people = Bounded::new(LIST);
    for one in shown.team.iter().filter(|one| one.id != me) {
        let (kind, to) = match one.human {
            true => ("person", PassTo::Person(one.id)),
            false => ("agent", PassTo::Agent(one.id)),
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
    let list = match rows.html.is_empty() {
        true => String::new(),
        false => format!("<ul class=\"rows\">{}</ul>", rows.html),
    };
    if !people.html.is_empty() {
        let times = TIMES.map(|minutes| {
            let name = time(minutes);
            let day = if minutes == 24 * 60 { " selected" } else { "" };
            format!("<option value=\"{minutes}\"{day}>{name}</option>")
        });
        let give = format!(
            "<label class=\"f\">{}<select class=\"t\" name=\"role\">{}</select></label><label class=\"f\">{}<select class=\"t\" name=\"minutes\">{}</select></label><button class=\"p\" name=\"action\" value=\"give\">{}</button>",
            t!("files.whom"),
            people.html,
            t!("hub.how_long"),
            times.concat(),
            t!("files.give_whole")
        );
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2>{list}<details><summary>{}</summary>{}</details></section>",
            t!("hub.access"),
            t!("hub.give"),
            post(&give)
        );
    }
    if matches!(shelf.place, Place::Drive(_)) {
        main += &meetings_card(shown, &post);
    }
    let mut rows = Bounded::new(LIST);
    for read in &shown.reads {
        let who = match &read.of {
            Some(of) => t!(
                "hub.agent_of",
                who = short(&read.who, 60),
                of = short(of, 60)
            ),
            None => short(&read.who, 60),
        };
        let row = format!(
            "<li><div><span><b>{}</b><small>{}</small></span><small>{}</small></div></li>",
            cut(&read.file, 160),
            esc(&who),
            when(read.at)
        );
        if !rows.push(&row) {
            break;
        }
    }
    let _ = write!(
        main,
        "<section class=\"card\"><h2>{}</h2>{}</section>",
        t!("files.was_read"),
        match rows.html.is_empty() {
            true => format!("<p>{}</p>", t!("files.nothing_read")),
            false => format!("<ul class=\"rows\">{}</ul>", rows.html),
        }
    );
    let _ = write!(
        main,
        "<section class=\"card\"><details><summary>{}</summary><p>{}</p>{}</details></section>",
        t!("files.stop_it"),
        t!("files.stop_about"),
        post(&format!(
            "<button class=\"p\" name=\"action\" value=\"stop\">{}</button>",
            t!("files.stop")
        ))
    );
    wide(200, &shelf.name, (PATH, t!("files.back")), &main)
}
fn meetings_card(shown: &Shown, post: &dyn Fn(&str) -> String) -> String {
    let to = shown.shelf.meetings.map(|(to, _)| to);
    let chosen = |on: bool| if on { " selected" } else { "" };
    let mut options = Bounded::new(LIST);
    for (id, name) in &shown.projects {
        let on = to == Some(Meetings::Project(*id));
        options.push(&format!(
            "<option value=\"{id}\"{}>{}</option>",
            chosen(on),
            t!("files.in_project", project = cut(name, 100))
        ));
    }
    let inner = format!(
        "<label class=\"f\">{}<select class=\"t\" name=\"project\"><option value=\"\">{}</option><option value=\"me\"{}>{}</option>{}</select></label><button name=\"action\" value=\"meetings\">{}</button>",
        t!("files.meetings_pages"),
        t!("hub.card_no"),
        chosen(to == Some(Meetings::Me)),
        t!("files.for_me"),
        options.html,
        t!("hub.save")
    );
    format!(
        "<section class=\"card\"><h2>{}{}</h2><p>{}</p>{}</section>",
        logo("google meet"),
        t!("files.meetings"),
        t!("files.meetings_about"),
        post(&inner)
    )
}
/// The page for everybody else who knows of it.
fn other_page(held: &Held) -> Response {
    let Shelf { name, of, .. } = &held.shelf;
    let what = match (held.level(), held.whole) {
        (Level::Ask, _) => t!("files.not_open", who = esc(of)),
        (_, true) => t!("files.all_open").into(),
        (_, false) => t!("files.part_open", who = esc(of)),
    };
    let main = format!(
        "<article class=\"card\"><h1>{}</h1><p>{}</p><p>{what}</p></article>",
        esc(name),
        t!("files.folder_of", who = esc(of))
    );
    wide(200, name, (PATH, t!("files.back")), &main)
}
async fn shown(
    app: &App,
    caller: &Caller,
    id: Id,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let shelf = shelves::one(&mut tx, p.workspace, id).await?;
    let held = shelves::held(&mut tx, p.workspace, p.actor).await?;
    drop(tx);
    if let Some(shelf) = shelf.filter(|shelf| shelf.owner == p.actor) {
        let shown = load(app, caller, shelf).await?;
        return Ok(owner_page(app, caller, &shown, message));
    }
    let held = held.iter().find(|held| held.shelf.id == id);
    held.map(other_page).ok_or(ErrorCode::NotFound)
}
async fn one(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        match person(&app, &parts).await? {
            None => Ok(sign_in(&path(id)).show(&app, &parts, 200, None)),
            Some(caller) => shown(&app, &caller, id, None).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn one_post(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let run = async {
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let here = path(id);
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&here).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), &here, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let mut change = Change::begin(&app, &caller).await?;
        let (workspace, me) = (change.workspace, change.me);
        let shelf = shelves::one(&mut change.tx, workspace, id).await?;
        let shelf = shelf
            .filter(|shelf| shelf.owner == me)
            .ok_or(ErrorCode::NotFound)?;
        let all = given(&mut change.tx, workspace, PassKind::Shelf, &[id]).await?;
        let op = match form.action.as_str() {
            action @ ("me" | "asks" | "everyone") => {
                // "Only me" is true for everybody, also for those who got something before.
                let ends = |to: &PassTo| match action {
                    "me" => *to != PassTo::Person(me),
                    _ => *to == PassTo::Everyone,
                };
                for pass in all.iter().filter(|pass| ends(&pass.to)) {
                    end_pass(&mut change.tx, workspace, me, pass.id).await?;
                }
                let level = match action {
                    "asks" => Some(Level::Ask),
                    "everyone" => Some(Level::Look),
                    _ => None,
                };
                if let Some(level) = level {
                    let decision = match level {
                        Level::Ask => {
                            let folder = format!("the folder {}", shelf.name);
                            says("Everyone here", &folder, level, Ends::Never)
                        }
                        _ => reads("Everyone here", &shelf.name, &[], None),
                    };
                    let give = to_all(&shelf, level, &decision);
                    give_pass(&mut change.tx, workspace, me, give).await?;
                }
                "shelf.open"
            }
            "give" => {
                let to = chosen(&form.role);
                let to = to.filter(|to| matches!(to, PassTo::Person(_) | PassTo::Agent(_)));
                let to = to.ok_or(ErrorCode::InvalidInput)?;
                let minutes = form.minutes.unwrap_or_default();
                if !TIMES.contains(&minutes) {
                    return Err(ErrorCode::InvalidInput);
                }
                let until = Utc::now() + TimeDelta::minutes(minutes.into());
                let team = team(&mut change.tx, workspace, me).await?;
                let who = receiver(&team, me, &to);
                let give = Give {
                    to,
                    until: Some(until),
                    ..to_all(&shelf, Level::Look, "")
                };
                let decision = reads(&who, &shelf.name, &[], Some(until));
                let give = Give {
                    decision: &decision,
                    ..give
                };
                give_pass(&mut change.tx, workspace, me, give).await?;
                "shelf.give"
            }
            "end" => {
                let value = form.value.as_ref().map_or("", |value| value.expose());
                let pass = value.parse::<Id>().map_err(|_| ErrorCode::InvalidInput)?;
                // Only of this folder, and never the owner's own.
                let own = |to: &PassTo| *to == PassTo::Person(me);
                if !all.iter().any(|one| one.id == pass && !own(&one.to)) {
                    return Ok(redirect(&here));
                }
                end_pass(&mut change.tx, workspace, me, pass).await?;
                "shelf.end"
            }
            "meetings" if matches!(shelf.place, Place::Drive(_)) => {
                let to = match form.project.as_str() {
                    "" => None,
                    "me" => Some(Meetings::Me),
                    project => {
                        let project: Id = project.parse().map_err(|_| ErrorCode::InvalidInput)?;
                        let there: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT FROM projects WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL)",
                        )
                        .bind(workspace)
                        .bind(project)
                        .fetch_one(&mut *change.tx)
                        .await
                        .map_err(db)?;
                        if !there {
                            return Err(ErrorCode::NotFound);
                        }
                        Some(Meetings::Project(project))
                    }
                };
                shelves::send_meetings(&mut change.tx, workspace, id, to).await?;
                change.done(&app, "shelf.meetings", id).await?;
                if to.is_some() {
                    let app = app.clone();
                    tokio::spawn(async move { meetings::look(&app, workspace).await });
                }
                return Ok(redirect(&here));
            }
            "stop" => {
                shelves::close(&mut change.tx, workspace, id).await?;
                change.done(&app, "shelf.stop", id).await?;
                return Ok(redirect(PATH));
            }
            _ => return Err(ErrorCode::InvalidInput),
        };
        change.done(&app, op, id).await?;
        Ok(redirect(&here))
    };
    run.await.unwrap_or_else(failed)
}
fn to_all<'a>(shelf: &Shelf, level: Level, decision: &'a str) -> Give<'a> {
    Give {
        object: shelf.object(),
        scope: None,
        to: PassTo::Everyone,
        level,
        until: None,
        issue: None,
        parent: None,
        decision,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_a_computer_has_a_full_path() {
        for fine in ["/home/a/Contracts", "C:\\Users\\a\\Contracts"] {
            assert!(full_path(fine), "{fine}");
        }
        for bad in [
            "",
            "/",
            "C:\\",
            "Contracts",
            "/a/../b",
            "/a\u{202e}b",
            "/a\nb",
            "\\\\host\\x",
        ] {
            assert!(!full_path(bad), "{bad:?}");
        }
    }
}
