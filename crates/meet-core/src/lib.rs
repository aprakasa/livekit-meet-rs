//! Logic shared by the desktop app and the API server.

#![deny(missing_docs)]

mod link;
mod region;
mod wire;

pub use link::{LinkError, MeetingLink, generate_passphrase, generate_room_id, random_string};
pub use region::{RegionError, region_url};
pub use wire::ConnectionDetails;
