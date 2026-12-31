//! Rust counterpart of LiveKit Meet's `/api` routes.

#![deny(missing_docs)]

pub mod config;
mod connection;
mod error;
mod recording;

use std::sync::Arc;

use axum::Router;
use axum::routing::{get, post};

use crate::config::Config;

/// All routes, answering on behalf of the LiveKit project in `config`.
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
