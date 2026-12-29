//! Staged writes (`write` with `stage`): this process keeps a `writeFile`'s chunks in memory and writes the target only
//! when the client commits, so a connection lost or a write aborted mid-transfer leaves the target as it was.

use crate::budget::{Budget, Share};
use crate::errors::Failure;
use crate::fs::{self, Outcome};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

/// One staged `writeFile`: its target, whether to create missing parents, and the content received so far.
pub struct StagedWrite {
    path: String,
    parents: bool,
    content: Mutex<Content>,
    _share: Share,
}

struct Content {
    bytes: Vec<u8>,
    /// The ranges filled so far, by start; they never overlap, so their total length tells whether all arrived.
    filled: BTreeMap<usize, usize>,
    received: usize,
}

impl StagedWrite {
    /// A staged write of `size` bytes with `first` at its start; nothing on disk changes yet.
    pub fn new(
        path: &str,
        parents: bool,
        size: u64,
        first: &[u8],
        budget: &Arc<Budget>,
    ) -> Outcome<StagedWrite> {
        let too_large =
            || Failure::new("ENOMEM", "ENOMEM: staged write too large for this machine").path(path);
        let size = usize::try_from(size).map_err(|_| too_large())?;
        let share = budget.share(size)?;
        let mut bytes = Vec::new();
        // `size` comes from the wire: a size this machine cannot hold fails the request instead of aborting this process.
        bytes.try_reserve_exact(size).map_err(|_| too_large())?;
        bytes.resize(size, 0);
        let staged = StagedWrite {
            path: path.to_string(),
            parents,
            content: Mutex::new(Content {
                bytes,
                filled: BTreeMap::new(),
                received: 0,
            }),
            _share: share,
        };
        staged.put(0, first)?;
        Ok(staged)
    }

    /// Copies `chunk` to `offset`. Chunks carry their offset, so they need no ordering on the worker pool; a chunk
    /// outside the size or over one already placed fails with `EINVAL`.
    pub fn put(&self, offset: u64, chunk: &[u8]) -> Outcome<()> {
        let mut content = self.content.lock().unwrap();
        let range = usize::try_from(offset)
            .ok()
            .and_then(|start| Some(start..start.checked_add(chunk.len())?))
            .filter(|range| range.end <= content.bytes.len() && !content.overlaps(range))
            .ok_or_else(|| {
                Failure::new("EINVAL", "chunk outside the staged size or over another")
                    .path(&self.path)
            })?;
        if range.is_empty() {
            return Ok(());
        }
        content.bytes[range.clone()].copy_from_slice(chunk);
        content.filled.insert(range.start, range.end);
        content.received += chunk.len();
        Ok(())
    }

    /// Writes the whole content to the target as `write` does; refuses before touching it if bytes are missing.
    pub fn commit(&self) -> Outcome<()> {
        let content = self.content.lock().unwrap();
        if content.received != content.bytes.len() {
            return Err(Failure::new("EINVAL", "staged write is incomplete").path(&self.path));
        }
        fs::replace(&self.path, self.parents, &content.bytes)
    }
}

impl Content {
    fn overlaps(&self, range: &Range<usize>) -> bool {
        let before = self.filled.range(..=range.start).next_back();
        let after = self.filled.range(range.start..).next();
        before.is_some_and(|(_, &end)| end > range.start)
            || after.is_some_and(|(&start, _)| start < range.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A folder of its own, removed when dropped, and the path of a file in it.
    struct Dir(std::path::PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn target() -> (Dir, String) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = Dir(std::env::temp_dir().join(format!(
            "zack-hands-staged-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        std::fs::create_dir_all(&dir.0).unwrap();
        let path = dir.0.join("file.txt").to_string_lossy().into_owned();
        (dir, path)
    }

    fn staged(path: &str, size: u64, first: &[u8]) -> Outcome<StagedWrite> {
        StagedWrite::new(path, true, size, first, &Default::default())
    }

    #[test]
    fn what_waits_for_its_commit_is_bounded_and_given_back() {
        let (_dir, path) = target();
        let budget = Arc::new(Budget::default());
        let stage = || StagedWrite::new(&path, true, 100 << 20, b"", &budget);
        let first = stage().unwrap();
        let _second = stage().unwrap();
        assert_eq!(stage().err().unwrap().code, "EAGAIN");
        drop(first);
        stage().unwrap();
    }

    #[test]
    fn writes_chunks_that_arrive_out_of_order_at_commit() {
        let (_dir, path) = target();
        std::fs::write(&path, "before").unwrap();
        let write = staged(&path, 9, b"abc").unwrap();
        write.put(6, b"ghi").unwrap();
        write.put(3, b"def").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
        write.commit().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abcdefghi");
    }

    #[test]
    fn refuses_chunks_outside_the_size() {
        let (_dir, path) = target();
        let write = staged(&path, 6, b"abc").unwrap();
        assert_eq!(write.put(4, b"def").unwrap_err().code, "EINVAL");
        assert_eq!(write.put(u64::MAX, b"x").unwrap_err().code, "EINVAL");
        assert_eq!(staged(&path, 2, b"abc").err().unwrap().code, "EINVAL");
    }

    #[test]
    fn refuses_a_chunk_over_another_so_a_gap_cannot_pass_as_complete() {
        let (_dir, path) = target();
        let write = staged(&path, 9, b"abc").unwrap();
        write.put(3, b"def").unwrap();
        assert_eq!(write.put(3, b"def").unwrap_err().code, "EINVAL");
        assert_eq!(write.put(5, b"xyz").unwrap_err().code, "EINVAL");
        assert_eq!(write.put(0, b"ab").unwrap_err().code, "EINVAL");
        assert_eq!(write.commit().unwrap_err().code, "EINVAL");
        assert!(!std::path::Path::new(&path).exists());
    }

    #[test]
    fn refuses_to_commit_an_incomplete_write_and_leaves_the_target() {
        let (_dir, path) = target();
        std::fs::write(&path, "before").unwrap();
        let write = staged(&path, 6, b"abc").unwrap();
        assert_eq!(write.commit().unwrap_err().code, "EINVAL");
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
    }
}
