//! Puts an unpacked release in its place and takes it away again. `install.sh` calls this after
//! it checked the signature. Everything here is on the receipt first.
use crate::{
    adapters::{self, Homes, Outcome},
    commands, connect,
    door::{Edit, Form, Rules, edit_file},
    error::{Context, Error, Result},
    profile::Store,
    receipt::{Line, Receipt, State, What},
};
use clap::{Args, Subcommand};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Subcommand)]
pub enum Setup {
    Install(Install),
    Uninstall {
        /// Where the app keeps its copy of the workspace.
        #[arg(long)]
        data: PathBuf,
    },
}
#[derive(Args)]
pub struct Install {
    /// `Zack.app`, a folder with `bin/zack` and `bin/zack-app`, or only the command.
    from: PathBuf,
    #[arg(long)]
    bin: PathBuf,
    #[arg(long)]
    apps: PathBuf,
    /// The profile of the person's shell.
    #[arg(long)]
    shell: PathBuf,
    #[arg(long)]
    data: PathBuf,
    /// The server this release came from.
    #[arg(long)]
    origin: String,
}
pub async fn run(store: &Store, homes: &Homes, action: Setup) -> Result<()> {
    match action {
        Setup::Install(new) => install(store, &homes.home, &new).await,
        Setup::Uninstall { data } => uninstall(store, homes, &data).await,
    }
}

const ID: &str = "io.github.duozokker.zack";
/// The identifier in the property list of an app. Nothing else in the file says whose app it is.
fn bundle_id(app: &Path) -> Option<String> {
    let text = fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let mut plain = String::new();
    let mut rest = &*text;
    while let Some((head, comment)) = rest.split_once("<!--") {
        plain += head;
        rest = comment.split_once("-->")?.1;
    }
    plain += rest;
    let (_, value) = plain.split_once("<key>CFBundleIdentifier</key>")?;
    if value.contains("<key>CFBundleIdentifier</key>") || plain.contains("<![CDATA[") {
        return None;
    }
    let value = value.trim_start().strip_prefix("<string>")?;
    Some(value.split_once("</string>")?.0.to_owned())
}
fn is_zack(app: &Path) -> bool {
    bundle_id(app).as_deref() == Some(ID)
}
fn unique(name: &str) -> String {
    format!(".{name}-{}", uuid::Uuid::new_v4().simple())
}
fn writable(dir: &Path) -> bool {
    let probe = dir.join(unique("zack"));
    let made = fs::File::create_new(&probe).is_ok();
    made && fs::remove_file(probe).is_ok()
}
/// The app for Linux installs itself, with its own list of icons and menu entries.
struct Viewer {
    link: PathBuf,
    program: PathBuf,
}
impl Viewer {
    fn at(home: &Path) -> Self {
        Self {
            link: home.join(".local/bin/zack-app"),
            program: home.join(".local/lib/zack-app/bin/zack-app"),
        }
    }
    fn is_linked(&self) -> bool {
        fs::read_link(&self.link).is_ok_and(|to| to == self.program)
    }
}

async fn install(store: &Store, home: &Path, new: &Install) -> Result<()> {
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let bundle = new.from.extension().is_some_and(|x| x == "app");
    let command = new.bin.join("zack");
    let viewer = Some(Viewer::at(home)).filter(|_| !bundle && new.from.is_dir());

    // Before anything is in its place, so that an install is whole or not there.
    let taken = viewer.as_ref().filter(|v| !v.is_linked()).map(|v| &v.link);
    for path in [&command].into_iter().chain(taken) {
        if receipt.state(path) == State::Theirs {
            return Err(Error::invalid(format!(
                "{} is not from this installer, so nothing was installed. Move it away, then run this again",
                path.display()
            )));
        }
    }
    let room = |dir: &Path| match receipt.folder(dir) {
        Ok(()) if writable(dir) => Ok(()),
        _ => Err(Error::invalid(format!(
            "{} cannot be written, so nothing was installed",
            dir.display()
        ))),
    };
    room(&new.bin)?;
    if !new.data.exists() {
        // The app creates it.
        receipt.note(|list| list.folders.insert(new.data.clone()))?;
    }

    if bundle {
        let mut apps = new.apps.clone();
        if !writable(&apps) {
            apps = home.join("Applications");
            room(&apps)?;
        }
        place_bundle(&receipt, &new.from, &apps)?;
        let target = apps.join("Zack.app/Contents/Resources/bin/zack");
        receipt.link(&command, &target)?;
        commands::print_line(&format!("Zack is in {}", apps.display()))?;
    } else {
        let from = viewer
            .as_ref()
            .map_or(new.from.clone(), |_| new.from.join("bin/zack"));
        let bytes = fs::read(&from).at(from.display())?;
        receipt.place(What::Command, &command, &bytes, 0o755)?;
        if let Some(viewer) = viewer {
            place_viewer(&receipt, &viewer, &new.from.join("bin/zack-app"))?;
            commands::print_line("Zack is in your applications")?;
        } else {
            commands::print_line(&format!("Installed {}", command.display()))?;
        }
    }
    on_path(&receipt, &new.shell, &new.bin)?;
    remember(&receipt, store, &new.origin)
}
fn place_viewer(receipt: &Receipt, viewer: &Viewer, from: &Path) -> Result<()> {
    for path in [&viewer.link, &viewer.program] {
        // `~/.local/lib/zack-app` is the app's own.
        let dir = path
            .ancestors()
            .nth(if path == &viewer.link { 1 } else { 3 });
        dir.map_or(Ok(()), |dir| receipt.folder(dir))?;
    }
    receipt.note(|list| {
        list.apps.insert(viewer.program.clone());
        list.links
            .insert(viewer.link.clone(), viewer.program.clone());
    })?;
    let out = Command::new(from).arg("--install-linux").output();
    let out = out.at(from.display())?;
    if out.status.success() && viewer.is_linked() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(Error::invalid(format!(
        "the app could not be installed. {}",
        why.trim()
    )))
}

/// Swaps the app in one rename, from a folder on the same disk.
fn place_bundle(receipt: &Receipt, from: &Path, apps: &Path) -> Result<()> {
    clear_staging(receipt)?;
    let app = apps.join("Zack.app");
    let exists = app.symlink_metadata().is_ok();
    if exists && !is_zack(&app) {
        return Err(Error::invalid(format!(
            "{} is another app. Move it away, then run this again",
            app.display()
        )));
    }
    let staging = apps.join(unique("zack-new"));
    receipt.note(|list| list.staging.insert(staging.clone()))?;
    let result = (|| {
        fs::create_dir(&staging).at(staging.display())?;
        let new = staging.join("Zack.app");
        // Keeps the signature and everything else that a plain copy would lose.
        let copied = Command::new("ditto").arg(from).arg(&new).status();
        if !copied.is_ok_and(|s| s.success()) || !is_zack(&new) {
            return Err(Error::invalid("the app could not be unpacked"));
        }
        let known = receipt.list().apps.contains(&app);
        receipt.note(|list| list.apps.insert(app.clone()))?;
        let swapped = (|| {
            if exists {
                fs::rename(&app, staging.join("old.app"))?;
            }
            fs::rename(&new, &app)
        })();
        if swapped.is_err() && !known {
            receipt.note(|list| list.apps.remove(&app))?;
        }
        swapped.map_err(|e| {
            Error::invalid(format!(
                "{} cannot be replaced, so it stays as it is: {e}",
                app.display()
            ))
        })
    })();
    clear_staging(receipt)?;
    result
}
/// Ends an unfinished swap. The earlier app is there again, or its folder stays.
fn clear_staging(receipt: &Receipt) -> Result<()> {
    let all = receipt.list().staging.clone();
    for staging in all {
        let (app, old) = (staging.with_file_name("Zack.app"), staging.join("old.app"));
        if old.exists() && app.symlink_metadata().is_err() {
            let _ = fs::rename(&old, &app);
        }
        if app.exists() {
            let _ = fs::remove_dir_all(&old);
        }
        let _ = fs::remove_dir_all(staging.join("Zack.app"));
        let _ = fs::remove_dir(&staging);
        if staging.symlink_metadata().is_err() {
            receipt.note(|list| list.staging.remove(&staging))?;
        }
    }
    Ok(())
}

const MARK: &str = "# added by the Zack installer";
/// The rules for a shell profile, which nobody but its shell can read.
const PLAIN: Rules = Rules {
    form: Form::Text,
    without: &|_| {},
    ready: &|_| Ok(()),
};
fn on_path(receipt: &Receipt, shell: &Path, bin: &Path) -> Result<()> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if std::env::split_paths(&path).any(|dir| dir == bin) {
        return Ok(());
    }
    let command = bin.join("zack");
    let command = command.display();
    commands::print_line(&match add_line(receipt, &adapters::real(shell), bin) {
        Ok(()) => format!("New terminals know the zack command. In this one it is {command}"),
        Err(e) => format!(
            "{} stays as it is, because it cannot be changed: {e}. The command is {command}",
            shell.display()
        ),
    })
}
fn add_line(receipt: &Receipt, shell: &Path, bin: &Path) -> Result<()> {
    let bin = bin
        .to_str()
        .filter(|b| !b.contains(['"', '$', '`', '\\', '\n']));
    let bin = bin.ok_or_else(|| Error::invalid("the folder of the command has a special name"))?;
    let line = format!("export PATH=\"{bin}:$PATH\" {MARK}");
    let created = !shell.exists();
    let known = receipt.list().lines.get(shell).cloned();
    if let Some(dir) = shell.parent() {
        receipt.folder(dir)?;
    }
    edit_file(shell, &PLAIN, |text, _| {
        // Also a line that the person has changed since is enough.
        let there = text.lines().any(|l| l == line);
        if there || known.is_some() && text.contains(MARK) {
            return Ok(Edit::Write(text.into(), Outcome::Unchanged));
        }
        // The first line feed ends a last line that has none.
        let end = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let ours = Line {
            text: format!("{end}\n{line}\n"),
            created: known.as_ref().map_or(created, |k| k.created),
        };
        let noted = receipt.note(|list| list.lines.insert(shell.into(), ours.clone()));
        noted.map_err(|e| e.to_string())?;
        Ok(Edit::Write(
            format!("{text}{}", ours.text),
            Outcome::Updated,
        ))
    })
    .map(drop)
}
/// The text as it would be without the line. `None`: the line is not there as it was written.
fn without_line(text: &str, ours: &str) -> Option<String> {
    let starts = |i: usize| i == 0 || text[..i].ends_with('\n');
    let join = |head: &str, tail: &str| {
        let open = !head.is_empty() && !head.ends_with('\n') && !tail.is_empty();
        [head, if open { "\n" } else { "" }, tail].concat()
    };
    let whole = |(i, _): &(usize, &str)| ours.starts_with("\n\n") || starts(*i);
    if let Some((i, _)) = text.match_indices(ours).find(whole) {
        return Some(join(&text[..i], &text[i + ours.len()..]));
    }
    // An editor took away an empty line around it.
    let line = ours.trim_matches('\n');
    let (i, _) = text.match_indices(line).find(|(i, _)| {
        let after = &text[i + line.len()..];
        starts(*i) && (after.is_empty() || after.starts_with('\n'))
    })?;
    let after = &text[i + line.len()..];
    Some(join(&text[..i], after.strip_prefix('\n').unwrap_or(after)))
}
fn take_line(
    receipt: &Receipt,
    shell: &Path,
    line: &Line,
    say: &mut dyn FnMut(bool, String),
) -> Result<()> {
    let at = shell.display();
    if shell.exists() {
        let edited = edit_file(shell, &PLAIN, |text, _| {
            Ok(match without_line(text, &line.text) {
                Some(text) => Edit::Write(text, Outcome::Updated),
                None if text.contains(MARK) => Edit::Collision(String::new()),
                None => Edit::Write(text.into(), Outcome::Unchanged),
            })
        });
        match edited {
            Err(e) => {
                say(
                    true,
                    format!("{at} still has the line that ends with {MARK}: {e}"),
                );
                return Ok(());
            }
            Ok(Outcome::Collision(_)) => say(
                false,
                format!("Your own version of the line that ends with {MARK} stays in {at}"),
            ),
            Ok(_) if line.created && fs::read(shell).is_ok_and(|b| b.is_empty()) => {
                fs::remove_file(shell).at(at)?;
            }
            Ok(_) => {}
        }
    }
    receipt.note(|list| list.lines.remove(shell))
}
/// The app and the command sign in at the server they came from.
fn remember(receipt: &Receipt, store: &Store, origin: &str) -> Result<()> {
    let path = store.root().join(connect::SERVER_FILE);
    let text = format!("{origin}\n");
    match receipt.place(What::Server, &path, text.as_bytes(), 0o600) {
        Ok(Outcome::Collision(_)) if fs::read(&path).is_ok_and(|b| b != text.as_bytes()) => {
            commands::print_line(&format!("{} stays as you wrote it", path.display()))
        }
        placed => placed.map(drop),
    }
}

/// The command goes last, because only it can finish what did not work the first time.
async fn uninstall(store: &Store, homes: &Homes, data: &Path) -> Result<()> {
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let mut stays = connect::leave(store, homes, &receipt).await?;
    if stays {
        return Err(Error::invalid(
            "Zack stays for now, because it is not disconnected yet. See above, then run this again",
        ));
    }
    let mut said = vec![];
    let mut say = |stay: bool, text: String| {
        stays |= stay;
        said.push(text);
    };
    let lines = receipt.list().lines.clone();
    for (shell, line) in &lines {
        take_line(&receipt, shell, line, &mut say)?;
    }
    clear_staging(&receipt)?;
    let apps = receipt.list().apps.clone();
    take_data(&apps, data, &mut say);
    for app in &apps {
        take_app(&receipt, app, &mut say)?;
    }
    said.iter()
        .try_for_each(|text| commands::print_line(text))?;
    if stays {
        return Err(Error::invalid(
            "Zack stays for now, because not everything can be removed yet. See above, then run this again",
        ));
    }
    said.clear();
    let mut say = |_, text| said.push(text);
    let links = receipt.list().links.clone();
    for path in links.keys() {
        receipt.take_one(path, "zack command", &mut say)?;
    }
    receipt.take(What::Command, &mut say)?;
    receipt.take(What::Server, &mut say)?;
    connect::sweep(store.home())?;
    receipt.close()?;
    said.iter()
        .try_for_each(|text| commands::print_line(text))?;
    commands::print_line("Zack is removed")
}
fn program(app: &Path) -> PathBuf {
    match app.extension() {
        Some(_) => app.join("Contents/MacOS/zack-app"),
        None => app.into(),
    }
}
/// The app's copies of a workspace go. Edits that never reached the server exist nowhere else.
fn take_data(
    apps: &std::collections::BTreeSet<PathBuf>,
    data: &Path,
    say: &mut dyn FnMut(bool, String),
) {
    let ours = |p: &&PathBuf| p.extension().is_none() || is_zack(p);
    let viewer = apps.iter().filter(ours).map(|app| program(app));
    let viewer = viewer.filter(|p| p.is_file()).last();
    let files = fs::read_dir(data).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = files.map(|entry| entry.path()).collect();
    files.sort();
    let mut kept = String::new();
    for file in files {
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let hex = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_hexdigit());
        // The app names its files like this, and nothing else in there is its own.
        if !name.strip_suffix(".sqlite3").is_some_and(hex) {
            continue;
        }
        let asked = viewer
            .as_ref()
            .map(|viewer| Command::new(viewer).arg("--unsent").arg(&file).output());
        let sent = matches!(asked, Some(Ok(out)) if out.status.success() && out.stdout.trim_ascii() == b"[]");
        if sent {
            for part in ["", "-wal", "-shm"] {
                let _ = fs::remove_file(file.with_file_name(format!("{name}{part}")));
            }
        }
        if file.exists() {
            kept += &format!("\n  {}", file.display());
        }
    }
    let _ = fs::remove_file(data.join("theme"));
    if !kept.is_empty() {
        say(
            false,
            format!("These files hold edits that never reached the server, so they stay:{kept}"),
        );
    }
}
fn take_app(receipt: &Receipt, app: &Path, say: &mut dyn FnMut(bool, String)) -> Result<()> {
    let at = app.display();
    let bundle = app.extension().is_some();
    if app.exists() {
        if !bundle {
            let _ = Command::new(app).arg("--uninstall-linux").output();
        } else if !is_zack(app) {
            say(false, format!("{at} is another app now, so it stays"));
            return receipt.note(|list| list.apps.remove(app));
        } else if app.parent().is_some_and(writable) {
            let _ = fs::remove_dir_all(app);
        }
        if app.exists() {
            say(true, format!("The app is still in {at}"));
            return Ok(());
        }
    }
    receipt.note(|list| list.apps.remove(app))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_line_goes_and_nothing_else_changes() {
        let line = "export PATH=\"/b:$PATH\" # added by the Zack installer";
        for before in ["", "a", "a\n", "a\n\n", "\n"] {
            let end = if before.is_empty() || before.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            let ours = format!("{end}\n{line}\n");
            for after in ["", "b", "b\n", "\nb\n"] {
                // What comes later starts on a line of its own.
                let open = !before.is_empty() && !before.ends_with('\n') && !after.is_empty();
                let clean = [before, if open { "\n" } else { "" }, after].concat();
                let text = [before, &ours, after].concat();
                assert_eq!(without_line(&text, &ours), Some(clean), "{text:?}");
            }
        }
        let ours = format!("\n{line}\n");
        assert_eq!(
            without_line(&format!("a\n{line}\nb"), &ours).unwrap(),
            "a\nb"
        );
        assert_eq!(
            without_line(&format!("a\n\n{line}"), &ours).unwrap(),
            "a\n\n"
        );
        for own in [
            format!("a\n#{line}\n"),
            format!("{line} # mine\n"),
            "b".into(),
        ] {
            assert_eq!(without_line(&own, &ours), None, "{own:?}");
        }
    }
    #[test]
    fn an_app_is_zack_by_its_identifier_only() {
        let dir = std::env::temp_dir().join(unique("zack-plist"));
        fs::create_dir_all(dir.join("Contents")).unwrap();
        let key = |id: &str| format!("<key>CFBundleIdentifier</key>\n  <string>{id}</string>");
        for (text, ours) in [
            (key(ID), true),
            (format!("<!-- a -->{}", key(ID)), true),
            (key("io.github.duozokker.zack.notes"), false),
            (format!("{}<!--{}-->", key("org.example"), key(ID)), false),
            (format!("{}{}", key("org.example"), key(ID)), false),
            (format!("<key>Other</key><string>{ID}</string>"), false),
            (ID.into(), false),
        ] {
            fs::write(dir.join("Contents/Info.plist"), &text).unwrap();
            assert_eq!(is_zack(&dir), ours, "{text}");
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
