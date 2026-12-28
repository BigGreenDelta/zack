pub mod calls;
pub mod card;
pub mod dto;
pub mod fixtures;
pub mod fork;
pub mod fsm;
#[cfg(feature = "http")]
pub mod http;
pub mod loopback;
pub mod mark;
pub mod origin;
pub mod pass;
pub mod place;
pub mod proof;
pub mod registry;
pub mod runner;
pub mod scrub;
pub mod types;
pub use calls::*;
pub use dto::*;
pub use fixtures::*;
pub use pass::*;
pub use registry::{Input, OPERATIONS, Operation, described, operation, ops_for_agents};
pub use types::*;

/// What approving means, the same words on every card. The sentence starts with who it is, and
/// each key then says whether that agent receives it.
pub const fn may_use(keys: usize) -> &'static str {
    if keys == 1 {
        "may use this key"
    } else {
        "may use these keys"
    }
}
