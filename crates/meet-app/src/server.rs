//! Which LiveKit Meet server hands out the tokens for joining.

use std::fs;
use std::path::Path;

use reqwest::Url;

use crate::storage;

/// LiveKit's own, where people can also join from a browser.
pub const DEFAULT: &str = "https://meet.livekit.io";

/// The name of the file that remembers the choice.
const FILE: &str = "server";

/// The server from `MEET_API_URL`, or else the last choice, or else the default.
pub fn load() -> String {
    let from_env = std::env::var("MEET_API_URL").unwrap_or_default();
    if !from_env.trim().is_empty()
        && let Some(server) = parse(&from_env)
    {
        return server;
    }
    storage::file(FILE).map_or_else(|| DEFAULT.to_owned(), |file| load_from(&file))
}

/// Keeps the choice for the next start.
pub fn remember(server: &str) {
    if let Some(file) = storage::file(FILE)
        && let Err(err) = storage::write(&file, server)
    {
        log::warn!("could not remember the server: {err}");
    }
}

/// Accepts an address with or without `https://`, such as a link to one of its
/// meetings. Nothing means the default server.
pub fn parse(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return Some(DEFAULT.to_owned());
    }
    let url = if input.contains("://") {
        Url::parse(input)
    } else {
        Url::parse(&format!("https://{input}"))
    }
    .ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// The address as people write it.
pub fn short_name(server: &str) -> &str {
    server.strip_prefix("https://").unwrap_or(server)
}

fn load_from(file: &Path) -> String {
    fs::read_to_string(file)
        .ok()
        .and_then(|saved| parse(&saved))
        .unwrap_or_else(|| DEFAULT.to_owned())
}

#[cfg(test)]
mod tests {
    use std::io;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::nothing("  ", DEFAULT)]
    #[case::host("meet.example.com", "https://meet.example.com")]
    #[case::trailing_slash("https://meet.example.com/", "https://meet.example.com")]
    #[case::meeting_link(
        "https://meet.example.com/rooms/abcd-1234#secret",
        "https://meet.example.com"
    )]
    #[case::port("localhost:3000", "https://localhost:3000")]
    #[case::without_encryption("http://localhost:3000", "http://localhost:3000")]
    fn parse_should_accept(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(parse(input).as_deref(), Some(expected));
    }

    #[rstest]
    #[case::other_scheme("wss://meet.example.com")]
    #[case::file("file:///etc/passwd")]
    #[case::no_host("https://")]
    #[case::space("my server")]
    fn parse_should_reject(#[case] input: &str) {
        assert_eq!(parse(input), None);
    }

    #[test]
    fn load_should_return_what_was_saved() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("server");
        storage::write(&file, "https://meet.example.com")?;
        assert_eq!(load_from(&file), "https://meet.example.com");
        Ok(())
    }

    #[test]
    fn load_should_use_the_default_without_a_file() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        assert_eq!(load_from(&folder.path().join("server")), DEFAULT);
        Ok(())
    }
}
