//! Editing state of the game: what is selected, held, pinned and shown, the
//! commands that change it, and the recorded inputs that replay it. Nothing here
//! draws, plays sound or touches storage.

#![forbid(unsafe_code)]

pub mod card;
pub mod cue;
pub mod edit;
pub mod game;
pub mod geometry;
pub mod gesture;
pub mod keys;
pub mod motion;
pub mod record;
pub mod save;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
