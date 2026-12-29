//! Time that also passes while the machine sleeps.

use std::time::{Duration, Instant, SystemTime};

/// A moment to measure from. The monotonic clock stands still during sleep on Linux and macOS, the wall clock can be
/// set back: the later of the two counts, so neither makes a session longer.
#[derive(Clone, Copy)]
pub struct Clock {
    steady: Instant,
    wall: SystemTime,
}

impl Clock {
    pub fn now() -> Clock {
        Clock {
            steady: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.steady
            .elapsed()
            .max(self.wall.elapsed().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_counts_and_a_clock_set_back_does_not_help() {
        let hour = Duration::from_secs(3600);
        let mut slept = Clock::now();
        slept.wall -= hour;
        assert!(slept.elapsed() >= hour);
        let mut set_back = Clock::now();
        set_back.wall += hour;
        set_back.steady -= Duration::from_secs(60);
        assert!(set_back.elapsed() >= Duration::from_secs(60));
    }
}
