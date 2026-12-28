//! Takes secrets out of a stream of bytes.
use zeroize::Zeroizing;

const REDACTED: &[u8] = b"[REDACTED]";

/// Replaces every exact occurrence of a secret, wherever the reads happen to split it.
/// Overlapping occurrences are covered by one marker.
pub struct Scrubber {
    secrets: Vec<Zeroizing<Vec<u8>>>,
    /// Bytes that some secret begins with. All others pass without a comparison.
    starts: [bool; 256],
    /// Unreleased bytes: the start of a possible match.
    held: Zeroizing<Vec<u8>>,
    /// How many bytes at the front of `held` belong to a match that already has its marker.
    covered: usize,
}
impl Scrubber {
    pub fn new(mut secrets: Vec<Zeroizing<Vec<u8>>>) -> Self {
        secrets.retain(|v| !v.is_empty());
        let longest = secrets.iter().map(|v| v.len()).max().unwrap_or(0);
        let mut starts = [false; 256];
        for secret in &secrets {
            starts[usize::from(secret[0])] = true;
        }
        Self {
            secrets,
            starts,
            // Large enough that ordinary reads leave no copies behind by growing it.
            held: Zeroizing::new(Vec::with_capacity(longest + 32 * 1024)),
            covered: 0,
        }
    }
    pub fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(chunk);
        self.release(false)
    }
    pub fn finish(&mut self) -> Vec<u8> {
        self.release(true)
    }
    fn release(&mut self, end: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.held.len());
        let mut at = 0;
        while at < self.held.len() {
            let rest = &self.held[at..];
            let mut matched = 0;
            let mut undecided = false;
            let secrets = if self.starts[usize::from(rest[0])] {
                self.secrets.as_slice()
            } else {
                &[]
            };
            for secret in secrets {
                if rest.starts_with(secret) {
                    matched = matched.max(secret.len());
                } else if !end && secret.starts_with(rest) {
                    undecided = true;
                }
            }
            if undecided {
                break;
            }
            if matched > 0 {
                if self.covered == 0 {
                    out.extend_from_slice(REDACTED);
                }
                self.covered = self.covered.max(matched);
            }
            if self.covered > 0 {
                self.covered -= 1;
            } else {
                out.push(rest[0]);
            }
            at += 1;
        }
        // Moves the undecided tail to the front and clears the bytes behind it.
        let len = self.held.len();
        self.held.copy_within(at.., 0);
        self.held[len - at..].fill(0);
        self.held.truncate(len - at);
        out
    }
}
