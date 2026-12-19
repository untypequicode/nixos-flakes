//! Erreurs de l'API : `{"error": "…", "piste": "…" | null}` avec un code HTTP.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

/// Erreur renvoyée par un point d'entrée de l'API.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub error: String,
    pub piste: Option<String>,
}

impl ApiError {
    pub fn new(status: StatusCode, error: impl Into<String>, piste: Option<&str>) -> Self {
        ApiError {
            status,
            error: error.into(),
            piste: piste.map(str::to_string),
        }
    }

    pub fn bad_request(error: impl Into<String>, piste: Option<&str>) -> Self {
        ApiError::new(StatusCode::BAD_REQUEST, error, piste)
    }

    pub fn not_found(error: impl Into<String>) -> Self {
        ApiError::new(StatusCode::NOT_FOUND, error, None)
    }

    pub fn conflict(error: impl Into<String>, piste: Option<&str>) -> Self {
        ApiError::new(StatusCode::CONFLICT, error, piste)
    }

    pub fn internal(error: impl Into<String>) -> Self {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error, None)
    }
}

impl From<nixos_flakes_core::Error> for ApiError {
    fn from(e: nixos_flakes_core::Error) -> Self {
        use nixos_flakes_core::Error as E;
        match &e {
            E::RepoBusy => ApiError::conflict(
                e.to_string(),
                Some("attendez la fin de l'opération en cours, puis relancez."),
            ),
            E::Config(_) | E::Git(_) | E::Lock(_) => ApiError::bad_request(e.to_string(), None),
            _ => ApiError::internal(e.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": self.error, "piste": self.piste })),
        )
            .into_response()
    }
}
