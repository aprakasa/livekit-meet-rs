use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use livekit_api::access_token::{AccessToken, VideoGrants};
use serde::Deserialize;

use meet_core::{ConnectionDetails, RegionError, random_string, region_url};

use crate::config::Config;
use crate::error::ApiError;

/// Only has to outlive the connect; LiveKit refreshes it while connected.
const TOKEN_TTL: Duration = Duration::from_mins(5);
const MAX_NAME_CHARS: usize = 128;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Params {
    room_name: Option<String>,
    participant_name: Option<String>,
    #[serde(default)]
    metadata: String,
    region: Option<String>,
}

/// `GET /api/connection-details`.
///
/// CAUTION: like the web app, this lets anyone who can reach the server join
/// any room. Authenticate the caller here before exposing it.
pub async fn connection_details(
    State(config): State<Arc<Config>>,
    Query(params): Query<Params>,
) -> Result<Json<ConnectionDetails>, ApiError> {
    let room_name = name(params.room_name, "Missing or invalid roomName")?;
    let participant_name = name(
        params.participant_name,
        "Missing or invalid participantName",
    )?;
    let server_url =
        region_url(&config.livekit_url, params.region.as_deref()).map_err(|err| match err {
            RegionError::Region => ApiError::new(StatusCode::BAD_REQUEST, "Invalid region"),
            RegionError::Url(err) => ApiError::internal("LIVEKIT_URL is invalid", err),
        })?;

    // Identities must be unique in a room: joining with one in use evicts its holder.
    let identity = format!("{participant_name}__{}", random_string(8));
    let participant_token = AccessToken::with_api_key(&config.api_key, &config.api_secret)
        .with_identity(&identity)
        .with_name(&participant_name)
        .with_metadata(&params.metadata)
        .with_ttl(TOKEN_TTL)
        .with_grants(VideoGrants {
            room: room_name.clone(),
            room_join: true,
            can_publish: Some(true),
            can_publish_data: Some(true),
            can_subscribe: Some(true),
            ..Default::default()
        })
        .to_jwt()
        .map_err(|err| ApiError::internal("Could not create a token", err))?;

    Ok(Json(ConnectionDetails {
        server_url,
        room_name,
        participant_name,
        participant_token,
    }))
}

fn name(value: Option<String>, message: &'static str) -> Result<String, ApiError> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && value.chars().count() <= MAX_NAME_CHARS)
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, message))
}
