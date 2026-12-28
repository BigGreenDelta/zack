//! A client and a session over pipes: what crosses the stream, what a level refuses, and that the end is the end.

use serde_json::{Value, json};
use std::io;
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
