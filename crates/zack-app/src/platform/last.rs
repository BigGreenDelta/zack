//! Why Zack ended, for whoever looks for it: `app.log` in the data folder. An app that was started from
//! a menu or by the install line has no terminal, and on Windows none at all, so its words were lost.
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// More than enough for the last ends. After that the file starts over.
const MOST: u64 = 64 * 1024;
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// From now on a panic is noted too, also one on a thread that the window outlives.
pub(crate) fn start(dir: Option<&Path>) {
    let Some(dir) = dir else { return };
    if FILE.set(dir.join("app.log")).is_err() {
        return;
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |why| {
        to_log(&why.to_string());
        usual(why);
    }));
}
/// One line about an end that nobody asked for in the window.
pub fn to_log(text: &str) {
    if let Some(file) = FILE.get() {
        // Nothing else can be said about it, and the end goes on.
        let _ = write(file, text);
    }
}
fn write(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let long = std::fs::metadata(file).is_ok_and(|m| m.len() > MOST);
    let mut open = OpenOptions::new();
    let mut log = match long {
        true => open.write(true).truncate(true).open(file)?,
        false => open.append(true).create(true).open(file)?,
    };
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let (version, process) = (super::VERSION, std::process::id());
    // In one piece, because another Zack may write as well.
    log.write_all(format!("{now} Zack {version} ({process}): {text}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_end_is_a_line_and_the_file_stays_small() {
        let dir = std::env::temp_dir().join(format!("zack-last-{}", uuid::Uuid::new_v4()));
        let file = dir.join("app.log");
        write(&file, "event loop: no display").unwrap();
        write(&file, "asked to end").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(text.contains("): event loop: no display\n"), "{text}");
        std::fs::write(&file, vec![b'x'; MOST as usize + 1]).unwrap();
        write(&file, "again").unwrap();
        assert!(std::fs::metadata(&file).unwrap().len() < 200);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
