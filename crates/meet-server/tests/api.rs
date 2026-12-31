#![expect(clippy::unwrap_used, reason = "a failed setup should fail the test")]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use livekit_api::access_token::{AccessToken, Claims, TokenVerifier, VideoGrants};
use rstest::rstest;
use tower::ServiceExt;

use meet_core::ConnectionDetails;
use meet_server::config::Config;

const KEY: &str = "devkey";
const SECRET: &str = "a-test-secret-that-is-long-enough";

fn config() -> Config {
    Config {
        livekit_url: "wss://demo.livekit.cloud".into(),
        api_key: KEY.into(),
        api_secret: SECRET.into(),
        recording: None,
    }
}

async fn send(request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let response = meet_server::router(config())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (status, body.to_vec())
}

async fn get(uri: &str) -> (StatusCode, Vec<u8>) {
    send(Request::get(uri).body(Body::empty()).unwrap()).await
}

async fn join(query: &str) -> ConnectionDetails {
    let (status, body) = get(&format!("/api/connection-details?{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}");
    serde_json::from_slice(&body).unwrap()
}

/// The verified claims of a token for Ayu in the room `abcd-1234`.
async fn join_claims() -> Claims {
    let details = join("roomName=abcd-1234&participantName=Ayu%20P").await;
    TokenVerifier::with_api_key(KEY, SECRET)
        .verify(&details.participant_token)
        .unwrap()
}

fn room_token(secret: &str) -> String {
    AccessToken::with_api_key(KEY, secret)
        .with_identity("someone")
        .with_grants(VideoGrants {
            room: "r".into(),
            room_join: true,
            ..Default::default()
        })
        .to_jwt()
        .unwrap()
}

async fn start_recording(token: Option<&str>) -> StatusCode {
    let mut request = Request::post("/api/record/start");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    send(request.body(Body::empty()).unwrap()).await.0
}

mod connection_details {
    use super::*;

    #[tokio::test]
    async fn should_point_to_the_configured_server() {
        let details = join("roomName=r&participantName=p").await;
        assert_eq!(details.server_url, "wss://demo.livekit.cloud/");
    }

    #[tokio::test]
    async fn should_pin_the_requested_region() {
        let details = join("roomName=r&participantName=p&region=eu").await;
        assert_eq!(
            details.server_url,
            "wss://demo.eu.production.livekit.cloud/"
        );
    }

    #[tokio::test]
    async fn should_name_the_participant() {
        assert_eq!(join_claims().await.name, "Ayu P");
    }

    #[tokio::test]
    async fn should_give_every_participant_their_own_identity() {
        assert_ne!(join_claims().await.sub, join_claims().await.sub);
    }

    #[tokio::test]
    async fn should_grant_joining_the_requested_room() {
        let video = join_claims().await.video;
        assert_eq!((video.room_join, video.room.as_str()), (true, "abcd-1234"));
    }

    #[tokio::test]
    async fn should_not_grant_administration() {
        let video = join_claims().await.video;
        assert!(
            !(video.room_admin || video.room_record || video.room_create),
            "{video:?}"
        );
    }

    #[rstest]
    #[case::missing_room("participantName=p")]
    #[case::missing_name("roomName=r")]
    #[case::blank_room("roomName=%20&participantName=p")]
    #[case::long_name(&format!("roomName=r&participantName={}", "x".repeat(129)))]
    #[case::region_with_a_domain("roomName=r&participantName=p&region=evil.com/x")]
    #[tokio::test]
    async fn should_reject(#[case] query: &str) {
        let (status, _) = get(&format!("/api/connection-details?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

mod start_recording {
    use super::*;

    #[tokio::test]
    async fn should_reject_a_missing_token() {
        assert_eq!(super::start_recording(None).await, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn should_reject_a_token_signed_by_someone_else() {
        let token = room_token("another-secret-that-is-long-enough");
        assert_eq!(
            super::start_recording(Some(&token)).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn should_report_missing_storage_to_a_member() {
        let token = room_token(SECRET);
        assert_eq!(
            super::start_recording(Some(&token)).await,
            StatusCode::NOT_IMPLEMENTED
        );
    }
}
