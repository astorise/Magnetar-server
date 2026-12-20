//! Service-level conformance for the Magnetar Runtime behind the HTTP boundary
//! (Magnetar A05: `connect-production-cli-and-service`, tasks 2.2 and 2.3, and
//! `qualify-magnetar-runtime-through-service` tasks 2.3-2.5).
//!
//! These tests drive the real router against the real first-native Qwen
//! fixture on the Reference CPU. They do not claim real-checkpoint or GPU
//! coverage: that stays with the CI GPU job and the qualification campaigns.

use std::time::Duration;

use axum::Router;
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

fn streaming_chat(model: &str, prompt: &str) -> Request<Body> {
    Request::post("/v1/chat/completions")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "model": model,
                "messages": [{"role": "user", "content": prompt}],
                "stream": true
            })
            .to_string(),
        ))
        .unwrap()
}

fn session_id_of(response: &axum::response::Response) -> String {
    response
        .headers()
        .get("x-magnetar-session-id")
        .expect("streaming responses carry the runtime session id header")
        .to_str()
        .unwrap()
        .to_string()
}

/// Polls `/api/system` until `predicate` holds, returning the last snapshot.
async fn wait_for_system(app: &Router, predicate: impl Fn(&Value) -> bool, what: &str) -> Value {
    for _ in 0..1200 {
        let res = app
            .clone()
            .oneshot(Request::get("/api/system").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let system = json_body(res.into_body()).await;
        if predicate(&system) {
            return system;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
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

/// Admission bound (qualify task 2.3): with `--max-concurrent-requests 1`, a
/// second inference request while a stream is in flight is rejected with 429
/// and an OpenAI error envelope; dropping the stream releases the permit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn admission_limit_returns_429_and_releases_permit() {
    let config = ServerConfig {
        max_concurrent_requests: Some(1),
        ..ServerConfig::default()
    };
    let app = build_router(ModelManager::new(config));

    // First request: a stream whose body is never consumed stays in flight
    // and holds the only admission permit.
    let res = app
        .clone()
        .oneshot(streaming_chat("qwen-test", "hello"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let in_flight_body = res.into_body();

    // Second request must be refused at the boundary with a 429 envelope.
    let res = app.clone().oneshot(chat("qwen-test", "hi")).await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let err = json_body(res.into_body()).await;
    assert_eq!(err["error"]["type"], "rate_limit_error");
    assert_eq!(err["error"]["code"], "admission_limit_exceeded");
    assert!(err["error"]["message"].is_string(), "{err}");

    // The bound covers every inference endpoint, embeddings included.
    let res = app
        .clone()
        .oneshot(
            Request::post("/v1/embeddings")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"model": "qwen-test", "input": "hello"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let err = json_body(res.into_body()).await;
    assert_eq!(err["error"]["code"], "admission_limit_exceeded");

    // Dropping the in-flight stream cancels it and releases the permit.
    drop(in_flight_body);
    wait_for_system(
        &app,
        |system| system["active_requests"] == 0 && system["cancelled_requests"] == 1,
        "the dropped stream to be cancelled and accounted",
    )
    .await;

    // The permit is available again.
    let res = app.oneshot(chat("qwen-test", "hi again")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

/// A dropped non-streaming handler future must not release its admission
/// permit or accounting while the blocking worker still runs runtime work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropped_handler_future_keeps_permit_until_worker_ends() {
    let config = ServerConfig {
        max_concurrent_requests: Some(1),
        ..ServerConfig::default()
    };
    let app = build_router(ModelManager::new(config));

    // Fire a non-streaming request as a task, wait until it is admitted and
    // in flight, then abort it: the handler future is dropped mid-await
    // while the blocking worker keeps running.
    let task = tokio::spawn({
        let app = app.clone();
        async move { app.oneshot(chat("qwen-test", "hello")).await.unwrap() }
    });
    wait_for_system(
        &app,
        |system| system["active_requests"] == 1,
        "the request to be in flight",
    )
    .await;
    task.abort();
    let _ = task.await;

    // The worker still holds the only permit: a second request is refused.
    let res = app.clone().oneshot(chat("qwen-test", "hi")).await.unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);

    // Once the worker actually ends, accounting settles and the permit returns.
    wait_for_system(
        &app,
        |system| system["active_requests"] == 0,
        "the aborted request's worker to finish",
    )
    .await;
    let res = app.oneshot(chat("qwen-test", "hi again")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

/// Cancellation attribution (qualify task 2.4): dropping an SSE stream
/// mid-generation cancels the very runtime session the stream executed
/// through, and the in-flight accounting returns to zero.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropping_sse_stream_cancels_its_runtime_session() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = app
        .clone()
        .oneshot(streaming_chat("qwen-test", "hello"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let session_id = session_id_of(&res);
    let mut body = res.into_body();

    // Read SSE frames until the first data event (keep-alive comments can
    // arrive first on a loaded machine), then disconnect mid-stream.
    let mut saw_data = false;
    for _ in 0..32 {
        let Some(frame) = body.frame().await else {
            break;
        };
        let Ok(frame) = frame else {
            break;
        };
        let Ok(data) = frame.into_data() else {
            continue;
        };
        if data.windows(5).any(|window| window == b"data:") {
            saw_data = true;
            break;
        }
    }
    assert!(
        saw_data,
        "expected at least one SSE data frame before disconnect"
    );
    drop(body);

    let system = wait_for_system(
        &app,
        |system| system["active_requests"] == 0 && system["cancelled_requests"] == 1,
        "the disconnect to cancel the runtime session",
    )
    .await;
    let cancelled = system["cancelled_session_ids"].as_array().unwrap();
    assert!(
        cancelled
            .iter()
            .any(|id| id.as_str() == Some(session_id.as_str())),
        "cancelled session ids {cancelled:?} must contain {session_id}"
    );
}

/// Per-session attribution (qualify task 2.5): each stream executes through
/// its own runtime session id, exposed on the response, and each
/// cancellation is attributed to that same id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_stream_has_its_own_runtime_session_id() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res_a = app
        .clone()
        .oneshot(streaming_chat("qwen-test", "hello a"))
        .await
        .unwrap();
    let res_b = app
        .clone()
        .oneshot(streaming_chat("qwen-test", "hello b"))
        .await
        .unwrap();
    assert_eq!(res_a.status(), StatusCode::OK);
    assert_eq!(res_b.status(), StatusCode::OK);
    let session_a = session_id_of(&res_a);
    let session_b = session_id_of(&res_b);
    assert!(!session_a.is_empty() && !session_b.is_empty());
    assert_ne!(session_a, session_b, "each stream needs its own session id");

    let mut body_a = res_a.into_body();
    let mut body_b = res_b.into_body();
    let _frame_a = body_a
        .frame()
        .await
        .expect("stream A produces an event")
        .expect("stream A's first frame is not an error");
    let _frame_b = body_b
        .frame()
        .await
        .expect("stream B produces an event")
        .expect("stream B's first frame is not an error");
    drop(body_a);
    drop(body_b);

    let system = wait_for_system(
        &app,
        |system| system["active_requests"] == 0 && system["cancelled_requests"] == 2,
        "both disconnects to be attributed",
    )
    .await;
    let cancelled = system["cancelled_session_ids"].as_array().unwrap();
    for session_id in [&session_a, &session_b] {
        assert!(
            cancelled
                .iter()
                .any(|id| id.as_str() == Some(session_id.as_str())),
            "cancelled session ids {cancelled:?} must contain {session_id}"
        );
    }
}

/// Completion is confirmed by the consumer, not the producer: disconnecting
/// after the final content chunk was delivered but before the terminal
/// [DONE] event was consumed still cancels the runtime session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn disconnect_before_done_is_consumed_still_cancels() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = app
        .clone()
        .oneshot(streaming_chat("qwen-test", "hello"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let session_id = session_id_of(&res);
    let mut body = res.into_body();

    // Consume frames up to and including the final chunk (finish_reason
    // "stop"), but never poll past it: [DONE] stays undelivered.
    let mut saw_final_chunk = false;
    for _ in 0..64 {
        let Some(frame) = body.frame().await else {
            break;
        };
        let Ok(frame) = frame else {
            break;
        };
        let Ok(data) = frame.into_data() else {
            continue;
        };
        let text = String::from_utf8_lossy(&data);
        if text.contains("\"finish_reason\":\"stop\"") {
            saw_final_chunk = true;
            break;
        }
        if text.contains("[DONE]") {
            break;
        }
    }
    assert!(
        saw_final_chunk,
        "expected the final chunk to be delivered before disconnect"
    );
    drop(body);

    let system = wait_for_system(
        &app,
        |system| system["active_requests"] == 0 && system["cancelled_requests"] == 1,
        "the pre-[DONE] disconnect to cancel the runtime session",
    )
    .await;
    let cancelled = system["cancelled_session_ids"].as_array().unwrap();
    assert!(
        cancelled
            .iter()
            .any(|id| id.as_str() == Some(session_id.as_str())),
        "cancelled session ids {cancelled:?} must contain {session_id}"
    );
}
