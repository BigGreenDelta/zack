//! What the rules of a view mean, for records in memory. `zack_core::crm::query` says the same in SQL.
use crate::Time;

/// How a moment is stored in an own field.
pub fn moment(at: Time) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
