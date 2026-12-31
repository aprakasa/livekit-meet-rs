use url::Url;

const LIVEKIT_CLOUD_SUFFIX: &str = ".livekit.cloud";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegionError {
    #[error("invalid LiveKit URL: {0}")]
    Url(#[from] url::ParseError),
    #[error("invalid region")]
    Region,
}

/// Pins a LiveKit Cloud project URL to `region`. URLs of other hosts are
/// returned unchanged, but the region is validated all the same.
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

/// Ported from LiveKit Meet's `getLiveKitURL.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(url: &str, region: Option<&str>, expected: &str) {
        assert_eq!(region_url(url, region).as_deref(), Ok(expected));
    }

    #[test]
    fn keeps_the_url_without_a_region() {
        check(
            "https://myproject.livekit.cloud",
            None,
            "https://myproject.livekit.cloud/",
        );
    }

    #[test]
    fn inserts_the_region() {
        check(
            "https://myproject.livekit.cloud",
            Some("eu"),
            "https://myproject.eu.production.livekit.cloud/",
        );
        check(
            "wss://myproject.livekit.cloud",
            Some("us-west"),
            "wss://myproject.us-west.production.livekit.cloud/",
        );
    }

    #[test]
    fn preserves_staging() {
        check(
            "https://myproject.staging.livekit.cloud",
            Some("eu"),
            "https://myproject.eu.staging.livekit.cloud/",
        );
    }

    #[test]
    fn preserves_path_and_query() {
        check(
            "https://myproject.livekit.cloud/room?foo=bar",
            Some("ap"),
            "https://myproject.ap.production.livekit.cloud/room?foo=bar",
        );
    }

    #[test]
    fn leaves_other_hosts_alone() {
        check("https://example.com", Some("us"), "https://example.com/");
        check(
            "wss://livekit.cloud.example.com",
            Some("eu"),
            "wss://livekit.cloud.example.com/",
        );
    }

    #[test]
    fn rejects_invalid_regions() {
        let too_long = "x".repeat(64);
        for region in [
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
            &too_long,
        ] {
            for url in ["wss://myproject.livekit.cloud", "wss://example.com"] {
                assert_eq!(
                    region_url(url, Some(region)),
                    Err(RegionError::Region),
                    "{region:?}"
                );
            }
        }
    }
}
