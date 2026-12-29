//! Customers: companies, deals, what was said with them, and how a team sorts all of it.
//!
//! A shared record never points at a private one, so whoever sees a record sees everything it
//! names. People are in `contacts.rs`, and a task with a customer is an ordinary issue.

pub(crate) mod companies;
pub mod deals;
pub(crate) mod hand;
pub(crate) mod home;
pub mod import;
pub(crate) mod kin;
pub(crate) mod links;
pub mod mail;
pub mod merge;
pub(crate) mod notes;
pub(crate) mod older;
pub mod query;
pub(crate) mod setup;
mod upgrade;
