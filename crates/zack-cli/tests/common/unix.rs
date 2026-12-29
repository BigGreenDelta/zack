//! What the tests ask of the system, for Unix. `windows.rs` has the same functions.
use super::script::program;
use std::{
    fs, io,
    os::{
        fd::OwnedFd,
        unix::fs::{DirBuilderExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::net::unix::pipe;

/// A program at a place that nobody has to have.
pub const EXE: &str = "/opt/zack/bin/zack";
/// How the refusal of a folder, and of a file, says what helps.
pub const CLOSE_FOLDER: &str = "chmod go-w";
pub const CLOSE_FILE: &str = "chmod 600";
/// How std says that a program ended with a number.
pub const ENDED: &str = "exit status: ";
/// The first process of all, which runs as long as the system.
pub const FIRST: u32 = 1;
/// The files that start the listener of `test-0a1b2c3d`, on Linux and on a Mac.
pub const LISTENERS: [&str; 2] = [
    ".config/systemd/user/zack-test-0a1b2c3d.service",
    "Library/LaunchAgents/io.github.duozokker.zack.listener.test-0a1b2c3d.plist",
];
/// Why a file cannot go that `keep` holds.
pub const KEPT: &str = "Permission denied";
/// What a program that nobody asked anything of has for a home.
pub const HOME: &str = "HOME";

pub fn private_folder(path: &Path) {
    fs::DirBuilder::new().mode(0o700).create(path).unwrap();
}
pub fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}
pub fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}
/// Nobody can take this file away until the end of what this returns.
pub fn keep(file: &Path) -> impl Drop + use<> {
    struct Kept(PathBuf);
    impl Drop for Kept {
        fn drop(&mut self) {
            chmod(&self.0, 0o755);
        }
    }
    let dir = file.parent().unwrap().to_owned();
    chmod(&dir, 0o555);
    Kept(dir)
}
/// Takes a link to a folder away again.
pub fn unlink_folder(link: &Path) {
    fs::remove_file(link).unwrap();
}
/// The clients of a test, and those of nobody else.
pub fn path_with(bin: &Path) -> String {
    format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display())
}
pub fn prepare(_: &mut tokio::process::Command) {}

/// Asks a program to end.
pub async fn terminate(pid: u32) {
    let pid = pid.to_string();
    let mut kill = tokio::process::Command::new("kill");
    assert!(kill.args(["-TERM", &pid]).status().await.unwrap().success());
}
/// A program that runs until somebody ends it.
pub fn running() -> tokio::process::Child {
    let mut sleep = tokio::process::Command::new("sleep");
    sleep.arg("300").kill_on_drop(true).spawn().unwrap()
}
/// A program that ends at once.
pub fn ending() -> std::process::Child {
    std::process::Command::new("true").spawn().unwrap()
}
/// A place for output that takes none.
pub fn full(command: &mut tokio::process::Command) {
    let full = fs::OpenOptions::new().write(true).open("/dev/full");
    command.stdout(full.unwrap());
}

/// Pipes that a reply can wait at: behind another reply, and full to the last byte.
pub const PIPES: [bool; 2] = [false, true];
/// Output for a program, what reads it, and the end that `fill` needs.
pub fn pipe() -> (Stdio, pipe::Receiver, OwnedFd) {
    let (write, read) = pipe::pipe().unwrap();
    let write = write.into_blocking_fd().unwrap();
    (write.try_clone().unwrap().into(), read, write)
}
pub async fn fill(write: OwnedFd) {
    let write = pipe::Sender::from_owned_fd(write).unwrap();
    write.writable().await.unwrap();
    let filled = std::iter::from_fn(|| write.try_write(b"\n").ok()).count();
    assert!(filled >= 4096, "{filled}");
    // The program has the same open file.
    write.into_blocking_fd().unwrap();
}

fn sh(script: &str) -> Vec<String> {
    ["sh", "-c", script, "sh"].map(str::to_owned).to_vec()
}
/// Prints how long API_KEY is, a secret in two parts, how many variables of Zack it has and its
/// argument, the key itself as an error, and ends with 7.
pub fn careless() -> Vec<String> {
    sh(
        r#"printf 'len=%s ' ${#API_KEY}; printf 's3cr3t-can'; sleep 0.1; printf 'ary-value.'; echo "$API_KEY" >&2; env | grep -c '^ZACK_'; echo "$1"; exit 7"#,
    )
}
/// Prints the variable PW.
pub fn prints_pw() -> Vec<String> {
    sh("echo $PW")
}
/// Makes the file, says "bye" when it is asked to end, and ends with 3.
pub fn says_bye(ready: &Path) -> Vec<String> {
    sh(&format!(
        "trap 'echo bye; exit 3' TERM; : > '{}'; while :; do sleep 0.05; done",
        ready.display()
    ))
}
/// A `claude` that notes in `home` how it was started. It needs a moment before it writes the text,
/// its last argument, down as `record` says, with the time for `%t`. It is on the list of open
/// sessions while it runs.
pub fn claude(home: &Path, record: &str) {
    program(
        &home.join("bin/claude"),
        &format!(
            "#!/bin/sh\nfor text; do :; done\ntext=$(printf %s \"$text\" | sed 's/\"/\\\\\"/g')\necho \"$*\" >> '{}/starts'\nme=\"$CLAUDE_CONFIG_DIR/sessions/$$.json\"\necho \"{{\\\"pid\\\":$$,\\\"sessionId\\\":\\\"$3\\\",\\\"cwd\\\":\\\"/\\\"}}\" > \"$me\"\nenv >> '{0}/env'\nif [ -e '{0}/leaves' ]; then sleep 300 & echo $! >> '{0}/leaves'; env -u ZACK_RUN sleep 300 & echo $! >> '{0}/leaves'; fi\nsleep 0.2\nwhile [ -e '{0}/slow' ]; do sleep 0.1; done\nprintf '{}\\n' \"$text\" >> \"$CLAUDE_CONFIG_DIR/projects/p/$3.jsonl\"\nwhile [ -e '{0}/busy' ]; do sleep 0.1; done\nrm -f \"$me\"\n",
            home.display(),
            // At the end of its second, so never before the start.
            record.replace("%t", r#"'"$(date -u +%Y-%m-%dT%H:%M:%S.999Z)"'"#)
        ),
    );
}
/// A `t3` that notes in the folder of T3 Code how it was called and what it was to send. It shows
/// the files `thread` and `threads`, or fails like one that finds no T3 Code. With `torn` it takes a message and
/// fails all the same, with `slow` it needs a moment and notes in `order` when, and with `hangs` it
/// does not come back.
pub fn t3(home: &Path) {
    program(
        &home.join("bin/t3"),
        r#"#!/bin/sh
cd "$T3CODE_HOME" || exit 1
echo "$*" >> calls
[ ! -e hangs ] || exec sleep 60
[ -e thread ] || exit 1
case "$2" in
show) cat thread;;
list) cat threads;;
send)
    [ ! -e slow ] || { echo begin >> order; sleep 1; echo end >> order; }
    cat >> sent; echo >> sent; [ ! -e torn ];;
esac
"#,
    );
}
