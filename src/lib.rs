pub mod admin;
pub mod auth;
pub mod config;
pub mod device;
pub mod error;
pub mod kernel_tuning;
pub mod model_manager;
pub mod openai;
pub mod resident_model;

use std::sync::Arc;

use axum::Router;
use axum::http::HeaderValue;
use axum::middleware;
use axum::routing::{get, post};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;

use crate::model_manager::ModelManager;

/// Builds the complete Axum router for `magnetar-server`.
pub fn build_router(manager: Arc<ModelManager>) -> Router {
    let protected = Router::new()
        .route("/v1/models", get(openai::list_models))
        .route("/v1/models/{id}", get(openai::get_model))
        .route("/v1/chat/completions", post(openai::chat_completions))
        .route("/v1/completions", post(openai::completions))
        .route("/v1/embeddings", post(openai::embeddings))
        .route("/api/system", get(admin::system_info))
        .route("/api/models/load", post(admin::load_model))
        .route("/api/models/unload", post(admin::unload_model))
        .route("/api/models/status", get(admin::models_status))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&manager),
            auth::bearer_auth,
        ));

    let cors = match manager.config().cors_origins.as_deref() {
        Some(origins) if !origins.trim().is_empty() => {
            let parsed: Vec<HeaderValue> = origins
                .split(',')
                .filter_map(|o| HeaderValue::from_str(o.trim()).ok())
                .collect();
            CorsLayer::new()
                .allow_origin(parsed)
                .allow_methods(Any)
                .allow_headers(Any)
        }
        _ => CorsLayer::permissive(),
    };

    Router::new()
        .route("/health", get(admin::health))
        .route("/metrics", get(admin::metrics))
        .merge(protected)
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(manager)
}
