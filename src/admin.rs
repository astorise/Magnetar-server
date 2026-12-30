use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::model_manager::{ModelManager, ResidentModelInfo, SystemInfo};

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Deserialize)]
pub struct ModelActionRequest {
    pub model: String,
}

#[derive(Debug, Serialize)]
pub struct ModelsStatusResponse {
    pub models: Vec<ResidentModelInfo>,
}

pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

pub async fn metrics(State(manager): State<Arc<ModelManager>>) -> impl IntoResponse {
    (
        [(CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        manager.metrics_text(),
    )
}

pub async fn system_info(State(manager): State<Arc<ModelManager>>) -> Json<SystemInfo> {
    Json(manager.system_info())
}

pub async fn load_model(
    State(manager): State<Arc<ModelManager>>,
    Json(payload): Json<ModelActionRequest>,
) -> Result<Json<ResidentModelInfo>, ApiError> {
    if payload.model.trim().is_empty() {
        return Err(ApiError::bad_request(
            "missing_model",
            "field 'model' must not be empty",
        ));
    }
    // Reading a checkpoint takes seconds and would hold an async worker.
    tokio::task::spawn_blocking(move || manager.load_model(&payload.model))
        .await
        .map_err(|err| ApiError::internal("worker_join_error", err.to_string()))?
        .map(Json)
}

pub async fn unload_model(
    State(manager): State<Arc<ModelManager>>,
    Json(payload): Json<ModelActionRequest>,
) -> Result<Json<ResidentModelInfo>, ApiError> {
    if payload.model.trim().is_empty() {
        return Err(ApiError::bad_request(
            "missing_model",
            "field 'model' must not be empty",
        ));
    }
    tokio::task::spawn_blocking(move || manager.unload_model(&payload.model))
        .await
        .map_err(|err| ApiError::internal("worker_join_error", err.to_string()))?
        .map(Json)
}

pub async fn models_status(State(manager): State<Arc<ModelManager>>) -> Json<ModelsStatusResponse> {
    Json(ModelsStatusResponse {
        models: manager.list_models(),
    })
}
