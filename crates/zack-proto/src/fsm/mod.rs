//! Context facts must be computed under the caller's lock, never supplied by a client.
pub mod issue;
pub mod oauth;
pub mod proposal;
pub mod request;
pub mod vault;

use crate::{ErrorCode, Rev, Time};
use chrono::Duration;

#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub now: Time,
    pub actor: crate::Id,
    pub human: bool,
    pub authorized: bool,
    pub expected: Rev,
    pub current: Rev,
}
impl Context {
    fn check(self) -> Result<(), ErrorCode> {
        if !self.authorized {
            return Err(ErrorCode::Forbidden);
        }
        if self.current != self.expected {
            return Err(ErrorCode::StaleRevision);
        }
        Ok(())
    }
}
fn after(now: Time, d: Duration) -> Result<Time, ErrorCode> {
    now.checked_add_signed(d).ok_or(ErrorCode::InvalidInput)
}
