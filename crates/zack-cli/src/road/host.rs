//! What answers on the computer that is visited. The road knows only the trait `Host`, so another
//! program can take this over later.
use super::here::Group;
use crate::{os, profile::var, terms};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, PoisonError},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    sync::{mpsc, oneshot},
};

/// What to run.
#[derive(Debug, PartialEq, Eq)]
pub enum Run {
    /// Something for the shell, as `ssh` sends it.
    Line(String),
    /// A program with its arguments, from `zack on`. Each system has rules of its own for one line, and
    /// PowerShell changes the bytes that go through it.
    Words(Vec<String>),
}
impl Run {
    const WORDS: &str = "zack-words ";
    pub fn words(all: &[String]) -> String {
        format!("{}{}", Self::WORDS, serde_json::json!(all))
    }
    pub fn read(line: &str) -> Self {
        let words = line.strip_prefix(Self::WORDS);
        let words = words.and_then(|words| serde_json::from_str::<Vec<String>>(words).ok());
        match words.filter(|words| !words.is_empty()) {
            Some(words) => Self::Words(words),
            None => Self::Line(line.into()),
        }
    }
    /// The program and its arguments.
    fn parts(&self, shell: &OsString) -> (OsString, Vec<OsString>) {
        let line = match self {
            Self::Line(line) => line.clone(),
            Self::Words(words) => {
                if cfg!(windows)
                    && let Some(program) = found(&words[0])
                {
                    return (program.into(), words[1..].iter().map(Into::into).collect());
                }
                let words: Vec<_> = words
                    .iter()
                    .map(|word| quoted(word, cfg!(windows)))
                    .collect();
                // PowerShell takes a word with quotes for a text and not for a program.
                format!(
                    "{}{}",
                    if cfg!(windows) { "& " } else { "" },
                    words.join(" ")
                )
            }
        };
        (shell.clone(), os::shell_line(&line))
    }
}
/// The program with this name, here or beside this `zack`.
fn found(name: &str) -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()?
        .with_file_name(format!("{name}.exe"));
    [os::program(name), beside]
        .into_iter()
        .find(|file| os::runnable(file))
}
/// One word for the shell.
fn quoted(word: &str, powershell: bool) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_./=:+".contains(&b);
    match (!word.is_empty() && word.bytes().all(plain), powershell) {
        (true, _) => word.into(),
        (false, true) => format!("'{}'", word.replace('\'', "''")),
        (false, false) => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// What a visitor asks for.
#[derive(Default)]
pub struct Start {
    /// Without one it is the shell of the user.
    pub run: Option<Run>,
    pub terminal: Option<Terminal>,
    pub env: Vec<(String, String)>,
}
pub struct Terminal {
    pub kind: String,
    pub size: Size,
}
#[derive(Clone, Copy)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}
pub enum Said {
    Out(Vec<u8>),
    Error(Vec<u8>),
}
/// Something that runs for a visitor.
pub struct Work {
    /// What the visitor types. Nothing more comes once this is dropped.
    pub input: mpsc::Sender<Vec<u8>>,
    /// Ends when nobody can say anything any more.
    pub output: mpsc::Receiver<Said>,
    pub ended: oneshot::Receiver<u32>,
    pub resize: Box<dyn Fn(Size) + Send + Sync>,
    pub end: End,
}
/// Set for all that runs in a visit.
pub const VISIT: &str = "ZACK_ROAD_VISIT";
/// Ends the work with everything it started, however this is lost.
pub struct End {
    pid: u32,
    /// Tells it apart from a later process of the same number.
    born: Option<String>,
    /// The name of its terminal.
    terminal: Option<PathBuf>,
    held: os::Held,
}
pub trait Host: Send + Sync + 'static {
    fn start(&self, what: Start) -> io::Result<Work>;
    /// The program that sends and takes files for `scp` and `sftp`, if there is one.
    fn files(&self) -> Option<String>;
}

/// How often one side may be ahead of the other.
const AHEAD: usize = 16;
const PART: usize = 32 * 1024;

/// A shell of this user, as `sshd` would give it.
pub struct Shell;
impl Host for Shell {
    fn start(&self, what: Start) -> io::Result<Work> {
        match what.terminal {
            Some(terminal) => in_terminal(what.run, what.env, &terminal),
            None => alone(what.run, what.env),
        }
    }
    fn files(&self) -> Option<String> {
        const PLACES: [&str; 6] = [
            "C:/Windows/System32/OpenSSH/sftp-server.exe",
            "/usr/lib/openssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/libexec/sftp-server",
            "/usr/lib/ssh/sftp-server",
            "/usr/lib/sftp-server",
        ];
        let found = PLACES.into_iter().find(|file| os::runnable(file.as_ref()));
        found.map(str::to_owned)
    }
}
impl End {
    /// Tells everything of it that the visitor is gone. What was made to outlive that does.
    pub fn left(&self) {
        self.end(false);
    }
    /// Nothing of it goes on.
    pub fn now(&self) {
        self.end(true);
    }
    fn of(pid: Option<u32>, terminal: Option<PathBuf>) -> io::Result<Self> {
        let pid = pid.ok_or(io::ErrorKind::NotFound)?;
        Ok(Self {
            pid,
            born: os::session_of(pid),
            terminal,
            held: os::hold_pid(pid)?,
        })
    }
    /// Enough to end it from another process.
    pub fn group(&self) -> Group {
        Group {
            pid: self.pid,
            born: self.born.clone(),
            terminal: self.terminal.clone(),
        }
    }
    fn end(&self, hard: bool) {
        self.group().end(hard);
        self.held.end();
    }
}

/// The environment of a new sign-in, and nothing of what the listener was started with.
fn surroundings(env: Vec<(String, String)>) -> Vec<(OsString, OsString)> {
    let mut clean = Command::new("env");
    terms::clean(&mut clean);
    let kept = clean.get_envs();
    let kept = kept.filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())));
    // Whoever visits is not in the sign-in at the screen, and says itself which language it wants.
    let own = |name: &OsString| {
        let name = name.to_string_lossy();
        let not = ["XDG_SE", "XDG_VTNR", "XDG_CURRENT", "LC_", "TERM", "SSH_"];
        !not.iter().any(|start| os::name_begins(&name, start))
    };
    let mut all: Vec<(OsString, OsString)> = kept.filter(|(name, _)| own(name)).collect();
    // `ZACK_HOME` leads to this listener's folder, which is not always the usual one.
    all.extend(var("ZACK_HOME").map(|dir| ("ZACK_HOME".into(), dir.into())));
    // Whoever comes can use this very `zack`, also when the usual places do not have it.
    if let Some(bin) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
    {
        let path = all
            .iter_mut()
            .find(|(name, _)| name.eq_ignore_ascii_case("PATH"));
        if let Some((_, path)) = path {
            let places = std::env::split_paths(path).chain([bin.to_owned()]);
            if let Ok(all) = std::env::join_paths(places) {
                *path = all;
            }
        }
    }
    let env = env.into_iter().chain([(VISIT.into(), "1".into())]);
    all.extend(env.map(|(name, value)| (name.into(), value.into())));
    all
}

fn in_terminal(
    run: Option<Run>,
    env: Vec<(String, String)>,
    terminal: &Terminal,
) -> io::Result<Work> {
    let failed = |e: Box<dyn std::error::Error + Send + Sync>| io::Error::other(e);
    let pair = native_pty_system().openpty(size(terminal.size));
    let pair = pair.map_err(|e| failed(e.into()))?;
    let shell = os::shell();
    let mut builder = match &run {
        // A name with a dash before it makes it a shell of a sign-in.
        None if cfg!(unix) => CommandBuilder::new_default_prog(),
        None => CommandBuilder::new(&shell),
        Some(run) => {
            let (program, args) = run.parts(&shell);
            let mut builder = CommandBuilder::new(program);
            builder.args(args);
            builder
        }
    };
    builder.env_clear();
    for (name, value) in surroundings(env) {
        builder.env(name, value);
    }
    builder.env("TERM", &terminal.kind);
    builder.env("SHELL", &shell);
    if let Some(home) = os::home() {
        builder.cwd(home);
    }
    #[cfg(unix)]
    builder.umask(Some(os::usual_umask() as _));
    let mut child = pair
        .slave
        .spawn_command(builder)
        .map_err(|e| failed(e.into()))?;
    // Or the end of the shell would not end the output.
    drop(pair.slave);
    #[cfg(unix)]
    let name = pair.master.tty_name();
    #[cfg(windows)]
    let name = None;
    // Whatever cannot be ended later does not begin.
    let end = End::of(child.process_id(), name).inspect_err(|_| drop(child.kill()))?;
    let read = pair
        .master
        .try_clone_reader()
        .map_err(|e| failed(e.into()))?;
    let write = pair.master.take_writer().map_err(|e| failed(e.into()))?;
    let (said, output) = mpsc::channel(AHEAD);
    let (input, typed) = mpsc::channel(AHEAD);
    std::thread::spawn(move || read_all(read, &said));
    std::thread::spawn(move || write_all(write, typed));
    let master = Arc::new(Mutex::new(Some(pair.master)));
    let (tell, ended) = oneshot::channel();
    std::thread::spawn({
        let master = master.clone();
        move || {
            let status = child.wait();
            let _ = tell.send(status.map_or(1, |status| status.exit_code()));
            // Windows ends the output only with this.
            if cfg!(windows) {
                held(&master).take();
            }
        }
    });
    Ok(Work {
        input,
        output,
        ended,
        resize: Box::new(move |to| {
            if let Some(master) = &*held(&master) {
                let _ = master.resize(size(to));
            }
        }),
        end,
    })
}
type Master = Mutex<Option<Box<dyn MasterPty + Send>>>;
fn held(master: &Master) -> std::sync::MutexGuard<'_, Option<Box<dyn MasterPty + Send>>> {
    master.lock().unwrap_or_else(PoisonError::into_inner)
}
fn size(size: Size) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.columns,
        pixel_width: 0,
        pixel_height: 0,
    }
}
fn read_all(mut from: impl Read, said: &mpsc::Sender<Said>) {
    let mut part = vec![0; PART];
    // Linux reports the end of a terminal as an error.
    while let Ok(n @ 1..) = from.read(&mut part) {
        if said.blocking_send(Said::Out(part[..n].to_vec())).is_err() {
            return;
        }
    }
}
fn write_all(mut to: impl Write, mut typed: mpsc::Receiver<Vec<u8>>) {
    while let Some(part) = typed.blocking_recv() {
        if to.write_all(&part).and_then(|()| to.flush()).is_err() {
            return;
        }
    }
}

fn alone(run: Option<Run>, env: Vec<(String, String)>) -> io::Result<Work> {
    let shell = os::shell();
    let parts = run.map(|run| run.parts(&shell));
    let (program, args) = parts.unwrap_or_else(|| (shell.clone(), vec![]));
    let mut command = Command::new(program);
    command.args(args);
    command.env_clear().envs(surroundings(env));
    command.env("SHELL", &shell);
    if let Some(home) = os::home() {
        command.current_dir(home);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    os::own_session(&mut command);
    let mut child = tokio::process::Command::from(command).spawn()?;
    let end = End::of(child.id(), None).inspect_err(|_| drop(child.start_kill()))?;
    let (said, output) = mpsc::channel(AHEAD);
    let (input, mut typed) = mpsc::channel::<Vec<u8>>(AHEAD);
    if let Some(mut stdin) = child.stdin.take() {
        tokio::spawn(async move {
            while let Some(part) = typed.recv().await {
                if stdin.write_all(&part).await.is_err() {
                    return;
                }
            }
        });
    }
    if let Some(out) = child.stdout.take() {
        tokio::spawn(pass(out, said.clone(), Said::Out));
    }
    if let Some(error) = child.stderr.take() {
        tokio::spawn(pass(error, said, Said::Error));
    }
    let (tell, ended) = oneshot::channel();
    tokio::spawn(async move {
        let status = child.wait().await;
        let _ = tell.send(status.map_or(1, |status| u32::from(os::exit_code(status))));
    });
    Ok(Work {
        input,
        output,
        ended,
        resize: Box::new(|_| {}),
        end,
    })
}
async fn pass(
    mut from: impl AsyncRead + Unpin,
    said: mpsc::Sender<Said>,
    kind: fn(Vec<u8>) -> Said,
) {
    let mut part = vec![0; PART];
    while let Ok(n @ 1..) = from.read(&mut part).await {
        if said.send(kind(part[..n].to_vec())).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_stay_words_in_the_other_shell() {
        for (word, unix, powershell) in [
            ("ls", "ls", "ls"),
            ("a b", "'a b'", "'a b'"),
            ("it's", "'it'\\''s'", "'it''s'"),
            ("", "''", "''"),
            ("$HOME", "'$HOME'", "'$HOME'"),
            ("a,b", "'a,b'", "'a,b'"),
        ] {
            assert_eq!(
                [quoted(word, false), quoted(word, true)],
                [unix, powershell]
            );
        }
        let words = ["printf", "%s", "a  \"b\""].map(str::to_owned);
        assert_eq!(Run::read(&Run::words(&words)), Run::Words(words.into()));
        for line in ["ls -la", "zack-words", "zack-words []", "zack-words x"] {
            assert_eq!(Run::read(line), Run::Line(line.into()));
        }
    }
}
