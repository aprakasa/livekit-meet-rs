//! Keeps the chosen camera meaningful while cameras come and go.

use meet_rtc::CameraSource;

/// The camera to use now that the list has changed. The user's choice stays as
/// long as it is there. The test pattern only stood in for a missing camera.
pub fn choose(
    chosen: Option<&CameraSource>,
    is_on: bool,
    before: &[CameraSource],
    now: &[CameraSource],
) -> Option<CameraSource> {
    let is_real = |camera: &CameraSource| matches!(camera, CameraSource::Device { .. });
    let stands_in = |camera: &CameraSource| {
        !is_on && *camera == CameraSource::TestPattern && !before.iter().any(is_real)
    };
    chosen
        .filter(|camera| now.contains(camera) && !stands_in(camera))
        .or(now.first())
        .cloned()
}
#[cfg(test)]
mod tests {
    use rstest::rstest;

    use meet_rtc::CameraIndex;

    use super::*;

    fn camera(id: &str) -> CameraSource {
        CameraSource::Device {
            index: CameraIndex::String(id.to_owned()),
            name: "Webcam".to_owned(),
        }
    }

    fn list(ids: &[&str]) -> Vec<CameraSource> {
        let devices = ids.iter().map(|id| camera(id));
        devices.chain([CameraSource::TestPattern]).collect()
    }

    #[rstest]
    #[case::another_plugged_in(&["a"], &["b", "a"], "a")]
    #[case::another_unplugged(&["b", "a"], &["a"], "a")]
    #[case::itself_unplugged(&["a", "b"], &["b"], "b")]
    fn choose_should_stay_with_the_camera_while_it_is_there(
        #[case] before: &[&str],
        #[case] now: &[&str],
        #[case] expected: &str,
    ) {
        let chosen = choose(Some(&camera("a")), true, &list(before), &list(now));
        assert_eq!(chosen, Some(camera(expected)));
    }

    #[rstest]
    #[case::stand_in(&[], false, camera("a"))]
    #[case::in_use(&[], true, CameraSource::TestPattern)]
    #[case::wanted(&["b"], false, CameraSource::TestPattern)]
    fn choose_should_replace_the_test_pattern_only_if_it_stood_in(
        #[case] before: &[&str],
        #[case] is_on: bool,
        #[case] expected: CameraSource,
    ) {
        let pattern = CameraSource::TestPattern;
        let chosen = choose(Some(&pattern), is_on, &list(before), &list(&["a", "b"]));
        assert_eq!(chosen, Some(expected));
    }

    #[test]
    fn choose_should_fall_back_to_the_test_pattern() {
        let chosen = choose(Some(&camera("a")), true, &list(&["a"]), &list(&[]));
        assert_eq!(chosen, Some(CameraSource::TestPattern));
    }
}
