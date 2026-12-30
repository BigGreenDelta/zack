pub mod access;
pub mod calls;
pub mod card;
pub mod crm_columns;
pub mod crm_fields;
pub mod csv;
pub mod diff;
pub mod dto;
pub mod feedback;
pub mod fixtures;
pub mod fork;
pub mod fsm;
pub mod help;
pub mod history;
pub mod house;
#[cfg(feature = "http")]
pub mod http;
pub mod instead;
pub mod loopback;
pub mod mark;
pub mod me;
pub mod newer;
pub mod now;
pub mod nudge;
pub mod offer;
pub mod origin;
pub mod original;
pub mod parts;
pub mod pass;
pub mod phrase;
pub mod pick;
pub mod place;
pub mod proof;
pub mod registry;
pub mod road;
pub mod rules;
pub mod runner;
pub mod same;
pub mod screen;
pub mod scrub;
pub mod secrets;
pub mod shared;
pub mod sheet;
pub mod types;
pub mod web;
pub mod when;
pub use calls::*;
pub use dto::*;
pub use fixtures::*;
pub use help::*;
pub use house::*;
pub use newer::{Answer, read_reply};
pub use pass::*;
pub use registry::{
    CUSTOMER, Input, OPERATIONS, Operation, callable, described, offered, operation,
    ops_for_agents, web_operation,
};
pub use screen::{SCREEN_LIST, SCREEN_USE};
pub use types::*;
pub use web::*;

/// What approving means, the same words on every card. The sentence starts with who it is, and
/// each key then says whether that agent receives it.
pub const fn may_use(keys: usize) -> &'static str {
    if keys == 1 {
        "may use this key"
    } else {
        "may use these keys"
    }
}
