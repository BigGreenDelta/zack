//! One process per saved workspace. A second start brings the first window forward, hands over its
//! link and ends, also when it names the profile with a flag.
//!
//! Rune does this on Linux and Windows. On macOS it relies on the system, which only knows the app
//! and not the workspace, and which `open -n` or a start from a terminal walks around. There a
//! socket next to the replica does the same.
use crate::state::State;
use rune::AppHandle;
use std::path::Path;

/// The name the first process holds. Two people, two data folders and two workspaces never meet.
fn name(what: &str, dir: Option<&Path>) -> String {
    let place = dir.map(|d| d.display().to_string()).unwrap_or_default();
    let sum = crate::store::hex(format!("{place}\n{what}"));
    format!("{}-{}", super::APP_ID, &sum[..16])
}

/// True if this process is the first one for `what`.
pub(super) fn claim(what: &str, dir: Option<&Path>) -> bool {
    let name = name(what, dir);
    if !rune::single_instance(&name) {
        return false;
    }
    #[cfg(target_os = "macos")]
    if let Some(dir) = dir {
        return door::open(dir, &name[super::APP_ID.len()..], std::env::args().skip(1));
    }
    true
}

/// Links other processes hand over arrive here.
pub(super) fn listen(app: &AppHandle<State>) {
    #[cfg(target_os = "macos")]
    door::listen(app.clone());
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(any(target_os = "macos", all(test, unix)))]
mod door {
    #[cfg(target_os = "macos")]
    use super::super::links;
    use super::*;
    use std::fs::File;
    use std::io::{Read as _, Write as _};
    use std::os::unix::net::{UnixListener, UnixStream};
    #[cfg(target_os = "macos")]
    use std::sync::Mutex;
    use std::time::Duration;

    /// The lock lives as long as the process, the socket until somebody listens on it.
    #[cfg(target_os = "macos")]
    static HELD: Mutex<Option<(File, Option<UnixListener>)>> = Mutex::new(None);

    #[cfg(target_os = "macos")]
    pub(super) fn open(dir: &Path, name: &str, args: impl Iterator<Item = String>) -> bool {
        let links: Vec<_> = args.filter(|a| links::Link::parse(a).is_some()).collect();
        match knock(dir, name, &links.join("\n")) {
            Some(held) => {
                *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(held);
                true
            }
            None => false,
        }
    }
    /// The lock and the socket, or nothing after the first process took the links.
    pub(super) fn knock(
        dir: &Path,
        name: &str,
        links: &str,
    ) -> Option<(File, Option<UnixListener>)> {
        let _ = std::fs::create_dir_all(dir);
        let (lock, door) = (
            dir.join(format!("{name}.lock")),
            dir.join(format!("{name}.sock")),
        );
        let file = File::create(lock).ok()?;
        // The first one may still be on its way in, or on its way out.
        for _ in 0..50 {
            if file.try_lock().is_ok() {
                let _ = std::fs::remove_file(&door);
                let door = UnixListener::bind(door);
                return Some((file, door.inspect_err(|e| tracing::warn!("{e}")).ok()));
            }
            let sent = UnixStream::connect(&door).and_then(|mut s| s.write_all(links.as_bytes()));
            if sent.is_ok() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("zack-app: this workspace is open already");
        None
    }
    #[cfg(target_os = "macos")]
    pub(super) fn listen(app: AppHandle<State>) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let Some(door) = held.as_mut().and_then(|(_, door)| door.take()) else {
            return;
        };
        std::thread::spawn(move || {
            for text in heard(&door) {
                app.update(move |s: &mut State, tx: &mut rune::Tx| {
                    rune_notify::bring_to_front();
                    links::front(s, None);
                    for link in text.lines() {
                        links::opened(s, link, tx);
                    }
                });
            }
        });
    }
    pub(super) fn heard(door: &UnixListener) -> impl Iterator<Item = String> + '_ {
        door.incoming().flatten().map(|s| {
            let mut text = String::new();
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = s.take(4096).read_to_string(&mut text);
            text
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_second_process_hands_its_link_to_the_first() {
            // The path of a socket is short.
            let dir = std::env::temp_dir().join(format!("zd-{}", std::process::id()));
            let (lock, door) = knock(&dir, "a", "").unwrap();
            let door = door.unwrap();
            assert!(knock(&dir, "a", "zack://issue/Z-42").is_none());
            assert_eq!(heard(&door).next().unwrap(), "zack://issue/Z-42");
            // Another workspace is another process.
            assert!(knock(&dir, "b", "").is_some());
            // The first one ends without a word. The next start is the first.
            drop((lock, door));
            assert!(knock(&dir, "a", "").is_some());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_belongs_to_one_workspace_on_one_device() {
        let (a, b) = (Path::new("/a"), Path::new("/b"));
        assert_eq!(name("one", Some(a)), name("one", Some(a)));
        assert_ne!(name("one", Some(a)), name("two", Some(a)));
        assert_ne!(name("one", Some(a)), name("one", Some(b)));
        // Part of a socket's path, which is short.
        assert!(name("one", Some(a)).len() < 50);
    }
}
