//! A wiki page: its text as blocks, the editor over them, and what happens when two people change it.
mod blocks;
pub mod edit;
pub mod inline;
mod merge;
pub mod paste;
use blocks::options;
pub use blocks::{Block, Doc, Kind};
pub use merge::{Clash, added, field, merge, resolved};

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod tests;
