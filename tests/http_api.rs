use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use magnetar_server::build_router;
use magnetar_server::config::ServerConfig;
use magnetar_server::model_manager::ModelManager;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn body_to_string(body: Body) -> String {
    let bytes = body.collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn body_to_json(body: Body) -> Value {
    let text = body_to_string(body).await;
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid JSON ({e}): {text}"))
}

#[tokio::test]
async fn health_and_system_endpoints_succeed() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = app
        .clone()
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_to_json(res.into_body()).await;
    assert_eq!(json["status"], "ok");

    let res = app
        .clone()
        .oneshot(Request::get("/api/system").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let sys = body_to_json(res.into_body()).await;
    let providers = sys["providers"].as_array().unwrap();
    let ids: Vec<_> = providers.iter().map(|provider| &provider["id"]).collect();
    assert_eq!(ids, ["native-cpu", "reference-cpu"]);

    let res = app
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let metrics = body_to_string(res.into_body()).await;
    assert!(metrics.contains("magnetar_server_uptime_seconds"));
}

#[tokio::test]
async fn model_lifecycle_load_status_and_unload() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = app
        .clone()
        .oneshot(
            Request::post("/api/models/load")
                .header("content-type", "application/json")
                .body(Body::from(json!({"model": "qwen-test"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let loaded = body_to_json(res.into_body()).await;
    assert_eq!(loaded["id"], "qwen-test");
    assert_eq!(loaded["loaded"], true);

    let res = app
        .clone()
        .oneshot(Request::get("/v1/models").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_to_json(res.into_body()).await;
    assert_eq!(list["object"], "list");
    assert!(
        list["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "qwen-test")
    );

    let res = app
        .clone()
        .oneshot(
            Request::post("/api/models/unload")
                .header("content-type", "application/json")
                .body(Body::from(json!({"model": "qwen-test"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let unloaded = body_to_json(res.into_body()).await;
    assert_eq!(unloaded["loaded"], false);
}

#[tokio::test]
async fn chat_completions_non_streaming_and_streaming_sse() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let payload = json!({
        "model": "qwen-test",
        "messages": [{"role": "user", "content": "hello"}],
        "stream": false
    });
    let res = app
        .clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_to_json(res.into_body()).await;
    assert_eq!(json["object"], "chat.completion");
    assert!(
        !json["choices"][0]["message"]["content"]
            .as_str()
            .unwrap()
            .is_empty()
    );

    let stream_payload = json!({
        "model": "qwen-test",
        "messages": [{"role": "user", "content": "hello"}],
        "stream": true
    });
    let res = app
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(stream_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_to_string(res.into_body()).await;
    assert!(body.contains("chat.completion.chunk"));
    assert!(body.contains("data: [DONE]"));
}

#[tokio::test]
async fn completions_and_embeddings_succeed() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = app
        .clone()
        .oneshot(
            Request::post("/v1/completions")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"model": "qwen-test", "prompt": "hello"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cmpl = body_to_json(res.into_body()).await;
    assert_eq!(cmpl["object"], "text_completion");

    let res = app
        .oneshot(
            Request::post("/v1/embeddings")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"model": "qwen-test", "input": ["hello", "world"]}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let emb = body_to_json(res.into_body()).await;
    assert_eq!(emb["data"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn auth_and_error_envelopes_are_enforced() {
    let config = ServerConfig {
        api_key: Some("secret-test-key".to_string()),
        ..ServerConfig::default()
    };
    let app = build_router(ModelManager::new(config));

    // /health remains accessible without auth
    let res = app
        .clone()
        .oneshot(Request::get("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // /v1/models without bearer token -> 401
    let res = app
        .clone()
        .oneshot(Request::get("/v1/models").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let err = body_to_json(res.into_body()).await;
    assert_eq!(err["error"]["type"], "authentication_error");

    // Unknown model with valid bearer token -> 404
    let res = app
        .oneshot(
            Request::get("/v1/models/does-not-exist")
                .header("authorization", "Bearer secret-test-key")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let err = body_to_json(res.into_body()).await;
    assert_eq!(err["error"]["code"], "model_not_found");
}
