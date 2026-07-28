use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::ring::NavError;

/// Error type for HTTP handlers. Nav errors get specific, deliberate status
/// codes (see `ring.rs` for the rationale); anything else is an unexpected
/// internal failure.
pub enum AppError {
    Nav(NavError),
    Internal(anyhow::Error),
}

impl From<NavError> for AppError {
    fn from(err: NavError) -> Self {
        AppError::Nav(err)
    }
}

impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        AppError::Internal(err)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            // Unknown `?site=` is rejected rather than redirected anywhere,
            // so this endpoint can't be used as an open-redirect gadget for
            // arbitrary URLs.
            AppError::Nav(NavError::SiteNotFound) => (
                StatusCode::BAD_REQUEST,
                "unknown site — it isn't a member of this ring",
            )
                .into_response(),
            // Every member is currently unreachable — legitimate, if rare,
            // operational state; degrade gracefully instead of erroring hard.
            AppError::Nav(NavError::RingEmpty) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "all ring members are currently reporting as unreachable — try again shortly",
            )
                .into_response(),
            AppError::Internal(err) => {
                tracing::error!(error = %err, "internal error handling request");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error").into_response()
            }
        }
    }
}
