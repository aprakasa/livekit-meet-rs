//! Meeting codes and the links that carry them.

use std::borrow::Cow;
use std::fmt;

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

/// Why some input is not a meeting link. The messages are fit for the user.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LinkError {
    /// The input is blank.
    #[error("enter a meeting code or link")]
    Empty,
    /// The input is a URL or path without a room.
    #[error("this link does not point to a meeting")]
    NotAMeeting,
    /// The percent-encoding does not decode to UTF-8.
    #[error("the link contains invalid characters")]
    Encoding,
}

/// A meeting to join. The passphrase, if any, enables end-to-end encryption;
/// it travels in the URL fragment and is never sent to a server.
#[derive(Clone, PartialEq, Eq)]
pub struct MeetingLink {
    /// The room's name on the LiveKit server.
    pub room: String,
    /// The shared encryption key; `None` for an unencrypted meeting.
    pub passphrase: Option<String>,
}

/// Keeps the passphrase out of logs.
impl fmt::Debug for MeetingLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MeetingLink")
            .field("room", &self.room)
            .field("is_encrypted", &self.passphrase.is_some())
            .finish()
    }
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
    ///
    /// # Errors
    /// Returns a [`LinkError`] when the input is blank, names no room or is
    /// not valid UTF-8 once decoded.
    ///
    /// # Examples
    /// ```
    /// use meet_core::MeetingLink;
    ///
    /// let link = MeetingLink::parse("https://meet.example.com/rooms/abcd-1234#secret")?;
    /// assert_eq!(link.room, "abcd-1234");
    /// # Ok::<(), meet_core::LinkError>(())
    /// ```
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
    #[must_use]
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
        .map(Cow::into_owned)
        .map_err(|_| LinkError::Encoding)
}

/// A room id such as `k3f9-x0ab`.
#[must_use]
pub fn generate_room_id() -> String {
    format!("{}-{}", random_string(4), random_string(4))
}

/// A new end-to-end encryption key, as long as the web app's.
#[must_use]
pub fn generate_passphrase() -> String {
    random_string(64)
}

/// Random lowercase letters and digits from a cryptographically secure source.
#[must_use]
pub fn random_string(length: usize) -> String {
    const CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    (0..length)
        .map(|_| char::from(CHARACTERS[rng.random_range(0..CHARACTERS.len())]))
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn link(room: &str, passphrase: Option<&str>) -> MeetingLink {
        MeetingLink {
            room: room.into(),
            passphrase: passphrase.map(Into::into),
        }
    }

    #[rstest]
    #[case::bare_code(" abcd-1234 ", link("abcd-1234", None))]
    #[case::code_with_passphrase("abcd-1234#s%20x", link("abcd-1234", Some("s x")))]
    #[case::web_link(
        "https://meet.example.com/rooms/abcd-1234?hq=true#pass",
        link("abcd-1234", Some("pass"))
    )]
    #[case::empty_fragment("https://x.test/rooms/my%20room#", link("my room", None))]
    fn parse_should_accept(#[case] input: &str, #[case] expected: MeetingLink) {
        assert_eq!(MeetingLink::parse(input), Ok(expected));
    }

    #[rstest]
    #[case::blank("  ", LinkError::Empty)]
    #[case::link_without_rooms("https://example.com/", LinkError::NotAMeeting)]
    #[case::link_without_a_room_name("https://example.com/rooms/", LinkError::NotAMeeting)]
    #[case::path("a/b", LinkError::NotAMeeting)]
    #[case::invalid_utf8("%ff", LinkError::Encoding)]
    fn parse_should_reject(#[case] input: &str, #[case] expected: LinkError) {
        assert_eq!(MeetingLink::parse(input), Err(expected));
    }

    #[rstest]
    #[case::plain(link("abcd-1234", None))]
    #[case::special_characters(link("ruang rapat", Some("a#b/c ?é")))]
    #[case::generated(MeetingLink::generate(true))]
    fn to_url_should_round_trip_through_parse(#[case] link: MeetingLink) {
        assert_eq!(
            MeetingLink::parse(&link.to_url("http://localhost:3000/")),
            Ok(link)
        );
    }

    #[test]
    fn debug_should_hide_the_passphrase() {
        let debug = format!("{:?}", link("room", Some("hunter2")));
        assert!(!debug.contains("hunter2"), "{debug}");
    }

    #[test]
    fn generate_room_id_should_have_the_web_format() {
        let id = generate_room_id();
        let lengths = id
            .split_once('-')
            .map(|(left, right)| (left.len(), right.len()));
        assert_eq!(lengths, Some((4, 4)), "{id}");
    }

    #[test]
    fn generate_room_id_should_not_repeat() {
        assert_ne!(generate_room_id(), generate_room_id());
    }
}
