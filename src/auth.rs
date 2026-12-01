use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;
use crate::model_manager::ModelManager;

/// Optional bearer-token authentication middleware.
/// Enforced on `/v1/*` and `/api/*` whenever `MAGNETAR_API_KEY` is configured.
pub async fn bearer_auth(
    State(manager): State<Arc<ModelManager>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(expected) = manager.config().api_key.as_deref() else {
        return next.run(request).await;
    };

    let provided = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));

    match provided {
        Some(token) if token == expected => next.run(request).await,
        _ => ApiError::unauthorized("missing or invalid bearer API key").into_response(),
    }
}
