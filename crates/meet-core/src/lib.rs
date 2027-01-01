//! Meeting links and the messages of LiveKit Meet's API.

#![deny(missing_docs)]

mod link;
mod wire;

pub use link::{LinkError, MeetingLink, generate_passphrase, generate_room_id};
pub use wire::ConnectionDetails;
