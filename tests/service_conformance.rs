//! Service-level conformance for the Magnetar Runtime behind the HTTP boundary
//! (Magnetar A05: `connect-production-cli-and-service`, tasks 2.2 and 2.3).
//!
//! These tests drive the real router against the real first-native Qwen
//! fixture on the Reference CPU. They do not claim real-checkpoint or GPU
//! coverage: that stays with the CI GPU job and the qualification campaigns.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use magnetar_server::build_router;
use magnetar_server::config::ServerConfig;
use magnetar_server::model_manager::ModelManager;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn json_body(body: Body) -> Value {
    let bytes = body.collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid JSON ({e}): {text}"))
}

fn chat(model: &str, prompt: &str) -> Request<Body> {
    Request::post("/v1/chat/completions")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "model": model,
                "messages": [{"role": "user", "content": prompt}],
                "stream": false
            })
            .to_string(),
        ))
        .unwrap()
}

/// A05 positive case: N concurrent requests on one resident model each get a
/// complete, distinct completion, and the request accounting returns to zero.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_requests_each_complete_and_accounting_settles() {
    const N: usize = 4;
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let mut handles = Vec::new();
    for i in 0..N {
        let app = app.clone();
        handles.push(tokio::spawn(async move {
            let res = app
                .oneshot(chat("qwen-test", &format!("hello {i}")))
                .await
                .unwrap();
            let status = res.status();
            (status, json_body(res.into_body()).await)
        }));
    }

    let mut ids = Vec::new();
    for handle in handles {
        let (status, body) = handle.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["object"], "chat.completion");
        assert!(
            !body["choices"][0]["message"]["content"]
                .as_str()
                .unwrap()
                .is_empty()
        );
        ids.push(body["id"].as_str().unwrap().to_string());
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), N, "each request must have its own completion id");

    let res = app
        .oneshot(Request::get("/api/system").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let system = json_body(res.into_body()).await;
    assert_eq!(system["active_requests"], 0, "in-flight count must settle");
    assert!(system["total_requests"].as_u64().unwrap() >= N as u64);
}

/// A05 failure case: a model reference that is a filesystem path or URL is
/// rejected at the boundary and never loaded, so it cannot reach the Runtime.
#[tokio::test]
async fn unauthorized_model_references_are_rejected_and_not_loaded() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    for model in [
        "/etc/passwd",
        "../../etc/passwd",
        "file:///etc/passwd",
        "https://example.com/model.gguf",
        "C:\\Windows\\system32",
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::post("/api/models/load")
                    .header("content-type", "application/json")
                    .body(Body::from(json!({ "model": model }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            res.status().is_client_error(),
            "{model}: expected a 4xx, got {}",
            res.status()
        );
        let body = json_body(res.into_body()).await;
        assert!(body["error"]["message"].is_string(), "{model}: {body}");

        let res = app.clone().oneshot(chat(model, "hi")).await.unwrap();
        assert!(
            res.status().is_client_error(),
            "{model}: chat expected a 4xx, got {}",
            res.status()
        );
    }

    let res = app
        .oneshot(
            Request::get("/api/models/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = json_body(res.into_body()).await;
    let rendered = status.to_string();
    for needle in ["passwd", "example.com", "Windows"] {
        assert!(!rendered.contains(needle), "{needle} leaked: {rendered}");
    }
}
