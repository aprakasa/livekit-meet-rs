//! What the desktop app and the API server say to each other.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Response of `GET /api/connection-details`, identical to LiveKit Meet's.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDetails {
    /// The LiveKit server to connect to.
    pub server_url: String,
    /// The room the token is for.
    pub room_name: String,
    /// The name others will see.
    pub participant_name: String,
    /// The join token, a secret of this participant.
    pub participant_token: String,
}

/// Keeps the join token out of logs.
impl fmt::Debug for ConnectionDetails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionDetails")
            .field("server_url", &self.server_url)
            .field("room_name", &self.room_name)
            .field("participant_name", &self.participant_name)
            .field("participant_token", &"<redacted>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details() -> ConnectionDetails {
        ConnectionDetails {
            server_url: "wss://example.com".into(),
            room_name: "abcd-1234".into(),
            participant_name: "Ayu".into(),
            participant_token: "secret-token".into(),
        }
    }

    #[test]
    fn serialize_should_use_the_web_field_names() {
        assert_eq!(
            serde_json::to_value(details()).expect("serializes"),
            serde_json::json!({
                "serverUrl": "wss://example.com",
                "roomName": "abcd-1234",
                "participantName": "Ayu",
                "participantToken": "secret-token",
            })
        );
    }

    #[test]
    fn debug_should_hide_the_token() {
        assert!(!format!("{:?}", details()).contains("secret-token"));
    }
}
