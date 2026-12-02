//! The launcher and in-game menu.
//!
//! Pure Rust and OS independent: it draws into a [`canvas::Canvas`] and reacts to [`app::Nav`]
//! events, so it is tested on the host and shown on the Wii U by `cafe::display`.
#![allow(dead_code)]

pub mod app;
pub mod blit;
pub mod canvas;
pub mod font;
pub mod frameskip;
pub mod nav;
pub mod rom;
pub mod settings;
pub mod theme;

#[allow(unused_imports)]
pub use app::{Action, Gui, Nav};

#[cfg(test)]
mod tests;
