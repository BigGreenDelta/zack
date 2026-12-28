//! What the start of a program does to the files of this process. Between the fork and the exec the
//! child has a copy of every open file, whichever thread opened it. The copy is gone in milliseconds,
//! but until then the file counts as open.
use std::{fs::File, io, ops::Deref, thread::sleep, time::Duration};

/// In the environment of `zack connect --json` when the program that started it keeps the input open
/// for as long as it waits. If the input then ends without a word, that program is gone.
pub const HELD: &str = "ZACK_HELD";

/// Starts a program that was written a moment ago. Linux refuses one that is still open for writing,
/// also when only such a copy is. Every other error comes back at once.
pub fn patiently<T>(mut start: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..50 {
        match start() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy => {
                sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
    start()
}

/// A file that is or will be locked. Closing it leaves the lock with such a copy, so this gives the
/// lock back itself.
#[derive(Debug)]
pub struct Held(File);
impl Held {
    pub fn new(file: File) -> Self {
        Self(file)
    }
}
impl Deref for Held {
    type Target = File;
    fn deref(&self) -> &File {
        &self.0
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        // Without a lock there is nothing to give back.
        let _ = self.0.unlock();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt as _, process::Command, time::Instant};

    fn file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("zack-fork-{name}-{}", std::process::id()))
    }
    #[test]
    fn a_lock_is_free_after_its_owner_also_with_a_copy_of_the_file() {
        let path = file("lock");
        let open = || File::create(&path).unwrap();
        let held = Held::new(open());
        held.lock().unwrap();
        // What a child has until its exec.
        let copy = held.try_clone().unwrap();
        assert!(open().try_lock().is_err());
        drop(held);
        assert!(open().try_lock().is_ok());
        drop(copy);
        fs::remove_file(path).unwrap();
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_that_is_still_open_for_writing_starts_a_moment_later() {
        let path = file("program");
        fs::write(&path, "#!/bin/sh\nexit 7\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let open = fs::OpenOptions::new().append(true).open(&path).unwrap();
        let busy = Command::new(&path).status().unwrap_err();
        assert_eq!(busy.kind(), io::ErrorKind::ExecutableFileBusy);
        std::thread::scope(|s| {
            s.spawn(|| {
                sleep(Duration::from_millis(100));
                drop(open);
            });
            let done = patiently(|| Command::new(&path).status()).unwrap();
            assert_eq!(done.code(), Some(7));
        });
        fs::remove_file(&path).unwrap();
        let start = Instant::now();
        let gone = patiently(|| Command::new(&path).status()).unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
        assert!(start.elapsed() < Duration::from_millis(500));
    }
}
