use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use livekit_api::access_token::TokenVerifier;
use livekit_api::services::egress::{
    EgressClient, EgressListFilter, EgressListOptions, EgressOutput, RoomCompositeOptions,
};
use livekit_protocol::{EgressInfo, EncodedFileOutput, S3Upload, encoded_file_output};
use url::Url;

use crate::config::Config;
use crate::error::ApiError;

/// `POST /api/record/start`. The room is the one the caller's token is for.
pub async fn start(
    State(config): State<Arc<Config>>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (storage, room) = authorize(&config, &headers)?;
    let client = egress_client(&config)?;
    if !active_egresses(&client, &room).await?.is_empty() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Meeting is already being recorded",
        ));
    }

    let output = EncodedFileOutput {
        filepath: "{time}-{room_name}.mp4".to_owned(),
        output: Some(encoded_file_output::Output::S3(storage.clone())),
        ..Default::default()
    };
    let options = RoomCompositeOptions {
        layout: "speaker".to_owned(),
        ..Default::default()
    };
    client
        .start_room_composite_egress(&room, vec![EgressOutput::File(output)], options)
        .await
        .map_err(|err| ApiError::internal("Could not start the recording", err))?;
    Ok(StatusCode::OK)
}

/// `POST /api/record/stop`.
pub async fn stop(
    State(config): State<Arc<Config>>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (_, room) = authorize(&config, &headers)?;
    let client = egress_client(&config)?;
    let active = active_egresses(&client, &room).await?;
    if active.is_empty() {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "No active recording found",
        ));
    }
    for egress in active {
        client
            .stop_egress(&egress.egress_id)
            .await
            .map_err(|err| ApiError::internal("Could not stop the recording", err))?;
    }
    Ok(StatusCode::OK)
}

/// Unlike the web app, which lets anyone who knows a room name record it, the
/// caller must present a valid join token for the room.
fn authorize<'a>(
    config: &'a Config,
    headers: &HeaderMap,
) -> Result<(&'a S3Upload, String), ApiError> {
    let unauthorized = || ApiError::new(StatusCode::UNAUTHORIZED, "A valid room token is required");
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(unauthorized)?;
    let claims = TokenVerifier::with_api_key(&config.api_key, &config.api_secret)
        .verify(token)
        .map_err(|_| unauthorized())?;
    if !claims.video.room_join || claims.video.room.is_empty() {
        return Err(unauthorized());
    }

    let storage = config.recording.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            "Recording is not configured on this server",
        )
    })?;
    Ok((storage, claims.video.room))
}

fn egress_client(config: &Config) -> Result<EgressClient, ApiError> {
    let invalid = |err: &dyn std::fmt::Display| ApiError::internal("LIVEKIT_URL is invalid", err);
    let url = Url::parse(&config.livekit_url).map_err(|err| invalid(&err))?;
    let scheme = match url.scheme() {
        "ws" | "http" => "http",
        _ => "https",
    };
    let host = url.host_str().ok_or_else(|| invalid(&"no host"))?;
    let port = url
        .port()
        .map_or_else(String::new, |port| format!(":{port}"));
    Ok(EgressClient::with_api_key(
        &format!("{scheme}://{host}{port}"),
        &config.api_key,
        &config.api_secret,
    ))
}

async fn active_egresses(client: &EgressClient, room: &str) -> Result<Vec<EgressInfo>, ApiError> {
    client
        .list_egress(EgressListOptions {
            filter: EgressListFilter::Room(room.to_owned()),
            active: true,
            ..Default::default()
        })
        .await
        .map_err(|err| ApiError::internal("Could not look up recordings", err))
}
