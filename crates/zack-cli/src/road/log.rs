//! Who came to this computer and where it went, for its person. Never what was typed.
use crate::{dir::Dir, door::own, error::Result};
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};

pub const FILE: &str = "road.jsonl";
const KEPT: usize = 500;

/// The same with the agent whose doing it was.
pub fn agent(dir: &Dir, with: &str, agent: &str, what: &str) {
    write(
        dir,
        json!({"with":with,"agent":agent,"what":what,"at":crate::now()}),
    );
}
pub fn note(dir: &Dir, with: &str, what: &str) {
    write(dir, json!({"with":with,"what":what,"at":crate::now()}));
}
fn write(dir: &Dir, line: Value) {
    // Only the listener writes it, but for several visits at once.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = lines(dir);
    all.push(line.to_string());
    let from = all.len().saturating_sub(KEPT);
    let text = all[from..].join("\n") + "\n";
    if let Err(e) = own::write(dir, FILE, text.as_bytes()) {
        eprintln!("Computers: {e}");
    }
}
fn lines(dir: &Dir) -> Vec<String> {
    let bytes = dir.read_private(FILE).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    text.lines().map(str::to_owned).collect()
}
pub fn read(dir: &Dir) -> Result<Vec<Value>> {
    let lines = lines(dir);
    Ok(lines
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}
