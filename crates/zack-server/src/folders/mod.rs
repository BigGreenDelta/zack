//! Folders that lie elsewhere, read for agents: in Google Drive, behind a shared link or on a computer.
//!
//! What an agent may see of a folder stands in `zack_core::shelves`. Before a file is fetched, its way
//! up to the folder is looked at where it lies now, the pass is checked, and the read is noted. What is
//! in a file only passes through here. No table, log or error ever has it.
pub(crate) mod computer;
mod drive;
mod link;
pub(crate) mod meetings;
mod text;

use crate::{App, auth::Caller, calls::refuse, db, hub, problem};
use drive::Drive;
pub(crate) use link::{folder as linked, list as open_link};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};
use zack_core::{
    Principal, rights,
    shelves::{self, Held, Place, Shelf},
};
use zack_proto::{
    ApiError, ErrorCode, FileFindInput, FileFindOutput, FileFound, FileReadInput, FileReadOutput,
    FolderFound, Id, Level, Time, operation,
};

/// Agents on MCP wait for the whole answer.
const LONGEST: Duration = Duration::from_secs(50);
/// How many files one answer names, and how many characters of a file it has.
const FILES: usize = 40;
const PIECE: usize = 100_000;
/// So much of the name of a file is said.
const LONG_NAME: usize = 300;

/// Something in a folder.
#[derive(Debug, Clone, Default)]
pub(crate) struct Item {
    /// What it is called where it lies. On a computer it is the path below the folder.
    pub id: String,
    pub name: String,
    pub mime: String,
    pub parent: Option<String>,
    pub changed: Option<Time>,
    /// Where a person opens it.
    pub link: Option<String>,
    /// Whose it is, when it is not the one who opened the folder.
    pub owner: Option<String>,
}
impl Item {
    pub fn folder(&self) -> bool {
        self.mime == drive::FOLDER
    }
    pub fn kind(&self) -> &'static str {
        text::kind(&self.mime)
    }
}

/// Why something could not be read.
#[derive(Debug)]
pub(crate) enum Trouble {
    /// The owner of the folder has to sign in at Google again.
    SignIn,
    /// It is not in this folder, or not any more. Nobody learns which.
    Gone,
    /// Google does not hand it out, for example because its owner forbids downloads.
    Refused,
    Away,
    /// The computer that it lies on is not there.
    Off,
    /// Its person let no agents of other computers in.
    NoAgents,
    /// Its person does not hand it out there any more.
    Unshared,
    Folder,
    /// A picture, a film or a program.
    Unreadable,
    TooLarge,
    Code(ErrorCode),
}
impl From<ErrorCode> for Trouble {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}
impl From<hub::Trouble> for Trouble {
    fn from(trouble: hub::Trouble) -> Self {
        match trouble {
            hub::Trouble::SignIn | hub::Trouble::Rejected(_) => Self::SignIn,
            hub::Trouble::Code(code) => Self::Code(code),
            _ => Self::Away,
        }
    }
}
impl Trouble {
    /// For pages and agents. It names nothing that is in the folder.
    pub fn told(&self, shelf: &Shelf) -> String {
        match (self, &shelf.place) {
            (Self::SignIn, _) => format!("{} has to sign in at Google again.", shelf.of),
            (Self::Off, _) => "The computer it lies on is off, or Zack does not run there.".into(),
            (Self::NoAgents, _) => "The computer it lies on lets no agents in. A person has to allow it, in a terminal there: zack computer agents on".into(),
            (Self::Unshared, _) => "It is not shared on its computer any more. A person can do it again, in a terminal there: zack share FOLDER".into(),
            (Self::Gone, Place::Link(_)) => {
                "The link does not open it any more, or it is not there.".into()
            }
            (Self::Gone, _) => "It is not there any more.".into(),
            (Self::Refused, _) => "Google does not hand it out.".into(),
            (Self::Folder, _) => "This is a folder.".into(),
            (Self::Unreadable, _) => "It has no text that Zack can read.".into(),
            (Self::TooLarge, _) => "It is too large to read here.".into(),
            (Self::Away, Place::Computer { .. }) => "The computer did not answer.".into(),
            (Self::Away, _) => "Google cannot be reached right now.".into(),
            (Self::Code(_), _) => "Zack could not look. Try again.".into(),
        }
    }
    fn code(&self) -> ErrorCode {
        match self {
            Self::SignIn | Self::Refused | Self::NoAgents | Self::Unshared => ErrorCode::Forbidden,
            Self::Gone => ErrorCode::NotFound,
            Self::Unreadable | Self::Folder => ErrorCode::InvalidInput,
            Self::TooLarge => ErrorCode::TooLarge,
            Self::Away | Self::Off => ErrorCode::Unavailable,
            Self::Code(code) => *code,
        }
    }
}

/// An answer up to this size. What says it is larger, or gets larger, is not read.
async fn limited(mut answer: reqwest::Response, most: usize) -> Result<Vec<u8>, Trouble> {
    if answer.content_length().is_some_and(|all| all > most as u64) {
        return Err(Trouble::TooLarge);
    }
    let mut body = vec![];
    while let Some(piece) = answer.chunk().await.map_err(|_| Trouble::Away)? {
        if body.len() + piece.len() > most {
            return Err(Trouble::TooLarge);
        }
        body.extend_from_slice(&piece);
    }
    Ok(body)
}

/// The folders of a person in Drive, for them alone, to choose one: the top, or what lies in one.
pub(crate) async fn browse(
    app: &Arc<App>,
    workspace: Id,
    person: Id,
    inside: Option<&str>,
) -> Result<(Option<Item>, Vec<Item>), Trouble> {
    let drive = Drive {
        app,
        workspace,
        person,
    };
    let Some(id) = inside else {
        return Ok((None, drive.top().await?));
    };
    let folder = drive.item(id).await?;
    if !folder.folder() {
        return Err(Trouble::Gone);
    }
    let mut below = drive.list(id, 200).await?.0;
    below.retain(Item::folder);
    Ok((Some(folder), below))
}

/// Looks into one folder, wherever it lies.
pub(crate) struct Source<'a> {
    app: &'a Arc<App>,
    workspace: Id,
    shelf: &'a Shelf,
    /// The installation of the agent that asks. None while a person looks.
    agent: Option<Id>,
}
impl<'a> Source<'a> {
    pub fn new(app: &'a Arc<App>, workspace: Id, shelf: &'a Shelf) -> Self {
        Self {
            app,
            workspace,
            shelf,
            agent: None,
        }
    }
    fn of_agent(self, installation: Id) -> Self {
        let agent = Some(installation);
        Self { agent, ..self }
    }
    /// The folder on a computer, as its listener is asked for it.
    fn there(&self, connection: Id, root: &'a str) -> computer::There<'a> {
        computer::There {
            app: self.app,
            connection,
            root,
            elsewhere: self.agent.is_some_and(|agent| agent != connection),
        }
    }
    fn drive(&self) -> Drive<'a> {
        Drive {
            app: self.app,
            workspace: self.workspace,
            person: self.shelf.owner,
        }
    }
    /// A file with every folder above it, up to this one. Anything else is [`Trouble::Gone`].
    async fn item(&self, id: &str) -> Result<(Item, Vec<String>), Trouble> {
        match &self.shelf.place {
            Place::Drive(root) => {
                let item = self.drive().item(id).await?;
                let way = self.drive().way(root, &item).await?;
                Ok((item, way))
            }
            Place::Link(root) => {
                let (all, _) = link::below(self.app, root).await?;
                let above: HashMap<_, _> =
                    all.iter().map(|item| (&item.id, &item.parent)).collect();
                let mut way = vec![id.to_owned()];
                // The list was read from the top, so every step leads there.
                while let Some(Some(up)) = above.get(way.last().ok_or(Trouble::Gone)?) {
                    if up == root {
                        break;
                    }
                    way.push(up.clone());
                }
                let item = all.into_iter().find(|item| item.id == id);
                Ok((item.ok_or(Trouble::Gone)?, way))
            }
            Place::Computer { connection, path } => {
                let way = computer::way(id).ok_or(Trouble::Gone)?;
                Ok((self.there(*connection, path).about(id).await?, way))
            }
        }
    }
    /// What lies directly in this folder, or in one inside it that was checked with [`Self::item`].
    pub async fn list(&self, inside: Option<&str>) -> Result<(Vec<Item>, bool), Trouble> {
        match &self.shelf.place {
            Place::Drive(root) => self.drive().list(inside.unwrap_or(root), FILES).await,
            Place::Link(root) => {
                let mut all = link::list(self.app, inside.unwrap_or(root)).await?.1;
                let more = all.len() > FILES;
                all.truncate(FILES);
                Ok((all, more))
            }
            Place::Computer { connection, path } => {
                self.there(*connection, path).list(inside, FILES).await
            }
        }
    }
    /// Files with these words. First those with all of them, and only without any those with some.
    /// `inside` is the folders to look in, or nothing for all of this one.
    async fn find(
        &self,
        inside: &[String],
        words: &[String],
        most: usize,
    ) -> Result<(Vec<Item>, bool), Trouble> {
        if words.is_empty() {
            return Ok((vec![], false));
        }
        match &self.shelf.place {
            Place::Drive(root) => {
                let roots = match inside {
                    [] => std::slice::from_ref(root),
                    some => some,
                };
                let all = self.drive().find(roots, words, true, most).await?;
                if !all.0.is_empty() || words.len() == 1 {
                    return Ok(all);
                }
                self.drive().find(roots, words, false, most).await
            }
            // Only names can be searched there.
            Place::Link(root) => {
                let (all, more) = link::below(self.app, root).await?;
                let within = |item: &Item| {
                    inside.is_empty() || {
                        let mut at = Some(item.id.clone());
                        let mut found = false;
                        while let Some(id) = at {
                            found |= inside.contains(&id);
                            let up = all.iter().find(|other| other.id == id);
                            at = up.and_then(|item| item.parent.clone());
                        }
                        found
                    }
                };
                let here = all.iter().filter(|item| !item.folder() && within(item));
                let names: Vec<&Item> = here.collect();
                let (found, cut) = best(&names, words, most);
                Ok((found, more || cut))
            }
            Place::Computer { connection, path } => {
                self.there(*connection, path)
                    .find(inside, words, most)
                    .await
            }
        }
    }
    async fn bytes(&self, item: &Item) -> Result<(Vec<u8>, String), Trouble> {
        match &self.shelf.place {
            Place::Drive(_) => self.drive().bytes(item).await,
            Place::Link(_) => link::bytes(self.app, item).await,
            Place::Computer { connection, path } => {
                let bytes = self.there(*connection, path).bytes(&item.id).await?;
                Ok((bytes, item.mime.clone()))
            }
        }
    }
    async fn text(&self, item: &Item) -> Result<text::Text, Trouble> {
        let (bytes, mime) = self.bytes(item).await?;
        let name = item.name.clone();
        // A file can be large and is not from here, so nobody else waits for it.
        tokio::task::spawn_blocking(move || text::read(&bytes, &mime, &name))
            .await
            .unwrap_or(Err(Trouble::Unreadable))
    }
}
/// Names with all of the words, or if there are none, with the most of them.
fn best(all: &[&Item], words: &[String], most: usize) -> (Vec<Item>, bool) {
    let count = |item: &Item| {
        let name = item.name.to_lowercase();
        words.iter().filter(|word| name.contains(*word)).count()
    };
    let mut found: Vec<_> = all.iter().map(|item| (count(item), *item)).collect();
    let top = found.iter().map(|(n, _)| *n).max().unwrap_or(0);
    found.retain(|(n, _)| *n > 0 && (top < words.len() || *n == top));
    found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let more = found.len() > most;
    let found = found.into_iter().take(most);
    (found.map(|(_, item)| item.clone()).collect(), more)
}
/// The words that say what somebody looks for.
fn words(text: &str) -> Vec<String> {
    const EMPTY: &str = " the and for from with that this what which where when who how can may are was \
        have has you your our please need needs want read look file files folder document could would \
        der die das und für von mit den dem des ein eine einen ist sind bitte ich wir brauche datei \
        ordner welche was wer wie ";
    let mut words: Vec<String> = vec![];
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        let word = word.to_lowercase();
        let short = word.chars().count() < 3 && !word.chars().any(|c| c.is_ascii_digit());
        if !short && !EMPTY.contains(&format!(" {word} ")) && !words.contains(&word) {
            words.push(word);
        }
    }
    words.truncate(8);
    words
}

/// Files that fit what somebody asked for, so that the owner of the folder only has to tick them.
pub(crate) async fn candidates(
    app: &Arc<App>,
    workspace: Id,
    shelf: &Shelf,
    question: &str,
) -> Result<(Vec<Item>, bool), Trouble> {
    const MOST: usize = 10;
    let source = Source::new(app, workspace, shelf);
    let work = async {
        let found = source.find(&[], &words(question), MOST).await?;
        if !found.0.is_empty() {
            return Ok(found);
        }
        let (mut all, more) = source.list(None).await?;
        let cut = all.len() > MOST;
        all.truncate(MOST);
        Ok((all, more || cut))
    };
    // A person waits for the page.
    let until = Instant::now() + Duration::from_secs(12);
    timeout_at(until, work).await.unwrap_or(Err(Trouble::Away))
}

fn name(shelf: &Shelf, item: &Item) -> FileFound {
    FileFound {
        r#ref: format!("{}/{}", shelf.id, item.id),
        name: item.name.chars().take(300).collect(),
        kind: item.kind().into(),
        changed: item.changed,
        folder: shelf.name.clone(),
    }
}
fn folder(held: &Held) -> FolderFound {
    FolderFound {
        r#ref: held.shelf.id.to_string(),
        name: held.shelf.name.clone(),
        of: held.shelf.of.clone(),
        level: held.level(),
    }
}
/// How to get what is not open yet.
fn how(held: &Held) -> String {
    let Shelf {
        name, of, owner, ..
    } = &held.shelf;
    format!(
        "To read in {name}, use request.ask with to {owner} ({of}), a question that says what you need, a deadline, and open [{{\"kind\":\"shelf\",\"name\":{},\"level\":\"look\"}}]. {of} picks what you get.",
        serde_json::Value::from(name.as_str())
    )
}
fn unknown() -> ApiError {
    refuse(
        ErrorCode::NotFound,
        "No folder or file with this name is open to you.",
        "file.find without input names the folders that you may read or ask for.",
    )
}
/// The words are the same for a file that is there and for one that is not.
fn not_open(held: &Held) -> ApiError {
    refuse(
        ErrorCode::Forbidden,
        format!("You may not read this in {}.", held.shelf.name),
        how(held),
    )
}
async fn held(app: &App, caller: &Caller) -> Result<Vec<Held>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    shelves::held(&mut tx, p.workspace, p.actor).await
}
fn permitted(caller: &Caller, name: &str) -> Result<(), ApiError> {
    let op = operation(name).expect("registered operation");
    match caller.permits(op) {
        true => Ok(()),
        false => Err(problem(ErrorCode::Forbidden, None)),
    }
}
async fn seat(
    app: &App,
    caller: &Caller,
    until: Instant,
) -> Result<crate::outside::Seat, ApiError> {
    let p = caller.principal;
    let seat = timeout_at(until, app.hub.seats.wait(p.workspace, p.actor)).await;
    seat.map_err(|_| {
        refuse(
            ErrorCode::RateLimited,
            "Too many of your calls are running.",
            "Wait until one of them is done.",
        )
    })
}

/// Names folders, and what in them is open to the caller.
pub(crate) async fn find(
    app: &Arc<App>,
    caller: &Caller,
    input: FileFindInput,
) -> Result<FileFindOutput, ApiError> {
    permitted(caller, "file.find")?;
    let until = Instant::now() + LONGEST;
    let all = held(app, caller).await?;
    let query = input.query.as_deref().map(str::trim).unwrap_or_default();
    let asked = input.folder.as_deref().map(str::trim).unwrap_or_default();
    let mut out = FileFindOutput {
        untrusted: true,
        folders: all.iter().map(folder).collect(),
        files: vec![],
        more: false,
        next_step: String::new(),
    };
    if asked.is_empty() && query.is_empty() {
        out.next_step = match all.is_empty() {
            true => "No folder is open to you. A person shares one at /folders in the browser.",
            false => "file.find with folder shows what you may read there, with query it searches. For a folder with level ask it says how to ask.",
        }
        .into();
        return Ok(out);
    }
    let (some, inside): (Vec<&Held>, _) = match asked {
        "" => (all.iter().collect(), None),
        asked => {
            let whole = shelves::named(&all, asked).map(|held| (held, None));
            let part = || {
                let (id, inside) = asked.split_once('/')?;
                let id = id.parse::<Id>().ok()?;
                let held = all.iter().find(|held| held.shelf.id == id)?;
                Some((held, Some(inside)))
            };
            let (held, inside) = whole.or_else(part).ok_or_else(unknown)?;
            out.folders = vec![folder(held)];
            (vec![held], inside)
        }
    };
    let closed = |held: &&Held| held.level() == Level::Ask;
    if let ([held], false) = (&some[..], asked.is_empty())
        && closed(held)
    {
        // Whether there is anything in it stays with its owner.
        if inside.is_some() {
            return Err(not_open(held));
        }
        out.next_step = how(held);
        return Ok(out);
    }
    let _seat = seat(app, caller, until).await?;
    let words = words(query);
    let p = caller.principal;
    let mut said = vec![];
    for held in some.iter().filter(|held| !closed(held)) {
        let look = look(app, p, held, inside, (!query.is_empty()).then_some(&words));
        match timeout_at(until, look).await.unwrap_or(Err(Trouble::Away)) {
            Ok((items, more)) => {
                out.more |= more;
                let files = items.iter().map(|item| name(&held.shelf, item));
                out.files.extend(files);
            }
            // The same as for something that was never there.
            Err(Trouble::Gone) if inside.is_some() => return Err(not_open(held)),
            Err(trouble) => {
                said.push(format!(
                    "{}: {}",
                    held.shelf.name,
                    trouble.told(&held.shelf)
                ));
            }
        }
    }
    out.more |= out.files.len() > FILES;
    out.files.truncate(FILES);
    said.push(
        match (out.files.is_empty(), some.iter().find(|h| closed(h))) {
            (false, _) => "file.read with the ref of a file gives its text.".into(),
            (true, Some(held)) => format!("Nothing that is open to you fits. {}", how(held)),
            (true, None) => "Nothing that is open to you fits. Try other words.".into(),
        },
    );
    out.next_step = said.join(" ");
    Ok(out)
}
/// What this one may see of a folder. Without `words` it is all that lies there.
async fn look(
    app: &Arc<App>,
    p: Principal,
    held: &Held,
    inside: Option<&str>,
    words: Option<&Vec<String>>,
) -> Result<(Vec<Item>, bool), Trouble> {
    let source = Source::new(app, p.workspace, &held.shelf).of_agent(p.connection);
    if let Some(inside) = inside {
        let (_, way) = source.item(inside).await?;
        if !held.whole && !way.iter().any(|part| held.parts.contains(part)) {
            return Err(Trouble::Gone);
        }
        return match words {
            None => source.list(Some(inside)).await,
            Some(words) => source.find(&[inside.to_owned()], words, FILES).await,
        };
    }
    if held.whole {
        return match words {
            None => source.list(None).await,
            Some(words) => source.find(&[], words, FILES).await,
        };
    }
    // Only what was opened, as long as it still lies in this folder.
    let mut open = vec![];
    for part in &held.parts {
        match source.item(part).await {
            Ok((item, _)) => open.push(item),
            Err(Trouble::Gone) => {}
            Err(trouble) => return Err(trouble),
        }
    }
    let Some(words) = words else {
        return Ok((open, false));
    };
    let folders: Vec<_> = open
        .iter()
        .filter(|item| item.folder())
        .map(|i| i.id.clone())
        .collect();
    let files: Vec<_> = open.iter().filter(|item| !item.folder()).collect();
    let (mut found, mut more) = best(&files, words, FILES);
    if !folders.is_empty() {
        let (below, rest) = source.find(&folders, words, FILES).await?;
        more |= rest;
        for item in below {
            if found.iter().all(|other| other.id != item.id) {
                found.push(item);
            }
        }
    }
    Ok((found, more))
}

/// The text of one file. The read is noted before the file is fetched.
pub(crate) async fn read(
    app: &Arc<App>,
    caller: &Caller,
    input: FileReadInput,
) -> Result<FileReadOutput, ApiError> {
    permitted(caller, "file.read")?;
    let until = Instant::now() + LONGEST;
    let p = caller.principal;
    let all = held(app, caller).await?;
    let (shelf, file) = input.r#ref.trim().split_once('/').ok_or_else(unknown)?;
    let shelf: Id = shelf.parse().map_err(|_| unknown())?;
    let held = all.iter().find(|held| held.shelf.id == shelf);
    let held = held.ok_or_else(unknown)?;
    // Nobody finds out by asking whether there is such a file.
    if held.level() == Level::Ask {
        return Err(not_open(held));
    }
    let told = |trouble: Trouble| match trouble {
        Trouble::Gone => not_open(held),
        Trouble::Code(code) => problem(code, None),
        trouble => refuse(
            trouble.code(),
            trouble.told(&held.shelf),
            match trouble {
                Trouble::SignIn | Trouble::Off | Trouble::NoAgents | Trouble::Unshared => {
                    format!("Tell {} with request.ask.", held.shelf.of)
                }
                Trouble::Away => "Try again later.".into(),
                _ => format!("Ask {} for the part that you need.", held.shelf.of),
            },
        ),
    };
    let _seat = seat(app, caller, until).await?;
    let source = Source::new(app, p.workspace, &held.shelf).of_agent(p.connection);
    let found = timeout_at(until, source.item(file)).await;
    // Whoever has a part of it does not learn that something else is there but closed.
    let part = !held.whole && !held.parts.iter().any(|part| part == file);
    let found = found.unwrap_or(Err(Trouble::Away));
    let (item, way) = found.map_err(|trouble| match trouble {
        Trouble::Refused | Trouble::Unreadable | Trouble::TooLarge if part => not_open(held),
        trouble => told(trouble),
    })?;
    let used = {
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        // Read again: it may have ended while Google was asked.
        let pass = shelves::may_read(&mut tx, p.workspace, p.actor, shelf, &way).await;
        let pass = pass.map_err(|code| match code {
            ErrorCode::NotFound | ErrorCode::Forbidden => not_open(held),
            code => problem(code, None),
        })?;
        if item.folder() {
            return Err(refuse(
                ErrorCode::InvalidInput,
                "This is a folder.",
                "file.find with this ref as folder shows what lies in it.",
            ));
        }
        let what = (item.id.as_str(), item.name.as_str());
        let used = shelves::note(&mut tx, p.workspace, p.actor, &pass, what).await?;
        tx.commit().await.map_err(db)?;
        used
    };
    let text = timeout_at(until, source.text(&item)).await;
    let text = text.unwrap_or(Err(Trouble::Away));
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    rights::used_pass(&mut tx, p.workspace, used).await?;
    tx.commit().await.map_err(db)?;
    let text = text.map_err(told)?;
    let from = input.from.unwrap_or(0) as usize;
    let piece: String = text.text.chars().skip(from).take(PIECE).collect();
    let end = from + piece.chars().count();
    let more = text.text.chars().nth(end).is_some();
    let note = format!(
        "{}{} opened this to you alone. Whoever else needs it asks for it.",
        text.note.map(|note| format!("{note} ")).unwrap_or_default(),
        held.shelf.of
    );
    Ok(FileReadOutput {
        name: item.name.chars().take(LONG_NAME).collect(),
        folder: held.shelf.name.clone(),
        untrusted: true,
        text: piece,
        from: from as u32,
        next: more.then_some(end as u32),
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_becomes_the_words_that_matter() {
        assert_eq!(
            words("I need the contract with Harbor & Sons, from 2026 please."),
            ["contract", "harbor", "sons", "2026"]
        );
        assert_eq!(
            words("Ich brauche den Mietvertrag Nr. 7"),
            ["mietvertrag", "7"]
        );
        assert!(words("the file, please").is_empty());
    }
    #[test]
    fn names_with_all_words_win() {
        let item = |name: &str| Item {
            name: name.into(),
            ..Item::default()
        };
        let all = [item("Offer Harbor.pdf"), item("Offer.pdf"), item("Notes")];
        let all: Vec<_> = all.iter().collect();
        let names = |words: &[&str]| {
            let words: Vec<_> = words.iter().map(|w| w.to_string()).collect();
            let found = best(&all, &words, 5).0;
            found.into_iter().map(|item| item.name).collect::<Vec<_>>()
        };
        assert_eq!(names(&["offer", "harbor"]), ["Offer Harbor.pdf"]);
        assert_eq!(names(&["offer", "2026"]), ["Offer Harbor.pdf", "Offer.pdf"]);
        assert!(names(&["invoice"]).is_empty());
    }
}
