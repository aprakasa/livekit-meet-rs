use serde::{Deserialize, Serialize};
use std::fmt;

/// Response of `GET /api/connection-details`, identical to LiveKit Meet's.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDetails {
    pub server_url: String,
    pub room_name: String,
    pub participant_name: String,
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
    fn uses_the_web_field_names() {
        let json = serde_json::to_value(details()).expect("serializes");
        assert_eq!(json["serverUrl"], "wss://example.com");
        assert_eq!(json["roomName"], "abcd-1234");
        assert_eq!(json["participantName"], "Ayu");
        assert_eq!(json["participantToken"], "secret-token");
    }

    #[test]
    fn debug_hides_the_token() {
        assert!(!format!("{:?}", details()).contains("secret-token"));
    }
}
