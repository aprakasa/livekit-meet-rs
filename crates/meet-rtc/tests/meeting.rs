//! Meetings on a real server. Start one with `livekit-server --dev`, then run
//! `cargo test -p meet-rtc --test meeting -- --ignored`.
#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed setup should fail the test"
)]

use std::time::Duration;

use livekit_api::access_token::{AccessToken, VideoGrants};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

use meet_rtc::{
    Background, BgraFrame, CameraSource, Command, JoinRequest, Meeting, MeetingEvent, Snapshot,
    VideoFeed,
};

const URL: &str = "ws://127.0.0.1:7880";
const PATIENCE: Duration = Duration::from_secs(20);

struct Guest {
    meeting: Meeting,
    events: UnboundedReceiver<MeetingEvent>,
    latest: Snapshot,
}

impl Guest {
    async fn join(room: &str, name: &str, passphrase: Option<&str>) -> Self {
        Self::join_with(room, name, passphrase, None).await
    }

    /// Joins and waits until in the room.
    async fn join_with(
        room: &str,
        name: &str,
        passphrase: Option<&str>,
        camera: Option<CameraSource>,
    ) -> Self {
        // Shown with `RUST_LOG=debug`; only the first of the tests gets to set it up.
        let _ = env_logger::builder().is_test(true).try_init();
        let token = AccessToken::with_api_key("devkey", "secret")
            .with_identity(name)
            .with_name(name)
            .with_grants(VideoGrants {
                room: room.to_owned(),
                room_join: true,
                ..Default::default()
            })
            .to_jwt()
            .unwrap();
        let request = JoinRequest {
            server_url: URL.to_owned(),
            token,
            passphrase: passphrase.map(ToOwned::to_owned),
            microphone: false,
            camera,
        };
        let (meeting, events) = Meeting::join(&Handle::current(), request);
        let mut guest = Self {
            meeting,
            events,
            latest: Snapshot::default(),
        };
        guest
            .snapshot(|snapshot| (!snapshot.participants.is_empty()).then_some(()))
            .await;
        guest
    }

    async fn event<T>(&mut self, mut pick: impl FnMut(MeetingEvent) -> Option<T>) -> T {
        let search = async {
            loop {
                let event = self.events.recv().await.expect("the meeting goes on");
                let description = format!("{event:?}");
                if let MeetingEvent::Snapshot(snapshot) = &event {
                    self.latest = snapshot.clone();
                }
                if let Some(found) = pick(event) {
                    return found;
                }
                assert!(!description.starts_with("Ended"), "{description}");
            }
        };
        timeout(PATIENCE, search).await.expect("in time")
    }

    /// Looks at the current state of the room first, then at every change.
    async fn snapshot<T>(&mut self, mut pick: impl FnMut(&Snapshot) -> Option<T>) -> T {
        if let Some(found) = pick(&self.latest) {
            return found;
        }
        self.event(|event| match event {
            MeetingEvent::Snapshot(snapshot) => pick(&snapshot),
            _ => None,
        })
        .await
    }

    /// The camera of the only other participant, once it is on.
    async fn others_camera(&mut self) -> VideoFeed {
        self.snapshot(|snapshot| {
            snapshot
                .participants
                .iter()
                .find(|participant| !participant.is_local)?
                .camera
                .clone()
        })
        .await
    }

    fn turn_camera_on(&self) {
        self.meeting
            .send(Command::SetCamera(Some(CameraSource::TestPattern)));
    }
}

async fn next_frame(feed: &VideoFeed) -> BgraFrame {
    let mut frames = feed.frames();
    loop {
        if let Some(frame) = feed.take_frame() {
            return frame;
        }
        frames.changed().await.unwrap();
    }
}

/// Whether the frame shows the test pattern's first bar, which is light grey.
fn shows_test_pattern(frame: &BgraFrame) -> bool {
    let row = frame.height as usize / 2 * frame.width as usize;
    let pixel = &frame.data.as_chunks::<4>().0[row + frame.width as usize / 14];
    pixel[..3].iter().all(|channel| channel.abs_diff(191) < 30)
}

/// Receives the pattern, allowing for a sweeping line and a blurry start.
async fn see_test_pattern(feed: &VideoFeed) {
    timeout(PATIENCE, async {
        while !shows_test_pattern(&next_frame(feed).await) {}
    })
    .await
    .expect("the test pattern arrives");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_be_visible_to_others() {
    let ayu = Guest::join("test-camera", "Ayu", None).await;
    let mut budi = Guest::join("test-camera", "Budi", None).await;
    ayu.turn_camera_on();
    see_test_pattern(&budi.others_camera().await).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_be_visible_when_on_from_the_start() {
    let mut budi = Guest::join("test-camera-start", "Budi", None).await;
    let camera = Some(CameraSource::TestPattern);
    let _ayu = Guest::join_with("test-camera-start", "Ayu", None, camera).await;
    see_test_pattern(&budi.others_camera().await).await;
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_camera_should_be_visible_with_the_passphrase() {
    let ayu = Guest::join("test-encrypted", "Ayu", Some("rahasia")).await;
    let mut budi = Guest::join("test-encrypted", "Budi", Some("rahasia")).await;
    ayu.turn_camera_on();
    see_test_pattern(&budi.others_camera().await).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn encrypted_camera_should_be_hidden_without_the_passphrase() {
    let ayu = Guest::join("test-eavesdropper", "Ayu", Some("rahasia")).await;
    let mut eve = Guest::join("test-eavesdropper", "Eve", Some("salah")).await;
    ayu.turn_camera_on();
    let feed = eve.others_camera().await;
    let seen = timeout(Duration::from_secs(5), async {
        while !shows_test_pattern(&next_frame(&feed).await) {}
    });
    assert!(seen.await.is_err(), "Eve can see the picture");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn camera_should_disappear_when_turned_off() {
    let ayu = Guest::join("test-camera-off", "Ayu", None).await;
    let mut budi = Guest::join("test-camera-off", "Budi", None).await;
    ayu.turn_camera_on();
    budi.others_camera().await;
    ayu.meeting.send(Command::SetCamera(None));
    budi.snapshot(|snapshot| {
        let is_off = snapshot.participants.iter().all(|p| p.camera.is_none());
        (is_off && snapshot.participants.len() == 2).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn background_should_change_while_the_camera_is_on() {
    let ayu = Guest::join("test-background", "Ayu", None).await;
    let mut budi = Guest::join("test-background", "Budi", None).await;
    ayu.turn_camera_on();
    let feed = budi.others_camera().await;
    see_test_pattern(&feed).await;
    // The road in this picture is far darker than the test pattern's first bar.
    ayu.meeting.send(Command::SetBackground(Background::Nature));
    timeout(PATIENCE, async {
        loop {
            let frame = next_frame(&feed).await;
            let row = (frame.height as usize - 8) * frame.width as usize;
            let pixel = frame.data.as_chunks::<4>().0[row + frame.width as usize / 2];
            if pixel[..3].iter().all(|channel| *channel < 80) {
                break;
            }
        }
    })
    .await
    .expect("the background changes");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn chat_should_reach_others() {
    let ayu = Guest::join("test-chat", "Ayu", None).await;
    let mut budi = Guest::join("test-chat", "Budi", None).await;
    ayu.meeting.send(Command::SendChat("Halo é 👋".to_owned()));
    let entry = budi
        .event(|event| match event {
            MeetingEvent::Chat(entry) => Some(entry),
            _ => None,
        })
        .await;
    assert_eq!(
        (entry.sender.as_str(), entry.text.as_str(), entry.is_local),
        ("Ayu", "Halo é 👋", false)
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn leave_should_end_the_meeting_without_an_error() {
    let mut ayu = Guest::join("test-leave", "Ayu", None).await;
    ayu.meeting.send(Command::Leave);
    let error = ayu
        .event(|event| match event {
            MeetingEvent::Ended { error } => Some(error),
            _ => None,
        })
        .await;
    assert_eq!(error, None);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn dropping_the_meeting_should_remove_the_participant() {
    let ayu = Guest::join("test-drop", "Ayu", None).await;
    let mut budi = Guest::join("test-drop", "Budi", None).await;
    budi.snapshot(|snapshot| (snapshot.participants.len() == 2).then_some(()))
        .await;
    drop(ayu);
    budi.snapshot(|snapshot| (snapshot.participants.len() == 1).then_some(()))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a LiveKit dev server"]
async fn join_should_report_an_invalid_token() {
    let request = JoinRequest {
        server_url: URL.to_owned(),
        token: "not-a-token".to_owned(),
        passphrase: None,
        microphone: false,
        camera: None,
    };
    let (_meeting, mut events) = Meeting::join(&Handle::current(), request);
    let error = timeout(PATIENCE, async {
        loop {
            if let MeetingEvent::Ended { error } = events.recv().await.unwrap() {
                return error;
            }
        }
    });
    assert!(error.await.expect("in time").is_some());
}
