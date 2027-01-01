//! What the UI gets to know about a meeting.

use std::time::SystemTime;

use crate::background::Background;
use crate::video::VideoFeed;

/// The state of the connection to the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Joining for the first time.
    Connecting,
    /// In the room.
    Connected,
    /// The connection was lost and is being restored.
    Reconnecting,
}

/// How well a participant is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// Nothing worth mentioning.
    #[default]
    Good,
    /// Others may see or hear them badly.
    Poor,
    /// Nothing arrives from them any more.
    Lost,
}

/// Whether what a participant sends is end-to-end encrypted, as far as the
/// server tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encryption {
    /// They publish nothing that could tell.
    #[default]
    Unknown,
    /// Everything they publish is encrypted.
    Encrypted,
    /// They publish something that is not encrypted.
    Unencrypted,
    /// What they publish is encrypted but cannot be decrypted here, most likely
    /// because their passphrase is another one.
    Undecryptable,
}

/// One person in the meeting.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticipantView {
    /// Unique within the room.
    pub identity: String,
    /// The name to show; the identity if they have none.
    pub name: String,
    /// Whether this is the user of this app.
    pub is_local: bool,
    /// Whether they are audible right now.
    pub is_speaking: bool,
    /// Whether their microphone is off.
    pub is_muted: bool,
    /// The quality of their connection.
    pub quality: Quality,
    /// Whether others could listen in on them.
    pub encryption: Encryption,
    /// Their camera, while it is on.
    pub camera: Option<VideoFeed>,
    /// Their screen, while they share it.
    pub screen: Option<VideoFeed>,
}

/// What the user's camera is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraState {
    /// Nobody sees the user.
    #[default]
    Off,
    /// It is being opened, which can take seconds. Turning it off cancels that.
    Starting,
    /// Others see its picture.
    On,
}

/// What the local participant is currently publishing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalMedia {
    /// Whether the microphone is live.
    pub microphone: bool,
    /// Whether the camera is on, or about to be.
    pub camera: CameraState,
    /// Whether a screen or window is shared.
    pub screen: bool,
    /// What the camera shows behind the user.
    pub background: Background,
}

/// Everything the UI shows about the room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The local participant first, then the others in order of arrival.
    pub participants: Vec<ParticipantView>,
    /// The state of the user's own devices.
    pub local: LocalMedia,
    /// Whether the server is recording the meeting.
    pub is_recording: bool,
}

/// A chat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatEntry {
    /// The sender's name at the time.
    pub sender: String,
    /// Whether the user wrote it.
    pub is_local: bool,
    /// Whether it was end-to-end encrypted on its way.
    pub is_encrypted: bool,
    /// The message itself.
    pub text: String,
    /// When it was sent, or for others' messages when it arrived.
    pub sent_at: SystemTime,
}

/// A microphone or speaker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    /// Selects the device in a [`Command`](crate::Command).
    pub id: String,
    /// The system's name for it.
    pub name: String,
}

/// The audio devices of this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDevices {
    /// Devices to record from.
    pub microphones: Vec<AudioDevice>,
    /// Devices to play through.
    pub speakers: Vec<AudioDevice>,
    /// The microphone in use, or `None` while the system decides.
    pub microphone_id: Option<String>,
    /// The speaker in use, or `None` while the system decides.
    pub speaker_id: Option<String>,
}

/// Something the UI should react to.
#[derive(Clone, Debug)]
pub enum MeetingEvent {
    /// The connection changed.
    Status(Status),
    /// The room changed; replaces the previous snapshot.
    Snapshot(Snapshot),
    /// The devices to choose from.
    AudioDevices(AudioDevices),
    /// A message was sent or received.
    Chat(ChatEntry),
    /// Something failed but the meeting goes on.
    Warning(String),
    /// The last event.
    Ended {
        /// Why the meeting ended; `None` when the user left.
        error: Option<String>,
    },
}
