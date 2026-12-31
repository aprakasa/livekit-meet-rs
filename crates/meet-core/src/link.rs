use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use rand::Rng;
use url::Url;

/// Characters `encodeURIComponent` leaves as they are.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LinkError {
    #[error("enter a meeting code or link")]
    Empty,
    #[error("this link does not point to a meeting")]
    NotAMeeting,
    #[error("the link contains invalid characters")]
    Encoding,
}

/// A meeting to join. The passphrase, if any, enables end-to-end encryption;
/// it travels in the URL fragment and is never sent to a server.
#[derive(Clone, PartialEq, Eq)]
pub struct MeetingLink {
    pub room: String,
    pub passphrase: Option<String>,
}

impl MeetingLink {
    /// A new meeting with a random room id.
    pub fn generate(encrypted: bool) -> Self {
        Self {
            room: generate_room_id(),
            passphrase: encrypted.then(generate_passphrase),
        }
    }

    /// Accepts a bare code (`abcd-1234`), a code with a passphrase
    /// (`abcd-1234#secret`) or a LiveKit Meet link (`https://…/rooms/abcd-1234#secret`).
    pub fn parse(input: &str) -> Result<Self, LinkError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(LinkError::Empty);
        }

        let (path, fragment) = match input.split_once('#') {
            Some((path, fragment)) => (path, Some(fragment)),
            None => (input, None),
        };
        let room = if path.contains("://") {
            let url = Url::parse(path).map_err(|_| LinkError::NotAMeeting)?;
            let mut segments = url.path_segments().ok_or(LinkError::NotAMeeting)?;
            segments
                .by_ref()
                .find(|segment| *segment == "rooms")
                .ok_or(LinkError::NotAMeeting)?;
            decode(segments.next().unwrap_or_default())?
        } else {
            decode(path)?
        };
        if room.is_empty() || room.contains('/') {
            return Err(LinkError::NotAMeeting);
        }

        let passphrase = fragment
            .filter(|fragment| !fragment.is_empty())
            .map(decode)
            .transpose()?;
        Ok(Self { room, passphrase })
    }

    /// The shareable link, in the same shape the web app uses.
    pub fn to_url(&self, base_url: &str) -> String {
        let mut url = format!(
            "{}/rooms/{}",
            base_url.trim_end_matches('/'),
            utf8_percent_encode(&self.room, COMPONENT)
        );
        if let Some(passphrase) = &self.passphrase {
            url.push('#');
            url.extend(utf8_percent_encode(passphrase, COMPONENT));
        }
        url
    }
}

fn decode(value: &str) -> Result<String, LinkError> {
    percent_decode_str(value)
        .decode_utf8()
        .map(|value| value.into_owned())
        .map_err(|_| LinkError::Encoding)
}

/// A room id such as `k3f9-x0ab`.
pub fn generate_room_id() -> String {
    format!("{}-{}", random_string(4), random_string(4))
}

pub fn generate_passphrase() -> String {
    random_string(64)
}

/// Random lowercase letters and digits from a cryptographically secure source.
pub fn random_string(length: usize) -> String {
    const CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    (0..length)
        .map(|_| char::from(CHARACTERS[rng.random_range(0..CHARACTERS.len())]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(room: &str, passphrase: Option<&str>) -> MeetingLink {
        MeetingLink {
            room: room.into(),
            passphrase: passphrase.map(Into::into),
        }
    }

    #[track_caller]
    fn check(input: &str, expected: Result<MeetingLink, LinkError>) {
        assert!(MeetingLink::parse(input) == expected, "{input:?}");
    }

    #[test]
    fn parses_codes_and_links() {
        check(" abcd-1234 ", Ok(link("abcd-1234", None)));
        check("abcd-1234#s%20x", Ok(link("abcd-1234", Some("s x"))));
        check(
            "https://meet.example.com/rooms/abcd-1234?hq=true#pass",
            Ok(link("abcd-1234", Some("pass"))),
        );
        check("https://x.test/rooms/my%20room#", Ok(link("my room", None)));
    }

    #[test]
    fn rejects_other_input() {
        check("  ", Err(LinkError::Empty));
        check("https://example.com/", Err(LinkError::NotAMeeting));
        check("https://example.com/rooms/", Err(LinkError::NotAMeeting));
        check("a/b", Err(LinkError::NotAMeeting));
        check("%ff", Err(LinkError::Encoding));
    }

    #[test]
    fn links_round_trip() {
        for link in [
            link("abcd-1234", None),
            link("ruang rapat", Some("a#b/c ?é")),
            MeetingLink::generate(true),
        ] {
            check(&link.to_url("http://localhost:3000/"), Ok(link));
        }
    }

    #[test]
    fn room_ids_have_the_web_format() {
        let id = generate_room_id();
        let (left, right) = id.split_once('-').expect("has a dash");
        assert_eq!((left.len(), right.len()), (4, 4));
        assert_ne!(id, generate_room_id());
    }
}
