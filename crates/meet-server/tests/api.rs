#![allow(clippy::unwrap_used)]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use livekit_api::access_token::{AccessToken, TokenVerifier, VideoGrants};
use meet_core::ConnectionDetails;
use meet_server::config::Config;
use tower::ServiceExt;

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

async fn record(token: Option<&str>) -> StatusCode {
    let mut request = Request::post("/api/record/start");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    send(request.body(Body::empty()).unwrap()).await.0
}

#[tokio::test]
async fn mints_a_token_for_the_requested_room_only() {
    let (status, body) =
        get("/api/connection-details?roomName=abcd-1234&participantName=Ayu%20P").await;
    assert_eq!(status, StatusCode::OK);

    let details: ConnectionDetails = serde_json::from_slice(&body).unwrap();
    assert_eq!(details.server_url, "wss://demo.livekit.cloud/");
    let claims = TokenVerifier::with_api_key(KEY, SECRET)
        .verify(&details.participant_token)
        .unwrap();
    assert!(claims.sub.starts_with("Ayu P__"));
    assert_eq!(claims.name, "Ayu P");
    assert_eq!(claims.video.room, "abcd-1234");
    assert!(claims.video.room_join);
    assert!(!claims.video.room_admin && !claims.video.room_record && !claims.video.room_create);
}

#[tokio::test]
async fn pins_the_region() {
    let (_, body) = get("/api/connection-details?roomName=r&participantName=p&region=eu").await;
    let details: ConnectionDetails = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        details.server_url,
        "wss://demo.eu.production.livekit.cloud/"
    );
}

#[tokio::test]
async fn rejects_bad_input() {
    let long = "x".repeat(129);
    for query in [
        "participantName=p",
        "roomName=r",
        "roomName=%20&participantName=p",
        &format!("roomName=r&participantName={long}"),
        "roomName=r&participantName=p&region=evil.com/x",
    ] {
        let (status, _) = get(&format!("/api/connection-details?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
}

#[tokio::test]
async fn recording_needs_a_token_signed_by_us() {
    let token = |secret: &str| {
        AccessToken::with_api_key(KEY, secret)
            .with_identity("someone")
            .with_grants(VideoGrants {
                room: "r".into(),
                room_join: true,
                ..Default::default()
            })
            .to_jwt()
            .unwrap()
    };
    assert_eq!(record(None).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        record(Some(&token("another-secret-that-is-long-enough"))).await,
        StatusCode::UNAUTHORIZED
    );
    // Authorized, but this server has no storage configured.
    assert_eq!(
        record(Some(&token(SECRET))).await,
        StatusCode::NOT_IMPLEMENTED
    );
}
