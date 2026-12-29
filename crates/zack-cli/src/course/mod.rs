//! What a session of an agent client did, out of the record that the client itself keeps.
//!
//! The record is only read, in one pass over the lines that are new. Its form is no promise of the
//! client: a line that this version does not understand says nothing, and stops nobody. `Watch` is
//! what stands on top for now: the last thing that the session did.
mod claude;
mod codex;
mod doing;
pub mod opencode;

use crate::seat::{Host, Mark, Seat};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
    time::{Duration, Instant},
};
use zack_proto::{Time, now::Doing};

/// A record that is not there yet is looked for this often. The search goes through folders.
const SEEK: Duration = Duration::from_secs(30);
/// How much of the end is read when nothing is known yet: usually the first is enough.
const ENDS: [u64; 2] = [64 * 1024, 1024 * 1024];

/// What one line of a record says.
#[derive(Debug, PartialEq)]
enum Step {
    /// Somebody gave the session work.
    Began,
    /// It does nothing until somebody says something.
    Ended,
    /// It uses a tool.
    Call { tool: String, input: Value },
}
fn steps(host: Host, line: &Value) -> Vec<Step> {
    match host {
        Host::Claude => claude::steps(line),
        Host::Codex => codex::steps(line),
        // It keeps no file, see `opencode`.
        Host::Opencode => vec![],
    }
}

/// Calls `each` with every whole line after `from`, and returns where the last one ended. `from`
/// can be in the middle of a line, and then the rest of that is none.
fn lines(mut file: &fs::File, from: u64, mut each: impl FnMut(&Value)) -> io::Result<u64> {
    // One byte earlier, to see whether a line began there.
    let start = from.saturating_sub(1);
    file.seek(SeekFrom::Start(start))?;
    let end = file.metadata()?.len();
    let mut file = BufReader::new(file.take(end.saturating_sub(start)));
    let (mut at, mut line) = (start, vec![]);
    let mut torn = from > 0;
    loop {
        line.clear();
        let read = file.read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            // The client is in the middle of writing it.
            return Ok(at.max(from));
        }
        at += read as u64;
        if !std::mem::take(&mut torn)
            && let Ok(value) = serde_json::from_slice(&line)
        {
            each(&value);
        }
    }
}

/// The last thing that one session did.
pub struct Watch {
    seat: Seat,
    record: Option<PathBuf>,
    sought: Option<Instant>,
    /// Up to where it is read.
    at: Option<Mark>,
    doing: Option<Doing>,
    /// When the record last grew.
    sign: Option<Time>,
    /// Whether it is at work, for a client that writes that down.
    works: Option<bool>,
}
/// What a look found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub doing: Option<Doing>,
    pub sign: Option<Time>,
    pub works: Option<bool>,
}
impl Watch {
    pub fn new(seat: Seat) -> Self {
        Self {
            seat,
            record: None,
            sought: None,
            at: None,
            doing: None,
            sign: None,
            works: None,
        }
    }
    /// Reads what is new since the last look.
    pub fn look(&mut self) -> Seen {
        if self.record.is_none() && self.sought.is_none_or(|at| at.elapsed() > SEEK) {
            self.sought = Some(Instant::now());
            self.record = self.seat.record();
        }
        let file = self.record.as_ref().map(fs::File::open);
        match file {
            Some(Ok(file)) => {
                if let Err(e) = self.read(&file) {
                    eprintln!("Record of a session: {e}");
                }
            }
            // It moved, or it is gone, and then nothing says any more that the session is at work.
            Some(Err(_)) => (self.record, self.at, self.works) = (None, None, None),
            None => {}
        }
        Seen {
            doing: self.doing.clone(),
            sign: self.sign,
            works: self.works,
        }
    }
    fn read(&mut self, file: &fs::File) -> io::Result<()> {
        let Some(mut now) = Mark::of(file) else {
            return Ok(());
        };
        let known = self.at.filter(|at| at.goes_on_in(&now));
        if known.is_some_and(|at| at.length == now.length) {
            return Ok(());
        }
        let far = now.length.saturating_sub(ENDS[1]);
        let mut end = 0;
        match known {
            // Only the end counts, however much came at once.
            Some(at) => end = self.take(file, at.length.max(far))?,
            None => {
                (self.doing, self.works) = (None, None);
                for most in ENDS {
                    end = self.take(file, now.length.saturating_sub(most))?;
                    if self.doing.is_some() || self.works.is_some() || now.length <= most {
                        break;
                    }
                }
            }
        }
        now.length = end;
        self.at = Some(now);
        Ok(())
    }
    fn take(&mut self, file: &fs::File, from: u64) -> io::Result<u64> {
        let host = self.seat.host;
        lines(file, from, |line| {
            let at = line["timestamp"].as_str().and_then(|at| at.parse().ok());
            self.sign = at.max(self.sign);
            for step in steps(host, line) {
                match step {
                    // What it did for the last question is not what it does for this one.
                    Step::Began => (self.doing, self.works) = (None, Some(true)),
                    Step::Ended => self.works = Some(false),
                    Step::Call { tool, input } => {
                        let here = line["cwd"].as_str().map(PathBuf::from);
                        let dirs = [Some(self.seat.dir.clone()), here];
                        self.doing = Some(doing::of(&tool, &input, &dirs));
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use zack_proto::{Id, Presence};

    /// As Claude Code 2.1.358 writes it. The words are ours.
    const CLAUDE: &str = include_str!("claude.jsonl");
    /// As Codex 0.180.0 writes it.
    const CODEX: &str = include_str!("codex.jsonl");
    const SECRET: &str = "hunter2";

    struct Case {
        dir: PathBuf,
        file: PathBuf,
        watch: Watch,
    }
    impl Case {
        fn new(host: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("zack-course-{}", Id::new_v4()));
            let file = match host {
                "claude" => "projects/p/one.jsonl",
                _ => "sessions/2026/12/28/rollout-2026-12-28T23-17-23-one.jsonl",
            };
            let file = dir.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let seat = json!({"host":host,"session":"one","dir":"/till","config":dir});
            let watch = Watch::new(serde_json::from_value(seat).unwrap());
            Self { dir, file, watch }
        }
        fn add(&self, text: &str) {
            let mut file = fs::OpenOptions::new();
            let mut file = file.create(true).append(true).open(&self.file).unwrap();
            file.write_all(text.as_bytes()).unwrap();
        }
        /// What each further line of the sample changes.
        fn follow(&mut self, sample: &str) -> Vec<String> {
            let mut said: Vec<String> = vec![];
            for line in sample.lines() {
                self.add(&format!("{line}\n"));
                let seen = self.watch.look();
                assert!(!format!("{seen:?}").contains(SECRET), "{seen:?}");
                let works = match seen.works {
                    Some(true) => "works",
                    Some(false) => "ended",
                    None => "unknown",
                };
                let object = seen.doing.as_ref().and_then(|d| d.object.as_deref());
                let verb = seen.doing.as_ref().map_or("nothing", |d| d.verb.code());
                let now = format!("{works}: {verb} {}", object.unwrap_or("-"));
                if said.last() != Some(&now) {
                    said.push(now);
                }
            }
            said
        }
    }
    impl Drop for Case {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn claude_code_says_what_it_does() {
        let mut case = Case::new("claude");
        assert_eq!(
            case.follow(CLAUDE),
            [
                "unknown: nothing -",
                "works: nothing -",
                "works: read src/auth.rs",
                "works: edit src/auth.rs",
                "works: run curl",
                "works: search -",
                "works: zack -",
                // A helper of its own reads something, and that is not this session.
                "works: delegate -",
                "works: nothing -",
                "works: run cargo test",
            ]
        );
        let last = case.watch.look().sign.unwrap();
        assert_eq!(last.to_rfc3339(), "2026-12-28T22:18:03+00:00");
    }
    #[test]
    fn codex_says_what_it_does_and_when_it_is_done() {
        let mut case = Case::new("codex");
        assert_eq!(
            case.follow(CODEX),
            [
                "unknown: nothing -",
                "works: nothing -",
                "works: run cat",
                "works: run curl",
                "works: edit src/auth.rs",
                "works: zack -",
                "works: web -",
                // Code mode is a script, and its text says nothing here.
                "works: run -",
                "ended: run -",
                "works: nothing -",
                "ended: nothing -",
            ]
        );
    }
    /// Then only its calls say that it is at work, and those of a minute and a half ago do not.
    #[test]
    fn a_record_that_is_gone_keeps_nobody_at_work() {
        let mut case = Case::new("codex");
        let began = CODEX.lines().find(|line| line.contains("task_started"));
        case.add(&format!("{}\n", began.unwrap()));
        let mut presence = |lately| {
            let seen = case.watch.look();
            opencode::Told { seen, prompt: None }.presence(lately)
        };
        assert_eq!(presence(false), Presence::Working);
        fs::remove_file(&case.file).unwrap();
        assert_eq!(presence(true), Presence::Working);
        assert_eq!(presence(false), Presence::Idle);
    }
    #[test]
    fn a_first_look_reads_the_end_and_a_later_one_what_is_new() {
        let mut case = Case::new("claude");
        assert_eq!(case.watch.look(), Seen::default(), "no record yet");
        case.watch.sought = None;
        let call = |file: &str| {
            let input = json!({"file_path":format!("/till/{file}")});
            let call = json!({"type":"tool_use","name":"Read","input":input});
            json!({"type":"assistant","message":{"content":[call]}}).to_string()
        };
        let result = |size| json!({"type":"attachment","text":"x".repeat(size)}).to_string();
        // The call is further from the end than the first piece reaches.
        case.add(&format!("{}\n{}\n", call("a.rs"), result(200_000)));
        let object = |case: &mut Case| case.watch.look().doing.and_then(|d| d.object);
        assert_eq!(object(&mut case).as_deref(), Some("a.rs"));
        // Half a line is none until the rest of it is there.
        let next = call("b.rs");
        case.add(&next[..40]);
        assert_eq!(object(&mut case).as_deref(), Some("a.rs"));
        case.add(&format!("{}\n", &next[40..]));
        assert_eq!(object(&mut case).as_deref(), Some("b.rs"));
        // Words that nobody understands change nothing.
        case.add("not json\n[1]\n{\"type\":\"assistant\",\"message\":7}\n");
        assert_eq!(object(&mut case).as_deref(), Some("b.rs"));
        // More than one look reads at all.
        case.add(&format!("{}\n{}\n", result(1_500_000), call("c.rs")));
        assert_eq!(object(&mut case).as_deref(), Some("c.rs"));
        // Another file under the same name begins again.
        fs::remove_file(&case.file).unwrap();
        case.add(&format!("{}\n", result(10)));
        assert_eq!(object(&mut case), None);
        assert!(case.watch.at.is_some());
    }
    #[test]
    fn a_client_without_a_record_says_nothing() {
        let mut case = Case::new("claude");
        case.watch.seat.host = Host::Opencode;
        assert_eq!(case.watch.look(), Seen::default());
    }
}
