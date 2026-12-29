//! Zack desktop: a native Rune app over a local replica.
#[macro_use]
extern crate zack_i18n;

pub mod actions;
pub mod app;
pub mod demo;
pub mod document;
pub mod icons;
pub mod keys;
pub mod look;
pub mod map;
pub mod marks;
pub mod meetings;
pub mod model;
pub mod now;
pub mod papers;
pub mod platform;
#[cfg(any(debug_assertions, feature = "tooling"))]
pub mod scenes;
pub mod screens;
pub mod signin;
pub mod sound;
pub mod state;
pub mod store;
pub mod sync;
pub mod table;
pub mod theme;
pub mod views;
