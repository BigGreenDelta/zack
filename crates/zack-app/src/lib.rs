//! Zack desktop: a native Rune app over a local replica.
pub mod actions;
pub mod app;
pub mod demo;
pub mod document;
pub(crate) mod files;
pub mod icons;
pub mod keys;
pub mod look;
pub mod marks;
pub mod model;
pub mod platform;
#[cfg(any(debug_assertions, feature = "tooling"))]
pub mod scenes;
pub mod signin;
pub mod sound;
pub mod state;
pub mod store;
pub mod sync;
pub mod table;
pub mod theme;
pub mod views;
