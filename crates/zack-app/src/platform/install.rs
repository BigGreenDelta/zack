//! Puts Zack on a device and takes it off again, on Linux and Windows. macOS needs neither, the app
//! is one bundle in Applications.
//!
//! rune-update brings an installer too, but it removes and replaces whole folders. This one only
//! touches what [`super::owned`] has on its list, and uses Rune for the parts of the system: the
//! registry, shortcuts, the desktop entry. An update stays Rune's work. Before it swaps the folders,
//! [`before_the_swap`] writes the next list and brings along what is not ours.
//!
//! Zack lives in a folder within a folder of its own, `zack-app/app` or `Zack\app`. Rune keeps its
//! downloads and half-finished swaps beside the inner one, so never beside somebody's files.
use super::{owned, update};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The inner folder.
const HOME: &str = "app";

/// Steps of an installer or a running update, which are this same binary with a flag. They exit.
pub(super) fn boot() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let first = args.first().and_then(|a| a.to_str()).unwrap_or_default();
    if first == "--apply-update"
        && let Err(e) = before_the_swap(&args)
    {
        eprintln!("zack-app: not updated: {e}");
        std::process::exit(1);
    }
    #[cfg(any(target_os = "linux", windows))]
    if let Some(done) = os::run(first, &args) {
        std::process::exit(match done {
            Ok(text) => {
                println!("{text}");
                0
            }
            Err(e) => {
                eprintln!("zack-app: {e}");
                1
            }
        });
    }
}

fn before_the_swap(args: &[OsString]) -> Result<(), String> {
    use rune_update::apply;
    if let Some(dir) = update::dir() {
        owned::sign(&dir);
    }
    if let Some(dir) = crate::app::data_dir() {
        super::leave::hold(&dir);
    }
    #[cfg(target_os = "linux")]
    if let Some(a) = apply::parse_linux_apply_argv(args).filter(|a| a.unpacked) {
        return owned::carry(&a.dest, &a.ready_dir.join(&a.staged_name), &a.version);
    }
    #[cfg(windows)]
    if let Some(a) = apply::parse_windows_apply_argv(args) {
        return owned::carry(&a.root, &a.staged, &a.version);
    }
    // A bundle is signed as a whole, nothing may be added to the next one.
    #[cfg(target_os = "macos")]
    if let Some(a) = apply::parse_macos_apply_argv(args)
        && let Some(dir) = crate::app::data_dir()
    {
        owned::rescue(&a.dest, &dir.join("kept"));
    }
    let _ = args;
    Ok(())
}

/// The folder this program is installed in, if [`super::owned`] has it on a list.
pub(super) fn root(exe: &Path) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    let up = if cfg!(windows) { 1 } else { 2 };
    let root = exe.ancestors().nth(up)?.to_path_buf();
    owned::Record::of(&root).map(|_| root)
}

/// What is left in the folder after Zack is gone, in words.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn gone(root: &Path, left: &[PathBuf]) -> String {
    match left.len() {
        0 => "Zack is removed. Your settings and unsent edits stay.".into(),
        n => format!(
            "Zack is removed. {n} files in {} are not from Zack and stay.",
            root.display()
        ),
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use crate::platform::{APP_ID, VERSION};
    use rune_update::linux::{unpacked, xdg};
    use std::fs;
    use std::process::{Command, Stdio};

    const BIN: &str = "zack-app";

    pub(super) fn run(first: &str, args: &[OsString]) -> Option<Result<String, String>> {
        let done = match first {
            "--install-linux" => options(&args[1..]).and_then(|(prefix, xdg)| {
                let at = place(prefix)?;
                install(
                    &at,
                    &std::env::current_exe().map_err(|e| e.to_string())?,
                    xdg,
                )?;
                Ok(format!("Zack {VERSION} is installed in {}", at.display()))
            }),
            "--uninstall-linux" => options(&args[1..]).and_then(|(prefix, _)| {
                let at = place(prefix)?;
                uninstall(&at).map(|left| gone(&at, &left))
            }),
            _ => return None,
        };
        Some(done)
    }
    fn options(args: &[OsString]) -> Result<(Option<PathBuf>, bool), String> {
        let (mut prefix, mut xdg) = (None, true);
        let mut args = args.iter();
        while let Some(a) = args.next() {
            let text = a.to_str().unwrap_or_default();
            if text == "--no-xdg" {
                xdg = false;
            } else if text == "--prefix" {
                prefix = Some(args.next().ok_or("--prefix needs a folder")?.into());
            } else if let Some(p) = text.strip_prefix("--prefix=") {
                prefix = Some(p.into());
            } else {
                return Err(format!("unknown flag {}", a.display()));
            }
        }
        Ok((prefix, xdg))
    }
    /// The installed folder for a prefix, or for none.
    fn place(prefix: Option<PathBuf>) -> Result<PathBuf, String> {
        let around = match prefix {
            Some(p) => std::path::absolute(p).map_err(|e| e.to_string())?,
            None => xdg::default_prefix(&update::linux()).ok_or("there is no home folder")?,
        };
        let root = around.join(HOME);
        if unpacked::is_forbidden_prefix(&root, &update::linux()) {
            return Err(format!("Zack does not install into {}", around.display()));
        }
        Ok(root)
    }

    /// The files of the package this program was started from: a folder with `bin` and `share`.
    fn package(exe: &Path) -> Vec<(PathBuf, String)> {
        let exe = exe.canonicalize().unwrap_or(exe.into());
        let mut out = vec![(exe.clone(), format!("bin/{BIN}"))];
        let Some(top) = exe.ancestors().nth(2) else {
            return out;
        };
        let mut add = |rel: String| {
            let from = top.join(&rel);
            if from.is_file() {
                out.push((from, rel));
            }
        };
        // By name, because the program may lie in a folder with other people's files.
        add("bin/zack".into());
        add(format!("share/applications/{APP_ID}.desktop"));
        for size in icon_sizes(top) {
            add(format!("share/icons/hicolor/{size}/apps/{BIN}.png"));
            add(format!("share/icons/hicolor/{size}/apps/{BIN}.svg"));
        }
        out
    }
    fn icon_sizes(top: &Path) -> Vec<String> {
        let dir = fs::read_dir(top.join("share/icons/hicolor"));
        let names = dir.into_iter().flatten().flatten();
        names
            .filter_map(|e| e.file_name().into_string().ok())
            .collect()
    }

    pub(super) fn install(root: &Path, exe: &Path, show: bool) -> Result<(), String> {
        let chose = xdg::default_prefix(&update::linux()).as_deref() != root.parent();
        owned::may_take(root, chose)?;
        let _alone = owned::lock(root).map_err(|e| e.to_string())?;
        let tree = root.with_file_name(format!(".new-{}", uuid::Uuid::new_v4().simple()));
        let done = fill(&tree, exe).and_then(|()| owned::place(&tree, root, VERSION));
        if let Err(e) = done {
            // Made a moment ago, under a name nobody else has.
            let _ = fs::remove_dir_all(&tree);
            return Err(format!("not installed in {}: {e}", root.display()));
        }
        command(root);
        if show {
            owned::show(root, entries(root)).map_err(|e| e.to_string())?;
            tell();
        }
        Ok(())
    }
    fn fill(tree: &Path, exe: &Path) -> std::io::Result<()> {
        for (from, rel) in package(exe) {
            let to = tree.join(rel);
            fs::create_dir_all(to.parent().unwrap_or(tree))?;
            fs::copy(from, to)?;
        }
        let cfg = update::linux();
        let note = unpacked::InstallReceipt {
            schema: unpacked::INSTALL_SCHEMA,
            channel: cfg
                .normalize_channel(cfg.effective_build_channel())
                .to_owned(),
            installed_at: 0,
            // Rune would write and remove those files by name. `owned::show` does it by digest.
            xdg_registered: false,
            installed_icons: Vec::new(),
        };
        unpacked::write_install_receipt(tree, &note).map_err(std::io::Error::other)
    }

    /// `~/.local/bin/zack-app`, unless something else has that name.
    fn command(root: &Path) {
        let Some(link) = xdg::local_bin_dir().map(|d| d.join(BIN)) else {
            return;
        };
        if owned::there(&link) {
            if !leads_to(&link, root) {
                eprintln!("{} is not from Zack and stays", link.display());
            }
            return;
        }
        let _ = fs::create_dir_all(link.parent().unwrap_or(root));
        if let Err(e) = std::os::unix::fs::symlink(root.join("bin").join(BIN), &link) {
            eprintln!("{}: {e}", link.display());
        }
    }
    fn leads_to(link: &Path, root: &Path) -> bool {
        fs::read_link(link).is_ok_and(|to| to == root.join("bin").join(BIN))
    }

    /// The desktop entry and the icons, for the menu, the dock and `zack://`.
    fn entries(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let Some(share) = xdg::xdg_data_home() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(text) = xdg::desktop_entry_content(root, &update::linux()) {
            let text = text.replace("=Development;", "=Office;ProjectManagement;");
            let at = share.join(format!("applications/{APP_ID}.desktop"));
            out.push((at, text.into_bytes()));
        }
        for size in icon_sizes(root) {
            let rel = format!("icons/hicolor/{size}/apps/{BIN}.png");
            if let Ok(bytes) = fs::read(root.join("share").join(&rel)) {
                out.push((share.join(rel), bytes));
            }
        }
        out
    }
    /// The desktop reads its caches, not the files.
    fn tell() {
        let Some(share) = xdg::xdg_data_home() else {
            return;
        };
        for (tool, flags, dir) in [
            ("update-desktop-database", &["-q"][..], "applications"),
            (
                "gtk-update-icon-cache",
                &["-q", "-t", "-f"],
                "icons/hicolor",
            ),
        ] {
            let mut run = Command::new(tool);
            run.args(flags).arg(share.join(dir));
            let _ = run.stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }
    /// After an update, the files outside the folder follow.
    pub(in crate::platform) fn refresh() {
        let Some(root) = std::env::current_exe().ok().and_then(|e| super::root(&e)) else {
            return;
        };
        let old = owned::Record::of(&root).is_some_and(|r| !r.outside.is_empty() && r.stale());
        if !old {
            return;
        }
        match owned::show(&root, entries(&root)) {
            Ok(()) => tell(),
            Err(e) => tracing::warn!("desktop entry not updated: {e}"),
        }
    }

    pub(super) fn uninstall(root: &Path) -> Result<Vec<PathBuf>, String> {
        if owned::Record::of(root).is_none() {
            return Err(format!(
                "there is no Zack in {}. Nothing was changed.",
                root.display()
            ));
        }
        let alone = owned::lock(root).map_err(|e| e.to_string())?;
        let left = owned::remove(root)?;
        if let Some(link) = xdg::local_bin_dir().map(|d| d.join(BIN))
            && leads_to(&link, root)
        {
            let _ = fs::remove_file(link);
        }
        tell();
        owned::unlock(root, alone);
        Ok(left)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The whole way with the real program of this test, below a folder of its own.
        #[test]
        fn installed_twice_and_removed_it_leaves_only_what_it_did_not_bring() {
            let lab = std::env::temp_dir().join(format!("zack-install-{}", uuid::Uuid::new_v4()));
            let share = lab.join("download/share/icons/hicolor/64x64/apps");
            fs::create_dir_all(&share).unwrap();
            fs::create_dir_all(lab.join("download/bin")).unwrap();
            fs::write(share.join("zack-app.png"), "icon").unwrap();
            fs::write(lab.join("download/bin/other"), "not ours").unwrap();
            let exe = lab.join("download/bin/zack-app");
            fs::write(&exe, "program").unwrap();
            let root = place(Some(lab.join("opt/zack"))).unwrap();
            install(&root, &exe, false).unwrap();
            assert!(!root.join("bin/other").exists());
            assert!(super::super::root(&root.join("bin/zack-app")).is_some());
            fs::write(root.join("notes.txt"), "mine").unwrap();
            fs::write(lab.join("opt/zack/.app.rollback-notes"), "mine").unwrap();
            install(&root, &exe, false).unwrap();
            assert_eq!(uninstall(&root).unwrap(), [PathBuf::from("notes.txt")]);
            assert_eq!(fs::read_to_string(root.join("notes.txt")).unwrap(), "mine");
            assert!(lab.join("opt/zack/.app.rollback-notes").exists());
            assert!(!root.join("bin").exists() && !root.join("share").exists());
            // Rune's own note alone proves nothing.
            let theirs = lab.join("theirs/app");
            fs::create_dir_all(theirs.join("bin")).unwrap();
            fill(&theirs, &exe).unwrap();
            assert!(install(&theirs, &exe, false).is_err() && uninstall(&theirs).is_err());
            assert!(theirs.join("bin/zack-app").exists());
            fs::remove_dir_all(lab).unwrap();
        }
    }
}
#[cfg(target_os = "linux")]
pub(super) use os::refresh;

#[cfg(windows)]
mod os {
    use super::*;
    use rune_update::win_install::{self as win, ProductSpec};
    use std::fs;
    use std::process::Command;
    use std::time::Duration;

    const EXE: &str = "zack-app.exe";

    #[derive(Default)]
    struct Flags {
        root: Option<PathBuf>,
        payload: Option<PathBuf>,
        wait: Option<u32>,
        desktop: bool,
        stay: bool,
        quiet: bool,
    }
    fn flags(args: &[OsString]) -> Result<Flags, String> {
        let mut f = Flags::default();
        let mut args = args.iter();
        while let Some(a) = args.next() {
            let mut value = || args.next().ok_or(format!("{} needs a value", a.display()));
            match a.to_str().unwrap_or_default() {
                "--root" => f.root = Some(value()?.into()),
                "--payload" => f.payload = Some(value()?.into()),
                "--wait" => f.wait = value()?.to_str().and_then(|v| v.parse().ok()),
                "--desktop-shortcut" => f.desktop = true,
                "--no-launch" => f.stay = true,
                "--quiet" => f.quiet = true,
                // Zack never removes what a person wrote.
                "--purge" => {}
                _ => return Err(format!("unknown flag {}", a.display())),
            }
        }
        Ok(f)
    }

    pub(super) fn run(first: &str, args: &[OsString]) -> Option<Result<String, String>> {
        // `rune bundle` looks for this mark before it makes a setup of a program.
        std::hint::black_box(&win::WIN_INSTALL_MARKER);
        let mode = ["--install-windows", "--uninstall", "--uninstall-cleanup"].contains(&first);
        let flags = match flags(&args[usize::from(mode)..]) {
            Ok(f) => f,
            Err(e) if mode => return Some(Err(e)),
            Err(_) => return None,
        };
        let quiet = flags.quiet;
        let done = match first {
            "--uninstall" => uninstall(flags),
            "--uninstall-cleanup" => clean(flags),
            _ => match install(flags) {
                // A plain start of the app.
                Ok(None) if !mode => return None,
                done => done.map(|text| text.unwrap_or_else(|| "There is no package".into())),
            },
        };
        // A person who double-clicked sees no console.
        if !quiet && let Err(e) = &done {
            use rune_update::dialog::{Kind, alert};
            alert(Kind::Error, "Zack", e);
        }
        Some(done)
    }

    /// The setup is this program with the package behind it.
    fn install(f: Flags) -> Result<Option<String>, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let packed = win::read_overlay_from_path(&exe)?;
        if packed.is_none() && f.payload.is_none() {
            return Ok(None);
        }
        let mut spec = update::product();
        if let Some(p) = &packed {
            spec.version.clone_from(&p.meta.version);
        }
        let chosen = f.root.as_deref().map(|r| r.join(HOME));
        let at = win::InstallLocation::resolve(&spec, chosen.as_deref())?;
        let root = at.root().to_path_buf();
        owned::may_take(&root, chosen.is_some())?;
        let _alone = owned::lock(&root).map_err(|e| e.to_string())?;
        if !at.close_running(Duration::from_secs(10), true) {
            return Err("Zack is still running. Quit it and start the installer again.".into());
        }
        let tree = root.with_file_name(format!(".new-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir(&tree).map_err(|e| format!("{}: {e}", tree.display()))?;
        let unpacked = match (&f.payload, &packed) {
            (Some(file), _) => win::extract_archive(file, &tree),
            (None, Some(p)) => fs::File::open(&exe)
                .map_err(|e| e.to_string())
                .and_then(|mut file| win::extract_overlay_payload(&mut file, p, &tree)),
            (None, None) => Err("there is no package".into()),
        };
        let done = unpacked.and_then(|()| {
            let top = top(&tree).ok_or("the package holds no Zack")?;
            at.revalidate(&spec)?;
            owned::place(&top, &root, &spec.version).map_err(|e| e.to_string())
        });
        // Made a moment ago, under a name nobody else has. Empty by now if all went well.
        win::remove_dir(&tree);
        done.map_err(|e| format!("Zack was not installed: {e}"))?;
        win::write_receipt(&spec, &root)?;
        win::register(&named(spec), &root, f.desktop)?;
        if !f.stay {
            let mut start = Command::new(root.join(EXE));
            start.current_dir(win::folders::profile().unwrap_or(std::env::temp_dir()));
            start.spawn().map_err(|e| e.to_string())?;
        }
        Ok(Some(format!("Zack is installed in {}", root.display())))
    }
    /// The archive holds the files, or one folder with them.
    fn top(tree: &Path) -> Option<PathBuf> {
        let below = fs::read_dir(tree).ok()?.flatten().map(|e| e.path());
        std::iter::once(tree.to_path_buf())
            .chain(below)
            .find(|d| d.join(EXE).is_file())
    }
    /// With a shortcut name nothing else has. Rune writes over whatever is there.
    fn named(spec: ProductSpec) -> ProductSpec {
        let root = win::installed_root(&spec).or_else(|| win::default_root(&spec));
        let taken = |name: &str| {
            [win::folders::programs(), win::folders::desktop()]
                .into_iter()
                .flatten()
                .map(|dir| dir.join(format!("{name}.lnk")))
                .filter(|link| owned::there(link))
                .any(|link| {
                    let to = win::shortcut::target_of(&link);
                    !root
                        .as_ref()
                        .is_some_and(|r| to.is_some_and(|to| win::same_path(&to, &r.join(EXE))))
                })
        };
        match NAMES.iter().find(|n| !taken(n)) {
            Some(name) => spec.with_shortcut_basename(*name),
            None => spec,
        }
    }
    const NAMES: [&str; 3] = [crate::platform::NAME, "Zack (app)", "Zack (app 2)"];

    fn uninstall(f: Flags) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let root = f
            .root
            .clone()
            .or_else(|| win::installed_root(&update::product()))
            .or_else(|| exe.parent().map(Path::to_path_buf))
            .ok_or("there is no Zack here")?;
        if owned::Record::of(&root).is_none() {
            return clean(Flags {
                root: Some(root),
                ..f
            });
        }
        let inside = |p: &Path| p.ancestors().any(|a| win::same_path(a, &root));
        if !inside(&exe) {
            return clean(Flags {
                root: Some(root),
                ..f
            });
        }
        // A running program cannot be deleted, so a copy does it.
        let pid = std::process::id();
        let copy = std::env::temp_dir().join(format!("zack-uninstall-{pid}.exe"));
        fs::copy(&exe, &copy).map_err(|e| e.to_string())?;
        let mut run = Command::new(copy);
        run.args(["--uninstall-cleanup", "--wait", &pid.to_string(), "--root"])
            .arg(&root)
            .current_dir(std::env::temp_dir());
        if f.quiet {
            run.arg("--quiet");
        }
        run.spawn().map_err(|e| e.to_string())?;
        Ok("Zack is being removed".into())
    }
    fn clean(f: Flags) -> Result<String, String> {
        if let Some(pid) = f.wait {
            for _ in 0..300 {
                if win::process_gone(pid) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let root = f.root.ok_or("--root is missing")?;
        if owned::Record::of(&root).is_none() {
            return Err(format!(
                "There is no Zack in {}. Nothing was changed.",
                root.display()
            ));
        }
        let alone = owned::lock(&root).map_err(|e| e.to_string())?;
        if !win::close_running(&root, Duration::from_secs(10)) {
            return Err("Zack is still running. Quit it and try again.".into());
        }
        for name in NAMES {
            win::unregister(&update::product().with_shortcut_basename(name), &root);
        }
        // Rune's own notes name what it left beside the folder: a downloaded update and its locks.
        if let Some(ready) = win::read_stage_receipt(&root) {
            win::remove_dir(&root.with_file_name(ready.dir));
            win::clear_stage_receipt(&root, None);
        }
        let left = owned::remove(&root)?;
        owned::unlock(&root, alone);
        if !left.is_empty() && !f.quiet {
            use rune_update::dialog::{Kind, alert};
            alert(Kind::Info, "Zack", &gone(&root, &left));
        }
        Ok(gone(&root, &left))
    }
}
