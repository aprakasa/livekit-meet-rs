//! The LiveKit side of a meeting, independent of any UI framework.
//!
//! [`Meeting::join`] starts an actor that owns the room. The UI sends it
//! [`Command`]s and receives [`MeetingEvent`]s; participants arrive as complete
//! [`Snapshot`]s, and video as [`VideoFeed`]s that always hold the latest frame.

#![deny(missing_docs)]

mod actor;
mod audio;
mod background;
mod capture;
mod model;
mod preview;
mod recorder;
mod video;

pub use actor::{Command, JoinRequest, Meeting};
pub use audio::Microphones;
pub use background::Background;
pub use capture::camera::{CameraSource, list_cameras};
pub use capture::screen::{ScreenKind, ScreenSource, list_screens};
pub use model::{
    AudioDevice, AudioDevices, CameraState, ChatEntry, Encryption, LocalMedia, MeetingEvent,
    ParticipantView, Quality, Snapshot, Status,
};
pub use nokhwa::utils::CameraIndex;
pub use preview::{CameraPreview, PreviewEvent};
pub use video::{BgraFrame, VideoFeed};
