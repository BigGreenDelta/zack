//! What the other side sent and what still waits here: file contents not yet written, input a program has not read,
//! requests in line. All of it together is bounded, so that nobody fills this machine's memory.

use crate::errors::Failure;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: usize = 256 * 1024 * 1024;
/// What anything costs that waits, however small it is.
const OVERHEAD: usize = 1024;

#[derive(Default)]
pub struct Budget(AtomicUsize);

/// A part of the budget, given back when dropped.
pub struct Share {
    budget: Arc<Budget>,
    bytes: usize,
}

impl Budget {
    pub fn share(self: &Arc<Self>, bytes: usize) -> Result<Share, Failure> {
        let bytes = bytes.saturating_add(OVERHEAD);
        let fits = |taken: usize| taken.checked_add(bytes).filter(|&taken| taken <= LIMIT);
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, fits)
            .map_err(|_| {
                Failure::new(
                    "EAGAIN",
                    "Too much at once: at most 256 MiB may wait here to be written. This was not taken, everything else goes on.",
                )
            })?;
        Ok(Share {
            budget: self.clone(),
            bytes,
        })
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.budget.0.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}
