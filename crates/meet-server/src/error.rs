use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// A plain-text error response. Internal causes are logged, not returned.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: &'static str,
}

impl ApiError {
    pub fn new(status: StatusCode, message: &'static str) -> Self {
        Self { status, message }
    }

    pub fn internal(message: &'static str, cause: impl std::fmt::Display) -> Self {
        log::error!("{message}: {cause}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, self.message).into_response()
    }
}
