//! A client and a session over pipes: what crosses the stream, what a level refuses, and that the end is the end.

use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use zack_hands::{Call, Client, Event, Level, Session, Stopped, Why};

struct Pair {
    client: Client,
    session: Session,
    serving: JoinHandle<Stopped>,
    /// An empty folder of this test, removed with it.
    folder: Folder,
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

fn pair(name: &str, level: Level, time: Option<Duration>) -> Pair {
    let folder = std::env::temp_dir().join(format!("zack-hands-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (far_input, near_output) = io::pipe().unwrap();
    let (near_input, far_output) = io::pipe().unwrap();
    let session = Session::new(level, time);
    let serving = {
        let session = session.clone();
        thread::spawn(move || session.serve(far_input, far_output))
    };
    Pair {
        client: Client::new(near_input, near_output),
        session,
        serving,
        folder: Folder(folder),
    }
}

impl Pair {
    fn ask(&self, json: Value) -> Result<Value, String> {
        let answer = self.client.ask(json, Vec::new());
        answer
            .map(|frame| frame.json)
            .map_err(|failure| failure.code)
    }

    /// Runs a line in the shell there: its exit code and what it printed.
    fn exec(&self, command: &str) -> Result<(i64, String), String> {
        let json = json!({ "op": "exec", "command": command, "cwd": self.folder.path("") });
        let call = self
            .client
            .start(json, Vec::new())
            .map_err(|failure| failure.code)?;
        let mut printed = Vec::new();
        loop {
            match call.next().map_err(|failure| failure.code)? {
                Event::Event(frame) => printed.extend(frame.payload),
                Event::Done(frame) => {
                    let printed = String::from_utf8(printed).unwrap();
                    return Ok((frame.json["exitCode"].as_i64().unwrap(), printed));
                }
            }
        }
    }

    /// A program that would run for ten minutes and writes a file each moment it does.
    fn beating(&self) -> Call {
        let file = self.folder.path("beat");
        let command = if cfg!(windows) {
            format!(
                "while ($true) {{ Add-Content -Path '{file}' x; Start-Sleep -Milliseconds 100 }}"
            )
        } else {
            format!("while :; do echo x >> '{file}'; sleep 0.1; done")
        };
        let json = json!({ "op": "exec", "command": command, "cwd": self.folder.path("") });
        let call = self.client.start(json, Vec::new()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !Path::new(&file).exists() {
            assert!(Instant::now() < deadline, "the program never ran");
            thread::sleep(Duration::from_millis(50));
        }
        call
    }

    fn beats(&self) -> u64 {
        std::fs::metadata(self.folder.path("beat")).unwrap().len()
    }

    /// The program is gone and nothing is answered any more.
    fn assert_over(&self) {
        let beats = self.beats();
        thread::sleep(Duration::from_millis(500));
        assert_eq!(self.beats(), beats, "nothing runs any more");
        assert_eq!(self.exec("echo hello").unwrap_err(), "ended");
        assert_eq!(self.ask(json!({ "op": "hello" })).unwrap_err(), "ended");
    }
}

#[test]
fn files_and_commands_cross_the_stream() {
    let pair = pair("cross", Level::Work, None);
    let hello = pair.client.hello().unwrap();
    assert_eq!(hello["level"], "work");
    assert_eq!(hello["secondsLeft"], Value::Null);
    let file = pair.folder.path("deep/er/file");
    let content: Vec<u8> = (0..3_000_000u32).map(|index| (index % 251) as u8).collect();
    pair.client.write(&file, &content).unwrap();
    assert!(std::fs::read(&file).unwrap() == content);
    assert!(pair.client.read(&file).unwrap() == content);
    let (code, printed) = pair.exec("echo hello").unwrap();
    assert_eq!((code, printed.trim()), (0, "hello"));
    assert_eq!(pair.exec("exit 7").unwrap().0, 7);
    let missing = pair.client.read(&pair.folder.path("missing"));
    assert_eq!(missing.unwrap_err().code, "ENOENT");
}

#[test]
fn a_program_reads_what_is_sent_to_it() {
    let pair = pair("process", Level::Work, None);
    let sort = if cfg!(windows) {
        r"C:\Windows\System32\sort.exe"
    } else {
        "sort"
    };
    let json = json!({ "op": "process", "argv": [sort], "cwd": pair.folder.path("") });
    let call = pair.client.start(json, Vec::new()).unwrap();
    assert!(matches!(call.next(), Ok(Event::Event(frame)) if frame.json["kind"] == "started"));
    for line in ["pear\n", "apple\n"] {
        let json = json!({ "op": "processWrite", "target": call.id() });
        pair.client.ask(json, line.into()).unwrap();
    }
    pair.ask(json!({ "op": "processCloseStdin", "target": call.id() }))
        .unwrap();
    let mut printed = Vec::new();
    while let Event::Event(frame) = call.next().unwrap() {
        printed.extend(frame.payload);
    }
    let printed = String::from_utf8(printed).unwrap();
    assert_eq!(
        printed.split_whitespace().collect::<Vec<_>>(),
        ["apple", "pear"]
    );
}

#[test]
fn a_look_reads_and_refuses_everything_else() {
    let pair = pair("look", Level::Look, None);
    let file = pair.folder.path("file");
    std::fs::write(&file, "content").unwrap();
    assert_eq!(pair.client.hello().unwrap()["level"], "look");
    assert_eq!(pair.client.read(&file).unwrap(), b"content");
    let list = json!({ "op": "listFiles", "path": pair.folder.path("") });
    assert_eq!(
        pair.client.ask(list, Vec::new()).unwrap().payload,
        b"ffile\0"
    );
    let other = pair.folder.path("other");
    for request in [
        json!({ "op": "exec", "command": "echo hello", "cwd": "/" }),
        json!({ "op": "exec", "argv": ["whoami"], "cwd": "/" }),
        json!({ "op": "process", "argv": ["whoami"], "cwd": "/" }),
        json!({ "op": "pty", "cwd": "/", "cols": 80, "rows": 24 }),
        json!({ "op": "ptyWrite", "target": 1 }),
        json!({ "op": "ptyResize", "target": 1, "cols": 80, "rows": 24 }),
        json!({ "op": "ptyForeground", "target": 1 }),
        json!({ "op": "processWrite", "target": 1 }),
        json!({ "op": "processCloseStdin", "target": 1 }),
        json!({ "op": "write", "path": other }),
        json!({ "op": "write", "path": other, "append": true }),
        json!({ "op": "write", "path": other, "stage": true, "size": 0 }),
        json!({ "op": "writeChunk", "handle": 1 }),
        json!({ "op": "stageChunk", "handle": 1, "offset": 0 }),
        json!({ "op": "commit", "handle": 1 }),
        json!({ "op": "truncate", "path": file, "size": 0 }),
        json!({ "op": "fsync", "path": file }),
        json!({ "op": "fsyncdir", "path": pair.folder.path("") }),
        json!({ "op": "rename", "path": file, "to": other }),
        json!({ "op": "mkdir", "path": other }),
        json!({ "op": "mkdtemp", "path": other }),
        json!({ "op": "rm", "path": file }),
        json!({ "op": "of tomorrow" }),
        json!({}),
        json!(null),
    ] {
        assert_eq!(pair.ask(request.clone()).unwrap_err(), "EPERM", "{request}");
    }
    let names: Vec<_> = std::fs::read_dir(&pair.folder.0).unwrap().collect();
    assert_eq!(names.len(), 1);
    assert_eq!(std::fs::read(&file).unwrap(), b"content");
}

#[test]
fn the_end_of_the_time_stops_what_runs() {
    let pair = pair("time", Level::Work, Some(Duration::from_secs(20)));
    let left = pair.client.hello().unwrap()["secondsLeft"]
        .as_u64()
        .unwrap();
    assert!((1..=20).contains(&left));
    let _call = pair.beating();
    let stopped = pair.client.wait().unwrap();
    assert_eq!(
        stopped,
        Stopped {
            why: Why::Time,
            left: 0
        }
    );
    assert_eq!(pair.session.left(), Some(Duration::ZERO));
    pair.assert_over();
    assert_eq!(pair.serving.join().unwrap().why, Why::Time);
}

#[test]
fn the_client_ends_it_and_hears_that_everything_stopped() {
    let pair = pair("end", Level::Work, None);
    let _call = pair.beating();
    assert_eq!(
        pair.client.end().unwrap(),
        Stopped {
            why: Why::Asked,
            left: 0
        }
    );
    pair.assert_over();
}

#[test]
fn the_machine_ends_it_and_both_sides_know() {
    let pair = pair("here", Level::Work, None);
    let _call = pair.beating();
    let stopped = pair.session.end();
    assert_eq!(
        stopped,
        Stopped {
            why: Why::Asked,
            left: 0
        }
    );
    assert_eq!(pair.client.wait().unwrap(), stopped);
    pair.assert_over();
}

#[test]
fn a_closed_stream_ends_it() {
    let (far_input, near_output) = io::pipe().unwrap();
    let (_near_input, far_output) = io::pipe().unwrap();
    drop(near_output);
    let session = Session::new(Level::Work, None);
    assert_eq!(session.serve(far_input, far_output).why, Why::Gone);
}

// A network that is cut closes nothing: only the silence tells.
#[test]
fn silence_ends_it() {
    let (far_input, _near_output) = io::pipe().unwrap();
    let (_near_input, far_output) = io::pipe().unwrap();
    let begun = Instant::now();
    let stopped = Session::new(Level::Work, None).serve(far_input, far_output);
    assert_eq!(
        stopped,
        Stopped {
            why: Why::Silent,
            left: 0
        }
    );
    let after = begun.elapsed().as_secs();
    assert!((30..35).contains(&after), "after {after} s");
}

#[cfg(unix)]
#[test]
fn what_left_its_session_ends_with_it_too() {
    let pair = pair("left", Level::Work, None);
    // A double fork into a session of its own, as a daemon does it.
    let daemon = "import os,time\nif os.fork(): os._exit(0)\nos.setsid()\nif os.fork(): os._exit(0)\n\
                  open('pid','w').write(str(os.getpid()))\nos.closerange(0,3)\ntime.sleep(600)";
    let file = pair.folder.path("daemon.py");
    pair.client.write(&file, daemon.as_bytes()).unwrap();
    assert_eq!(pair.exec("python3 daemon.py").unwrap().0, 0);
    let deadline = Instant::now() + Duration::from_secs(20);
    let pid = loop {
        match std::fs::read_to_string(pair.folder.path("pid")) {
            Ok(pid) if !pid.is_empty() => break pid,
            _ => assert!(Instant::now() < deadline, "the daemon never ran"),
        }
        thread::sleep(Duration::from_millis(20));
    };
    let runs = || {
        let state = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output();
        let state = String::from_utf8(state.unwrap().stdout).unwrap();
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    };
    assert!(runs());
    assert_eq!(pair.client.end().unwrap().left, 0);
    assert!(!runs(), "the daemon is gone");
}

/// A request as it crosses the stream, for what a `Client` would never send.
fn raw(kind: u8, id: u32, json: Value) -> Vec<u8> {
    let json = json.to_string();
    let mut bytes = (9 + json.len() as u32).to_be_bytes().to_vec();
    bytes.push(kind);
    bytes.extend(id.to_be_bytes());
    bytes.extend((json.len() as u32).to_be_bytes());
    bytes.extend(json.as_bytes());
    bytes
}

/// The next answer: its kind, its number and its JSON. Everything else on the way is left out.
fn answer(stream: &mut impl Read) -> (u8, u32, Value) {
    loop {
        let mut number = || {
            let mut bytes = [0; 4];
            stream.read_exact(&mut bytes).unwrap();
            u32::from_be_bytes(bytes) as usize
        };
        let length = number();
        let mut body = vec![0; length];
        stream.read_exact(&mut body).unwrap();
        let number = |at: usize| u32::from_be_bytes(body[at..at + 4].try_into().unwrap());
        let json = &body[9..9 + number(5) as usize];
        if matches!(body[0], 2 | 3) {
            let json = serde_json::from_slice(json).unwrap();
            return (body[0], number(1), json);
        }
    }
}

// Whoever sees no answers cannot see either what runs here.
#[test]
fn nobody_who_reads_the_answers_ends_it() {
    let folder = pair("unread", Level::Look, None).folder;
    let (far_input, mut near_output) = io::pipe().unwrap();
    let (near_input, far_output) = io::pipe().unwrap();
    drop(near_input);
    let (ended, end) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = ended.send(Session::new(Level::Work, None).serve(far_input, far_output));
    });
    let hello = raw(1, 1, json!({ "op": "hello" }));
    near_output.write_all(&hello).unwrap();
    let stopped = end.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(stopped.why, Why::Gone);
    let command = "echo x > file";
    let run = json!({ "op": "exec", "command": command, "cwd": folder.path("") });
    let _ = near_output.write_all(&raw(1, 2, run));
    thread::sleep(Duration::from_millis(500));
    assert!(!Path::new(&folder.path("file")).exists());
}

#[test]
fn only_so_many_programs_run_at_once_and_the_rest_goes_on() {
    let pair = pair("many", Level::Work, None);
    let argv = match cfg!(windows) {
        true => json!([r"C:\Windows\System32\ping.exe", "-n", "600", "127.0.0.1"]),
        false => json!(["sleep", "600"]),
    };
    let cwd = pair.folder.path("");
    let process = json!({ "op": "process", "argv": argv, "cwd": cwd });
    let start = || pair.client.start(process.clone(), Vec::new()).unwrap();
    let mut running: Vec<Call> = (0..32).map(|_| start()).collect();
    for call in &running {
        assert!(matches!(call.next(), Ok(Event::Event(frame)) if frame.json["kind"] == "started"));
    }
    for request in [
        json!({ "op": "pty", "cwd": cwd, "cols": 80, "rows": 24 }),
        json!({ "op": "exec", "command": "echo hello", "cwd": cwd }),
        process.clone(),
    ] {
        let refused = pair.client.ask(request, Vec::new()).err().unwrap();
        assert_eq!(refused.code, "EMFILE");
        assert!(refused.message.contains("32") && refused.message.contains("goes on"));
    }
    pair.client.hello().unwrap();
    // One that ended makes room for another.
    let last = running.pop().unwrap();
    last.cancel();
    while last.next().is_ok() {}
    assert_eq!(pair.exec("echo hello").unwrap().1.trim(), "hello");
    assert_eq!(pair.client.end().unwrap().left, 0);
}

#[test]
fn a_request_that_makes_no_sense_is_answered_and_harms_no_other() {
    let folder = pair("sense", Level::Look, None).folder;
    let (far_input, mut near_output) = io::pipe().unwrap();
    let (mut near_input, far_output) = io::pipe().unwrap();
    thread::spawn(move || Session::new(Level::Work, None).serve(far_input, far_output));
    let mut ask = |kind, id, json| near_output.write_all(&raw(kind, id, json)).unwrap();
    let cwd = folder.path("");
    let waits = match cfg!(windows) {
        true => "Start-Sleep 600",
        false => "sleep 600",
    };
    let exec = |env: Value| json!({ "op": "exec", "command": waits, "cwd": cwd, "env": env });
    for (id, env) in [
        (1, json!(1)),
        (2, json!("A=b")),
        (3, json!([])),
        (0, json!({})),
    ] {
        ask(1, id, exec(env));
        let (kind, answered, json) = answer(&mut near_input);
        assert_eq!((kind, answered, &json["code"]), (3, id, &json!("EINVAL")));
    }
    ask(1, 1, exec(json!({})));
    ask(1, 1, exec(json!({})));
    assert_eq!(answer(&mut near_input).2["code"], "EINVAL");
    ask(5, 1, json!({}));
    assert_eq!(answer(&mut near_input).2["code"], "aborted");
    // The number is free again.
    ask(1, 1, json!({ "op": "hello" }));
    assert_eq!(answer(&mut near_input).0, 2);
}

#[cfg(unix)]
#[test]
fn a_failed_replacement_leaves_every_old_byte() {
    use std::process::{Command, Stdio};
    let folder = pair("full", Level::Look, None).folder;
    // A process that may write no file beyond a few KiB, as on a disk that is full.
    let line = "trap '' XFSZ; ulimit -f 8; exec \"$0\" work";
    let mut far = Command::new("/bin/sh")
        .args(["-c", line, env!("CARGO_BIN_EXE_zack-hands")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let client = Client::new(far.stdout.take().unwrap(), far.stdin.take().unwrap());
    let (file, linked) = (folder.path("file"), folder.path("linked"));
    std::fs::write(&file, "every old byte").unwrap();
    std::fs::write(&linked, "every old byte").unwrap();
    std::fs::hard_link(&linked, folder.path("other")).unwrap();
    // As a whole, and in pieces with a commit.
    for size in [64 << 10, 3 << 20] {
        for path in [&file, &linked] {
            let failed = client.write(path, &vec![b'n'; size]).unwrap_err();
            assert_eq!(failed.code, "EFBIG", "{failed:?}");
            assert_eq!(std::fs::read(path).unwrap(), b"every old byte");
        }
        let new = client.write(&folder.path("new"), &vec![b'n'; size]);
        assert_eq!(new.unwrap_err().code, "EFBIG");
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 3);
    }
    client.write(&file, b"new").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"new");
    client.end().unwrap();
    far.wait().unwrap();
}

#[cfg(unix)]
#[test]
fn a_replaced_file_stays_what_it_was() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let pair = pair("same", Level::Work, None);
    let path = |name| pair.folder.path(name);
    let write = |name, text: &str| pair.client.write(&path(name), text.as_bytes());
    let read = |name| std::fs::read_to_string(path(name)).unwrap();
    std::fs::write(path("run"), "a long old text").unwrap();
    std::fs::set_permissions(path("run"), PermissionsExt::from_mode(0o750)).unwrap();
    symlink("run", path("link")).unwrap();
    write("link", "new").unwrap();
    assert_eq!((read("run"), read("link")), ("new".into(), "new".into()));
    assert!(
        std::fs::symlink_metadata(path("link"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(
        std::fs::metadata(path("run")).unwrap().mode() & 0o7777,
        0o750
    );
    // Every name of it has the new content, shorter and longer.
    std::fs::hard_link(path("run"), path("name")).unwrap();
    for text in ["n", "longer than before"] {
        write("run", text).unwrap();
        assert_eq!((read("run"), read("name")), (text.into(), text.into()));
    }
    if std::fs::metadata("/proc/self").map_or(1, |me| me.uid()) != 0 {
        std::fs::write(path("fixed"), "old").unwrap();
        std::fs::set_permissions(path("fixed"), PermissionsExt::from_mode(0o444)).unwrap();
        assert_eq!(write("fixed", "new").unwrap_err().code, "EACCES");
        assert_eq!(read("fixed"), "old");
    }
}

#[cfg(unix)]
#[test]
fn output_nobody_reads_stops_its_command_only() {
    let pair = pair("slow", Level::Work, None);
    let command = "echo $$ > pid; exec head -c 90000000 /dev/zero";
    let json = json!({ "op": "exec", "command": command, "cwd": pair.folder.path("") });
    let call = pair.client.start(json, Vec::new()).unwrap();
    let pid = loop {
        match std::fs::read_to_string(pair.folder.path("pid")) {
            Ok(pid) if pid.ends_with('\n') => break pid,
            _ => thread::sleep(Duration::from_millis(20)),
        }
    };
    while std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
    {
        thread::sleep(Duration::from_millis(50));
    }
    let failure = loop {
        match call.next() {
            Ok(Event::Event(_)) => {}
            Ok(Event::Done(_)) => panic!("all of it arrived"),
            Err(failure) => break failure,
        }
    };
    assert_eq!(failure.code, "output_limit");
    assert_eq!(pair.exec("echo hello").unwrap().1.trim(), "hello");
}

#[test]
fn a_file_is_read_only_as_far_as_somebody_wants_it() {
    let pair = pair("part", Level::Look, None);
    let file = pair.folder.path("log");
    std::fs::write(&file, "one\n".repeat(2 << 20)).unwrap();
    let mut read = 0;
    let first = |part: &[u8]| {
        read += part.len();
        false
    };
    pair.client.read_to(&file, first).unwrap();
    assert!((4..=64 * 1024).contains(&read), "{read}");
    // A log that grows while it is read has an end, too.
    use std::fs::OpenOptions;
    let mut log = OpenOptions::new().append(true).open(&file).unwrap();
    let size = log.metadata().unwrap().len();
    let mut read = 0;
    let grow = |part: &[u8]| {
        read += part.len() as u64;
        log.write_all(&vec![b'x'; 2 << 20]).unwrap();
        read < 20 * size
    };
    pair.client.read_to(&file, grow).unwrap();
    assert_eq!(read, size);
}

#[test]
fn a_write_nobody_wants_any_more_changes_nothing() {
    let pair = pair("stop", Level::Work, None);
    let file = pair.folder.path("file");
    std::fs::write(&file, "old").unwrap();
    let asked = std::cell::Cell::new(0);
    let twice = || {
        asked.set(asked.get() + 1);
        asked.get() <= 2
    };
    let stopped = pair.client.write_while(&file, &vec![0; 3 << 20], twice);
    assert_eq!(stopped.unwrap_err().code, "aborted");
    assert_eq!(std::fs::read(&file).unwrap(), b"old");
    // What was put aside for it is gone.
    let commit = json!({ "op": "commit", "handle": 1 });
    assert_eq!(pair.ask(commit).unwrap_err(), "EBADF");
}

#[cfg(windows)]
#[test]
fn a_look_opens_nothing_but_files_of_this_computer() {
    for level in [Level::Look, Level::Work] {
        let pair = pair("own", level, None);
        for path in [
            r"\\.\pipe\InitShutdown",
            r"//localhost/C$/Windows",
            r"C:\CON",
        ] {
            for op in ["open", "lstat", "realpath", "opendir", "listFiles"] {
                let refused = pair.ask(json!({ "op": op, "path": path })).unwrap_err();
                assert_eq!(refused, "NOT_REGULAR", "{op} {path}");
            }
        }
    }
}
