//! Rust counterpart of LiveKit Meet's `/api` routes.

pub mod config;
mod connection;
mod error;
mod recording;

use axum::Router;
use axum::routing::{get, post};
use config::Config;
use std::sync::Arc;

pub fn router(config: Config) -> Router {
    Router::new()
        .route(
            "/api/connection-details",
            get(connection::connection_details),
        )
        .route("/api/record/start", post(recording::start))
        .route("/api/record/stop", post(recording::stop))
        .with_state(Arc::new(config))
}
