//! Reusable GPUI pieces of a meeting. They know the types of `meet-rtc`, but
//! nothing about the app's screens.

#![deny(missing_docs)]

pub mod grid;
pub mod theme;
mod tile;
mod video;

pub use tile::{ParticipantTile, TileKind};
pub use video::{VideoFit, VideoView};
