//! Code shared by the plugins in this repository. Only code that was the same in more than one
//! plugin lives here; anything that gives a plugin its own look or sound stays with that plugin.
//!
//! - `decode` (feature `decode`): reading audio files of the usual formats through symphonia.
//! - `gui` (feature `gui`): colour, text and parameter helpers for egui editors.
//! - `desktop`: showing folders in the file manager.

pub mod desktop;
#[cfg(feature = "decode")]
pub mod decode;
#[cfg(feature = "gui")]
pub mod gui;
