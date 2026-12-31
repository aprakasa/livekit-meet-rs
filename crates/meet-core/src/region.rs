//! Region pinning for LiveKit Cloud.

use url::Url;

const LIVEKIT_CLOUD_SUFFIX: &str = ".livekit.cloud";

/// Why a URL could not be pinned to a region.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegionError {
    /// The project URL is malformed.
    #[error("invalid LiveKit URL: {0}")]
    Url(#[from] url::ParseError),
    /// The region is not a single DNS label.
    #[error("invalid region")]
    Region,
}

/// Pins a LiveKit Cloud project URL to `region`. URLs of other hosts are
/// returned unchanged, but the region is validated all the same.
///
/// # Errors
/// - [`RegionError::Url`] if `project_url` is not a URL.
/// - [`RegionError::Region`] if `region` could change the domain.
///
/// # Examples
/// ```
/// let url = meet_core::region_url("wss://demo.livekit.cloud", Some("eu"))?;
/// assert_eq!(url, "wss://demo.eu.production.livekit.cloud/");
/// # Ok::<(), meet_core::RegionError>(())
/// ```
pub fn region_url(project_url: &str, region: Option<&str>) -> Result<String, RegionError> {
    let mut url = Url::parse(project_url)?;
    let Some(region) = region.filter(|region| !region.is_empty()) else {
        return Ok(url.into());
    };
    if !is_dns_label(region) {
        return Err(RegionError::Region);
    }

    let host = url.host_str().unwrap_or_default().to_owned();
    if host.ends_with(LIVEKIT_CLOUD_SUFFIX) {
        let (project, rest) = host.split_once('.').ok_or(RegionError::Region)?;
        let environment = if rest.starts_with("staging.") {
            ""
        } else {
            "production."
        };
        url.set_host(Some(&format!("{project}.{region}.{environment}{rest}")))?;
    }
    Ok(url.into())
}

/// A single lowercase DNS label, so a region can never change the domain.
fn is_dns_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    //! Ported from LiveKit Meet's `getLiveKitURL.test.ts`.

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::no_region(
        "https://myproject.livekit.cloud",
        None,
        "https://myproject.livekit.cloud/"
    )]
    #[case::https(
        "https://myproject.livekit.cloud",
        Some("eu"),
        "https://myproject.eu.production.livekit.cloud/"
    )]
    #[case::websocket(
        "wss://myproject.livekit.cloud",
        Some("us-west"),
        "wss://myproject.us-west.production.livekit.cloud/"
    )]
    #[case::staging(
        "https://myproject.staging.livekit.cloud",
        Some("eu"),
        "https://myproject.eu.staging.livekit.cloud/"
    )]
    #[case::path_and_query(
        "https://myproject.livekit.cloud/room?foo=bar",
        Some("ap"),
        "https://myproject.ap.production.livekit.cloud/room?foo=bar"
    )]
    #[case::other_host("https://example.com", Some("us"), "https://example.com/")]
    #[case::lookalike_host(
        "wss://livekit.cloud.example.com",
        Some("eu"),
        "wss://livekit.cloud.example.com/"
    )]
    fn region_url_should_return(
        #[case] url: &str,
        #[case] region: Option<&str>,
        #[case] expected: &str,
    ) {
        assert_eq!(region_url(url, region).as_deref(), Ok(expected));
    }

    #[rstest]
    fn region_url_should_reject_anything_but_a_dns_label(
        #[values("wss://myproject.livekit.cloud", "wss://example.com")] url: &str,
        #[values(
            "example.com/x",
            "example.com?",
            "example.com#",
            "example.com\\x",
            "example.com%2Fx",
            "a.b",
            "a@example.com/x",
            "example.com:443/x",
            "EU",
            "-eu",
            "eu-",
            " eu",
            "eu ",
            &"x".repeat(64)
        )]
        region: &str,
    ) {
        assert_eq!(region_url(url, Some(region)), Err(RegionError::Region));
    }
}
