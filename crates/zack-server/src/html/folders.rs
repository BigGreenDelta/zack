//! Folders that people share with agents and colleagues: from Google Drive, by a link, or from their
//! own computer. Only the browser session of a person gets here. A folder starts open to its owner
//! alone, and only the owner decides about it.
use super::{
    tools::{chosen, onward, receiver, wide},
    *,
};
use crate::{
    files::{self, Item, Trouble, meetings},
    hub::{
        google::{self, Refused, Stand},
        setup::{Somebody, team},
    },
};
use axum::extract::Query;
use zack_core::{
    rights::{Give, Given, end_pass, give_pass, given, reads},
    shelves::{self, Held, Meetings, Place, Shelf},
};
use zack_proto::{Level, PassKind, PassTo, mark as marks};

const PATH: &str = "/folders";
const NEW: &str = "/folders/new";
const DRIVE: &str = "/folders/drive";
const INTRO: &str =
    "<h1>Sign in to see the folders</h1><p>Folders are shared from the browser only.</p>";
/// The room for one list, in bytes.
const LIST: usize = 9_000;
/// How long access can last, in minutes. None of them is for ever.
const TIMES: [(u16, &str); 4] = [
    (60, "1 hour"),
    (24 * 60, "1 day"),
    (7 * 24 * 60, "1 week"),
    (31 * 24 * 60, "1 month"),
];

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(all).post(all_post))
        .route(DRIVE, routing::get(drive))
        .route(NEW, routing::get(new).post(new_post))
        .route("/folders/{id}", routing::get(one).post(one_post))
        .route(google::CALLBACK, routing::get(back))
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
        Place::Link(_) => "Google Drive, by a shared link",
        Place::Computer { .. } => "A computer",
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
    Ask,
    Everyone,
}
fn openness(given: &[Given], shelf: Id) -> Openness {
    let all = given
        .iter()
        .filter(|pass| pass.object.id == shelf && pass.to == PassTo::Everyone);
    match all.map(|pass| pass.level).max() {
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
    let p = caller.principal;
    let all = everything(app, caller).await?;
    let stand = google::stand(app, p.workspace, p.actor).await?;
    let token = csrf(app, &holder(caller), PATH);
    let mut main = format!(
        "<section class=\"card\">{}<h1>Folders</h1><p>Agents read what you open to them, and can change nothing there. Colleagues only learn the name you give a folder, and ask you for what they need.</p>",
        note(message)
    );
    let mut rows = Bounded::new(LIST);
    for shelf in &all.mine {
        let chip = match openness(&all.given, shelf.id) {
            Openness::Me => "Only you",
            Openness::Ask => "Others may ask",
            Openness::Everyone => "Everyone here",
        };
        rows.push(&row(shelf, place(&shelf.place), chip));
    }
    if !rows.html.is_empty() {
        let _ = write!(main, "<ul class=\"rows\">{}</ul>", rows.html);
    }
    main += "</section>";
    let mut rows = Bounded::new(LIST);
    for held in &all.others {
        let chip = match (held.level(), held.whole) {
            (Level::Ask, _) => "You may ask",
            (_, true) => "Open to you",
            (_, false) => "Partly open to you",
        };
        rows.push(&row(&held.shelf, &format!("Of {}", held.shelf.of), chip));
    }
    if !rows.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Folders of others</h2><ul class=\"rows\">{}</ul></section>",
            rows.html
        );
    }
    let post = |inner: &str| form(&token, PATH, inner);
    let _ = write!(
        main,
        "<section class=\"card\"><h2>{}Share from Google Drive</h2>{}</section>",
        logo("google drive"),
        match &stand {
            Stand::In(mail) => format!(
                "<p>You are signed in as {}. Zack only reads, and only what you open.</p><a class=\"p\" href=\"{DRIVE}\">Choose a folder</a>{}",
                cut(mail, 120),
                post(
                    "<button class=\"q\" name=\"action\" value=\"google-out\">Sign out of Google Drive</button>"
                )
            ),
            Stand::SignedOut => format!(
                "<p>You sign in at Google once and press Allow. Nobody else can look into your Drive after that: a folder is closed until you open it.</p>{}{}",
                post(
                    "<button class=\"p\" name=\"action\" value=\"google\">Sign in at Google</button>"
                ),
                match caller.admin {
                    true => format!(
                        "<details><summary>Change the Google app…</summary>{}</details>",
                        app_steps(app, &post)
                    ),
                    false => String::new(),
                }
            ),
            Stand::NoApp if caller.admin => format!(
                "<p>Google wants to know which company asks. One person sets this up once, in about five minutes. After that everybody here signs in with two clicks.</p><details><summary>Set it up…</summary>{}</details>",
                app_steps(app, &post)
            ),
            Stand::NoApp =>
                "<p>An owner or admin has to set this up once, on this page. A shared link and a folder on your computer work right away.</p>".into(),
        }
    );
    let link = form(
        &token,
        PATH,
        "<label class=\"f\">Link of the folder<input class=\"t\" type=\"url\" name=\"place\" placeholder=\"https://drive.google.com/drive/folders/…\" required maxlength=\"400\"></label><button name=\"action\" value=\"link\">Continue</button>",
    );
    let _ = write!(
        main,
        "<section class=\"card\"><h2>Share by a link</h2><p>For a Drive folder that is set to “Anyone with the link”. It needs no sign-in. Agents find files there by their names, not by what is in them.</p>{link}</section>\
         <section class=\"card\"><h2>Share from your computer</h2><p>Run this in the folder. Your browser then asks you once more.</p><pre class=\"line\">zack share .</pre><p class=\"fine\">Others can read it while your computer is on. <code>zack share --stop .</code> ends it there.</p></section>\
         <section class=\"card\">{}</section>",
        post(&signed_in_as(caller))
    );
    Ok(wide(status, "Folders", ("/", "home"), &main))
}
fn row(shelf: &Shelf, about: &str, chip: &str) -> String {
    format!(
        "<li><a href=\"{}\"><span><b>{}</b><small>{}</small></span><span class=\"chip\">{chip}</span></a></li>",
        path(shelf.id),
        esc(&shelf.name),
        cut(about, 100)
    )
}
/// What a person presses at Google, in the order in which Google shows it.
fn app_steps(app: &App, post: &dyn Fn(&str) -> String) -> String {
    let back = format!("{}{}", app.core.public_origin, google::CALLBACK);
    let values = post(
        "<label class=\"f\">Client ID<input class=\"t\" name=\"key\" autocomplete=\"off\" required maxlength=\"300\"></label><label class=\"f\">Client secret<input class=\"t\" type=\"password\" name=\"secret\" autocomplete=\"off\" required maxlength=\"300\"></label><button class=\"p\" name=\"action\" value=\"google-app\">Save</button>",
    );
    format!(
        "<ol><li><a href=\"https://console.cloud.google.com/flows/enableapi?apiid=drive.googleapis.com\" target=\"_blank\" rel=\"noreferrer\">Switch on Google Drive for a project</a>. Create a project if Google asks for one, then press Enable.</li>\
         <li><a href=\"https://console.cloud.google.com/auth/overview\" target=\"_blank\" rel=\"noreferrer\">Say who may sign in</a>. Press Get started, call it Zack and choose <b>Internal</b>. With External, Google ends every sign-in after 7 days until it has checked the app.</li>\
         <li><a href=\"https://console.cloud.google.com/auth/clients/create\" target=\"_blank\" rel=\"noreferrer\">Create the client</a>. Choose Web application and add this under Authorized redirect URIs:<pre class=\"line\">{}</pre></li>\
         <li>Copy the two values that Google shows into here.</li></ol>{values}<p class=\"fine\">Internal needs Google Workspace. Both values and all sign-ins lie sealed on this server. Whoever runs the server and has its root key could still open them.</p>",
        esc(&back)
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
        let p = caller.principal;
        match form.action.as_str() {
            "signout" => Ok(sign_out(&app, &caller, PATH).await),
            "google" => Ok(onward("Google", &google::begin(&app, &caller).await?)),
            "google-out" => {
                google::sign_out(&app, p.workspace, p.actor).await?;
                Ok(redirect(PATH))
            }
            "google-app" => {
                let change = crate::hub::setup::Change::begin(&app, &caller).await?;
                match change.google(&app, &caller, &form.key, &form.secret).await {
                    Ok(()) => Ok(redirect(PATH)),
                    Err(ErrorCode::InvalidInput) => {
                        let wrong = "These are not the two values. The client ID ends with .apps.googleusercontent.com.";
                        list_page(&app, &caller, 400, Some(wrong)).await
                    }
                    Err(code) => Err(code),
                }
            }
            "link" => match files::linked(&form.place) {
                Some(id) => Ok(redirect(&format!("{NEW}?link={id}"))),
                None => {
                    let wrong = "This is not the link of a folder in Google Drive.";
                    list_page(&app, &caller, 400, Some(wrong)).await
                }
            },
            _ => Err(ErrorCode::InvalidInput),
        }
    };
    run.await.unwrap_or_else(failed)
}

/// What Google adds to the address when it sends the browser back.
#[derive(Deserialize)]
struct Back {
    state: Option<String>,
    code: Option<String>,
}
async fn back(State(app): AppRef, Query(back): Query<Back>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(PATH));
        };
        let state = back.state.as_deref().unwrap_or_default();
        let said = match google::finish(&app, &caller, state, back.code.as_deref()).await {
            Ok(()) => return Ok(redirect(DRIVE)),
            Err(Refused::NotAllowed) => {
                "Google did not allow it. Sign in again, and leave the tick for Google Drive on."
            }
            Err(Refused::App) => {
                "Google did not take the app of your company. An owner or admin checks the steps: the Drive API is on, the redirect address is entered, and both values are right."
            }
            Err(Refused::Away) => "Google cannot be reached right now. Try again in a moment.",
            Err(Refused::Code(ErrorCode::Expired)) => {
                "This sign-in is over. It works once, for 10 minutes, in the browser that began it."
            }
            Err(Refused::Code(code)) => return Err(code),
        };
        list_page(&app, &caller, 400, Some(said)).await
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
        let (folder, below) = match files::browse(&app, p.workspace, p.actor, inside).await {
            Ok(found) => found,
            Err(Trouble::Code(code)) => return Err(code),
            Err(trouble) => return list_page(&app, &caller, 200, Some(yours(&trouble))).await,
        };
        let up = match &folder {
            None => (PATH.to_owned(), "folders"),
            Some(_) => (DRIVE.to_owned(), "Google Drive"),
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
                "<a class=\"p\" href=\"{NEW}?drive={}\">Share this folder</a>",
                esc(&folder.id)
            );
        }
        let _ = match rows.html.is_empty() {
            true => write!(main, "<p>There is no folder in it.</p>"),
            false => write!(main, "<ul class=\"rows\">{}</ul>", rows.html),
        };
        if rows.full {
            main +=
                "<p class=\"fine\">There are more. Paste the link of a folder below instead.</p>";
        }
        main += "</section>";
        Ok(wide(200, "Choose a folder", (&up.0, up.1), &main))
    };
    run.await.unwrap_or_else(failed)
}
fn choice(item: &Item) -> String {
    let of = match &item.owner {
        Some(owner) => format!("<small>Shared with you by {}</small>", cut(owner, 100)),
        None => String::new(),
    };
    format!(
        "<li><a href=\"{DRIVE}?in={}\"><span><b>{}</b>{of}</span><span class=\"chip\">Open</span></a></li>",
        esc(&item.id),
        cut(&item.name, 160)
    )
}
/// For the person whose sign-in it is.
fn yours(trouble: &Trouble) -> &'static str {
    match trouble {
        Trouble::SignIn => "Sign in at Google first.",
        Trouble::Gone => "This folder is not there, or not shared with you any more.",
        Trouble::Refused => {
            "Google refused. An owner or admin checks that the Drive API is switched on."
        }
        Trouble::Off => "This computer is not connected right now. Start Zack there and try again.",
        _ => "Google cannot be reached right now. Try again in a moment.",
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
        let (folder, _) = files::browse(app, p.workspace, p.actor, Some(id)).await?;
        let folder = folder.ok_or(Trouble::Gone)?;
        return Ok(Found {
            about: match &folder.owner {
                Some(owner) => format!(
                    "In Google Drive. It belongs to {owner}, who may not expect others to read it here."
                ),
                None => "In your Google Drive.".into(),
            },
            place: Place::Drive(folder.id),
            name: folder.name,
        });
    }
    if let Some(id) = &asked.link {
        let (name, _) = files::open_link(app, id).await?;
        return Ok(Found {
            place: Place::Link(id.clone()),
            name,
            about: "In Google Drive, open to everybody who has the link.".into(),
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
        about: format!("{folder} on {computer}. It can be read while that computer is on."),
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
        "{fields}<label class=\"f\">Name that others see<input class=\"t\" name=\"name\" required maxlength=\"80\" value=\"{}\"></label><p class=\"fine\">It starts open to you and your agents only. Then you decide who else may ask.</p><button class=\"p\" name=\"action\" value=\"add\">Add folder</button>",
        esc(&name)
    );

    let main = format!(
        "<article class=\"card\">{}<h1>Add this folder?</h1><p><b>{}</b></p><p>{}</p>{}</article>",
        note(message),
        cut(&found.name, 160),
        cut(&found.about, 1200),
        form(&csrf(app, &holder(caller), NEW), NEW, &inner)
    );
    wide(200, "Add a folder", (PATH, "folders"), &main)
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
            Err(ErrorCode::IdempotencyConflict) => "You already have a folder with this name.",
            Err(ErrorCode::InvalidInput) => "Write a name of at most 80 characters.",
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
    at.format("%b %-d, %H:%M UTC").to_string()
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
            "<p class=\"fine\">That computer is not connected right now.</p>"
        }
        _ => "",
    };
    let mut main = format!(
        "<section class=\"card\">{}<h1>{}</h1><p>{}</p>{on}<h2>Who may read it?</h2>",
        note(message),
        esc(&shelf.name),
        place(&shelf.place)
    );
    let now = openness(&shown.given, shelf.id);
    let choice = |state, action: &str, title: &str, about: &str| {
        let button = match now == state {
            true => "<span class=\"chip\">Now</span>".into(),
            false => post(&format!(
                "<button name=\"action\" value=\"{action}\">Choose</button>"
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
            "Only me",
            "You and your agents. Nobody else learns that it exists."
        ),
        choice(
            Openness::Ask,
            "asks",
            "Others may ask for it",
            "They see its name and that it is yours. You pick what they get, each time."
        ),
        choice(
            Openness::Everyone,
            "everyone",
            "Everyone here may read it",
            "All of it, also what you put there later."
        )
    );
    // Whoever has access besides that. The owner has it as long as the folder is here.
    let mut rows = Bounded::new(LIST);
    for pass in &shown.given {
        if pass.to == PassTo::Everyone || matches!(pass.to, PassTo::Person(id) if id == me) {
            continue;
        }
        let what = match (&pass.scope, pass.level) {
            (_, Level::Ask) => "May ask",
            (Some(_), _) => "May read what you picked",
            (None, _) => "May read all of it",
        };
        let until = pass
            .until
            .map_or(String::new(), |until| format!(", until {}", when(until)));
        let row = format!(
            "<li><div><span><b>{}</b><small>{what}{until}</small></span>{}</div></li>",
            esc(&receiver(&shown.team, me, &pass.to)),
            post(&format!(
                "{}<button name=\"action\" value=\"end\">End</button>",
                hidden("value", &pass.id.to_string())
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
        let times = TIMES.map(|(minutes, name)| {
            let day = if minutes == 24 * 60 { " selected" } else { "" };
            format!("<option value=\"{minutes}\"{day}>{name}</option>")
        });
        let give = format!(
            "<label class=\"f\">Who<select class=\"t\" name=\"role\">{}</select></label><label class=\"f\">For how long<select class=\"t\" name=\"minutes\">{}</select></label><button class=\"p\" name=\"action\" value=\"give\">Let them read the whole folder</button>",
            people.html,
            times.concat()
        );
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Access</h2>{list}<details><summary>Give access…</summary>{}</details></section>",
            post(&give)
        );
    }
    if matches!(shelf.place, Place::Drive(_)) {
        main += &meetings_card(shown, &post);
    }
    let mut rows = Bounded::new(LIST);
    for read in &shown.reads {
        let who = match &read.of {
            Some(of) => format!("{}, agent of {}", short(&read.who, 60), short(of, 60)),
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
        "<section class=\"card\"><h2>What was read</h2>{}</section>",
        match rows.html.is_empty() {
            true =>
                "<p>Nothing yet. Zack notes who read which file and when, never what is in it.</p>"
                    .into(),
            false => format!("<ul class=\"rows\">{}</ul>", rows.html),
        }
    );
    let _ = write!(
        main,
        "<section class=\"card\"><details><summary>Stop sharing…</summary><p>Nobody can read it through Zack any more, and its name is gone. The folder itself stays as it is.</p>{}</details></section>",
        post("<button class=\"p\" name=\"action\" value=\"stop\">Stop sharing</button>")
    );
    wide(200, &shelf.name, (PATH, "folders"), &main)
}
fn meetings_card(shown: &Shown, post: &dyn Fn(&str) -> String) -> String {
    let to = shown.shelf.meetings.map(|(to, _)| to);
    let chosen = |on: bool| if on { " selected" } else { "" };
    let mut options = Bounded::new(LIST);
    for (id, name) in &shown.projects {
        let on = to == Some(Meetings::Project(*id));
        options.push(&format!(
            "<option value=\"{id}\"{}>In {}</option>",
            chosen(on),
            cut(name, 100)
        ));
    }
    let inner = format!(
        "<label class=\"f\">New meetings become pages<select class=\"t\" name=\"project\"><option value=\"\">No</option><option value=\"me\"{}>For me alone</option>{}</select></label><button name=\"action\" value=\"meetings\">Save</button>",
        chosen(to == Some(Meetings::Me)),
        options.html
    );
    format!(
        "<section class=\"card\"><h2>{}Meetings</h2><p>Google Meet puts recordings, transcripts and notes into the folder “Meet Recordings”. If this is it, Zack makes one page of each meeting from the last week on. Everybody who sees the project can read the page.</p>{}</section>",
        logo("google meet"),
        post(&inner)
    )
}
/// The page for everybody else who knows of it.
fn other_page(held: &Held) -> Response {
    let Shelf { name, of, .. } = &held.shelf;
    let what = match (held.level(), held.whole) {
        (Level::Ask, _) => format!(
            "It is not open to you. Tell your agent what you need, and it asks {}.",
            esc(of)
        ),
        (_, true) => "Your agents may read everything in it.".into(),
        (_, false) => format!(
            "Your agents may read what {} opened to you. They can ask for more.",
            esc(of)
        ),
    };
    let main = format!(
        "<article class=\"card\"><h1>{}</h1><p>A folder of {}.</p><p>{what}</p></article>",
        esc(name),
        esc(of)
    );
    wide(200, name, (PATH, "folders"), &main)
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
                for pass in all.iter().filter(|pass| pass.to == PassTo::Everyone) {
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
                            format!("Everyone here may ask for the folder {}.", shelf.name)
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
                if TIMES.iter().all(|(time, _)| *time != minutes) {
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
