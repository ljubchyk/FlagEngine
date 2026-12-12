use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get
};
use serde::Serialize;
use std::{sync::Arc, time::Duration};
use tower_http::timeout::TimeoutLayer;

use crate::{
    admin, app_error::AppError, service::FlagService,
};

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match &self {
            AppError::InvalidKey(_) => StatusCode::BAD_REQUEST,
            AppError::Archived => StatusCode::CONFLICT,
            AppError::DuplicateKey(_) => StatusCode::CONFLICT,
            AppError::FlagNotFound(_) => StatusCode::NOT_FOUND,
            AppError::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::Pool(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::Join(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::InvalidRules(_) => StatusCode::BAD_REQUEST,
        };

        // Internal errors are writing in stderr.
        let message = if status == StatusCode::INTERNAL_SERVER_ERROR {
            eprintln!("[http] internal error: {self}");
            status
                .canonical_reason()
                .unwrap_or("internal server error")
                .to_owned()
        } else {
            self.to_string()
        };

        (status, Json(ErrorBody { error: message })).into_response()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub service: Arc<FlagService>
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(admin::router())
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(10),
        ))
        .with_state(state)
}

pub async fn health() -> &'static str {
    "ok"
}