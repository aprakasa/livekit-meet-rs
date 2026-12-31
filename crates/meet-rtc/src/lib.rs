//! The LiveKit side of a meeting, independent of any UI framework.

#![deny(missing_docs)]

mod capture;
mod model;
mod video;

pub use capture::camera::{CameraSource, list_cameras};
pub use model::{
    AudioDevice, AudioDevices, ChatEntry, LocalMedia, MeetingEvent, ParticipantView, Quality,
    Snapshot, Status,
};
pub use video::{BgraFrame, VideoFeed};
