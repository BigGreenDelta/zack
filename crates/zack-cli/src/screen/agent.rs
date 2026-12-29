//! The side of the agent: one line for every computer that it uses, for as long as its client runs.
use super::{Reader, Writer, desk::Word};
use crate::{
    error::{Error, Result},
    profile::Store,
};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, path::PathBuf, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt},
    sync::{Mutex, mpsc, oneshot},
    task::JoinHandle,
};
use zack_proto::{
    SCREEN_LIST, SCREEN_USE,
    screen::{Listed, Readiness, ScreenListOutput, ScreenUseInput},
};

/// One answer with a picture.
const LONGEST: u64 = 32 * 1024 * 1024;
/// How long the end of one job may take before the next one asks.
const LEAVE: Duration = Duration::from_secs(5);
const WAITS: &str = "The person has not answered yet. The question is in Zack on their computers and in zack screen allow. Make the same call again to go on waiting.";

type Reply = oneshot::Sender<Result<Value>>;
struct Line {
    job: String,
    calls: mpsc::Sender<(Value, Reply)>,
    carries: JoinHandle<()>,
}
impl Line {
    /// Tells that computer that this job is done, so that the next one can ask at once.
    async fn leave(self) {
        let (reply, done) = oneshot::channel();
        let stop = json!({"tool":"computer","args":{"stop":true}});
        let left = async {
            if self.calls.send((stop, reply)).await.is_ok() {
                let _ = done.await;
            }
        };
        let _ = tokio::time::timeout(LEAVE, left).await;
        // The line ends with it, also in the middle of a call.
        self.carries.abort();
    }
}
pub struct Screens {
    pub store: Store,
    pub profile: String,
    pub exe: PathBuf,
    /// Its name for the card.
    pub agent: String,
    lines: Mutex<HashMap<String, Line>>,
}
impl Screens {
    pub fn new(store: Store, profile: String, exe: PathBuf, agent: String) -> Self {
        Self {
            store,
            profile,
            exe,
            agent,
            lines: Mutex::default(),
        }
    }
    pub async fn list(&self) -> Result<Value> {
        let all = super::say(&self.store, &self.profile, &self.exe, json!("list")).await?;
        let none = vec![];
        let computers = all["computers"].as_array().unwrap_or(&none);
        let computers = computers.iter().filter(|c| c["removed"] != true);
        let computers = computers.map(|c| Listed {
            name: c["name"].as_str().unwrap_or_default().into(),
            system: c["system"].as_str().unwrap_or_default().into(),
            here: c["me"] == true,
            state: match () {
                () if c["screen"]["on"] != true => Readiness::Off,
                () if c["me"] != true && c["online"] != true => Readiness::Away,
                () if c["screen"]["turn"].is_object() => Readiness::Busy,
                () => Readiness::Free,
            },
        });
        let list = ScreenListOutput {
            computers: computers.collect(),
        };
        serde_json::to_value(list).map_err(|_| Error::invalid(SCREEN_LIST))
    }
    /// The whole result of the tool, with its pictures.
    pub async fn call(&self, input: Value) -> Result<Value> {
        let input: ScreenUseInput = serde_json::from_value(input).map_err(|e| {
            Error::invalid(format!(
                "{e}. Read ops with name {SCREEN_USE} for the fields of its input."
            ))
        })?;
        let calls = {
            let mut lines = self.lines.lock().await;
            // A card is for one job. Another job drops the line and asks again.
            let same = lines
                .get(&input.on)
                .filter(|line| line.job == input.job && !line.calls.is_closed());
            match same {
                Some(line) => line.calls.clone(),
                None => {
                    if let Some(old) = lines.remove(&input.on) {
                        old.leave().await;
                    }
                    let word = Word::Use {
                        agent: self.agent.clone(),
                        job: input.job.clone(),
                    };
                    let (store, exe, on) = (&self.store, &self.exe, Some(&*input.on));
                    let (read, write) = super::line(store, &self.profile, exe, on, &word).await?;
                    let (calls, asked) = mpsc::channel(8);
                    let carries = tokio::spawn(carry(read, write, asked));
                    let line = Line {
                        job: input.job.clone(),
                        calls: calls.clone(),
                        carries,
                    };
                    lines.insert(input.on.clone(), line);
                    calls
                }
            }
        };
        let (reply, answer) = oneshot::channel();
        let call = call(input);
        let lost = || Error::invalid("The line to that computer is lost. Make the call again.");
        calls.send((call, reply)).await.map_err(|_| lost())?;
        answer.await.map_err(|_| lost())?
    }
}
fn call(input: ScreenUseInput) -> Value {
    let args: Map<String, Value> = input.args;
    json!({"tool":input.tool,"args":args})
}
/// One call after the other. It ends with the turn over there, or with the client of the agent.
async fn carry(mut read: Reader, mut write: Writer, mut asked: mpsc::Receiver<(Value, Reply)>) {
    let (to, mut lines) = mpsc::channel::<Value>(8);
    // A line is read whole, whoever stops waiting for it.
    let reader = tokio::spawn(async move {
        loop {
            let mut line = vec![];
            let read = (&mut read).take(LONGEST).read_until(b'\n', &mut line).await;
            if read.is_err() || line.last() != Some(&b'\n') {
                return;
            }
            // The one before an end can be cut off.
            if let Ok(line) = serde_json::from_slice(&line)
                && to.send(line).await.is_err()
            {
                return;
            }
        }
    });
    struct Ends(tokio::task::AbortHandle);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _reader = Ends(reader.abort_handle());
    let mut count = 0u64;
    loop {
        let (mut call, reply) = tokio::select! {
            asked = asked.recv() => match asked {
                Some(asked) => asked,
                None => return,
            },
            // The end of the turn, which the next call finds out.
            line = lines.recv() => match line {
                Some(line) if line["over"].is_string() => {
                    let next = asked.recv().await;
                    if let Some((_, reply)) = next {
                        let _ = reply.send(over(&line));
                    }
                    return;
                }
                Some(_) => continue,
                None => return,
            },
        };
        count += 1;
        call["id"] = count.into();
        if write
            .write_all(format!("{call}\n").as_bytes())
            .await
            .is_err()
        {
            return;
        }
        loop {
            // Without an answer the caller hears that the line is lost.
            let Some(mut line) = lines.recv().await else {
                return;
            };
            if line["over"].is_string() {
                let _ = reply.send(over(&line));
                return;
            }
            if line["id"] != count {
                continue;
            }
            let _ = reply.send(match (line["error"].as_str(), line["waits"] == true) {
                (Some(why), _) => Err(Error::invalid(why)),
                (None, true) => Ok(text(WAITS)),
                (None, false) => Ok(line["result"].take()),
            });
            break;
        }
    }
}
fn over(line: &Value) -> Result<Value> {
    let why = line["over"].as_str().unwrap_or_default();
    match line["done"] == true {
        true => Ok(text(why)),
        false => Err(Error::invalid(why)),
    }
}
fn text(text: &str) -> Value {
    json!({"content":[{"type":"text","text":text}],"isError":false})
}
