//! Runs `zack` in a terminal of this computer, for what needs a person in front of one.
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

/// Opens the usual terminal with `zack <args>` in it. It stays open afterwards, so that one can read
/// what it says. `false`: there is none that this knows.
pub fn open(zack: &Path, args: &[&str]) -> bool {
    start(zack, args).is_some()
}
/// Nobody waits for it, and nothing of it stays behind as a dead process.
#[cfg(unix)]
pub(super) fn spawn(command: &mut Command) -> Option<()> {
    let null = std::process::Stdio::null;
    let child = command.stdin(null()).stdout(null()).stderr(null());
    let mut child = zack_proto::fork::patiently(|| child.spawn()).ok()?;
    std::thread::spawn(move || child.wait());
    Some(())
}
#[cfg(target_os = "macos")]
fn start(zack: &Path, args: &[&str]) -> Option<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let word = |word: &str| format!("'{}'", word.replace('\'', "'\\''"));
    let line = [zack.to_str()?].into_iter().chain(args.iter().copied());
    let line: Vec<_> = line.map(word).collect();
    // Terminal runs a file with this ending, and asks for no permission to do so.
    let name = format!("zack-{}.command", uuid::Uuid::new_v4().simple());
    let file = std::env::temp_dir().join(name);
    let mut options = std::fs::OpenOptions::new();
    let mut out = options
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&file)
        .ok()?;
    let text = format!("#!/bin/sh\nrm -f \"$0\"\nclear\nexec {}\n", line.join(" "));
    out.write_all(text.as_bytes()).ok()?;
    drop(out);
    spawn(Command::new("/usr/bin/open").arg(file))
}
#[cfg(all(unix, not(target_os = "macos")))]
fn start(zack: &Path, args: &[&str]) -> Option<()> {
    /// Terminals, and what each wants before the command that it runs.
    const ALL: [(&str, &[&str]); 13] = [
        ("xdg-terminal-exec", &[]),
        ("x-terminal-emulator", &["-e"]),
        ("ptyxis", &["--"]),
        ("kgx", &["--"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("ghostty", &["-e"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("wezterm", &["start", "--"]),
        ("foot", &[]),
        ("xterm", &["-e"]),
    ];
    const STAYS: &str = "\"$0\" \"$@\"; printf '\\nPress Enter to close this window.'; read _";
    let own = std::env::var("TERMINAL").ok();
    let own = own.as_deref().map(|own| (own, &["-e"][..]));
    let path = std::env::var_os("PATH")?;
    let there = |name: &str| std::env::split_paths(&path).any(|dir| dir.join(name).is_file());
    let mut all = own.into_iter().chain(ALL).filter(|(name, _)| there(name));
    all.find_map(|(name, before)| {
        let mut command = Command::new(name);
        command.args(before).args(["sh", "-c", STAYS]);
        spawn(command.arg(zack).args(args))
    })
}
#[cfg(windows)]
fn start(zack: &Path, args: &[&str]) -> Option<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let zack = zack.to_str()?;
    // Whatever `cmd` reads as a sign of its own is in no path of ours.
    if zack.contains(['"', '%', '&', '^']) {
        return None;
    }
    let mut command = std::process::Command::new("cmd.exe");
    command.raw_arg(format!("/k \"\"{zack}\" {}\"", args.join(" ")));
    command.creation_flags(CREATE_NEW_CONSOLE);
    command.spawn().ok().map(drop)
}
