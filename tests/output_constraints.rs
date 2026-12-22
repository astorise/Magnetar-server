//! Output constraints on `/v1/chat/completions` (`qualify-magnetar-runtime-through-service`
//! task 3.2). A `regex` field or a `response_format` of type `json_schema` is
//! mapped to the Runtime's precompiled output constraint. These tests drive the
//! real router against the Qwen fixture on the Reference CPU.
//!
//! The fixture generates at most 4 new tokens per turn, so every constrained
//! case here uses a grammar that completes within that budget. A grammar that
//! does not complete is returned as the prefix the Runtime produced, unvalidated
//! (see the README, "Output constraints").

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use magnetar_server::build_router;
use magnetar_server::config::ServerConfig;
use magnetar_server::model_manager::ModelManager;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn body_json(body: Body) -> Value {
    let bytes = body.collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid JSON ({e}): {text}"))
}

async fn body_text(body: Body) -> String {
    let bytes = body.collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn chat_body(extra: Value) -> String {
    let mut body = json!({
        "model": "qwen-test",
        "messages": [{"role": "user", "content": "hello"}],
        "stream": false
    });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body.to_string()
}

async fn post_chat(app: &axum::Router, extra: Value) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(chat_body(extra)))
                .unwrap(),
        )
        .await
        .unwrap()
}

/// Concatenates `choices[0].delta.content` over every SSE `data:` event.
fn streamed_content(sse: &str) -> String {
    sse.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|data| *data != "[DONE]")
        .map(|data| {
            let chunk: Value = serde_json::from_str(data).unwrap();
            chunk["choices"][0]["delta"]["content"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

fn is_lowercase_word_of_four(text: &str) -> bool {
    text.chars().count() == 4 && text.chars().all(|c| c.is_ascii_lowercase())
}

#[tokio::test]
async fn constrained_regex_response_matches_the_pattern() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = post_chat(&app, json!({"regex": "[a-z]{4}"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res.into_body()).await;
    let content = json["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(
        is_lowercase_word_of_four(content),
        "constrained output {content:?} does not match [a-z]{{4}}"
    );

    let res = post_chat(&app, json!({"regex": "(yes|no)"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res.into_body()).await;
    let content = json["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(
        content == "yes" || content == "no",
        "constrained output {content:?} does not match (yes|no)"
    );
}

#[tokio::test]
async fn constrained_regex_streaming_response_matches_the_pattern() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = post_chat(&app, json!({"stream": true, "regex": "[a-z]{4}"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let sse = body_text(res.into_body()).await;
    assert!(sse.contains("data: [DONE]"));
    let content = streamed_content(&sse);
    assert!(
        is_lowercase_word_of_four(&content),
        "streamed constrained output {content:?} does not match [a-z]{{4}}"
    );
}

#[tokio::test]
async fn json_schema_enum_response_is_one_of_the_values() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = post_chat(
        &app,
        json!({"response_format": {"type": "json_schema", "json_schema": {"schema": {"enum": [1, 2]}}}}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res.into_body()).await;
    let content = json["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(
        content == "1" || content == "2",
        "json_schema output {content:?} is not one of the enum values"
    );
}

#[tokio::test]
async fn unsupported_regex_returns_400_not_500_or_unconstrained_output() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    // `.` is outside the supported regex subset.
    let res = post_chat(&app, json!({"regex": "a.c"})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err = body_json(res.into_body()).await;
    assert_eq!(err["error"]["type"], "invalid_request_error");
    assert_eq!(err["error"]["code"], "unsupported_output_constraint");

    // The same rejection holds for a streaming request: a JSON error, not SSE.
    let res = post_chat(&app, json!({"stream": true, "regex": "a.c"})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err = body_json(res.into_body()).await;
    assert_eq!(err["error"]["code"], "unsupported_output_constraint");
}

#[tokio::test]
async fn malformed_and_unsupported_schema_constraints_return_400() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let res = post_chat(&app, json!({"regex": "(ab"})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err = body_json(res.into_body()).await;
    assert_eq!(err["error"]["code"], "invalid_output_constraint");

    let res = post_chat(
        &app,
        json!({"response_format": {"type": "json_schema", "json_schema": {"schema": {"type": "string", "pattern": "^a"}}}}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err = body_json(res.into_body()).await;
    assert_eq!(err["error"]["code"], "unsupported_output_constraint");

    let res = post_chat(&app, json!({"response_format": {"type": "json_object"}})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err = body_json(res.into_body()).await;
    assert_eq!(err["error"]["code"], "unsupported_response_format");

    let res = post_chat(
        &app,
        json!({"regex": "[a-z]{4}", "response_format": {"type": "json_schema", "json_schema": {"schema": {"enum": [1]}}}}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let err = body_json(res.into_body()).await;
    assert_eq!(err["error"]["code"], "conflicting_output_constraints");
}

#[tokio::test]
async fn unconstrained_requests_are_unchanged_by_text_format() {
    let app = build_router(ModelManager::new(ServerConfig::default()));

    let plain = post_chat(&app, json!({})).await;
    assert_eq!(plain.status(), StatusCode::OK);
    let plain = body_json(plain.into_body()).await;

    let text_format = post_chat(&app, json!({"response_format": {"type": "text"}})).await;
    assert_eq!(text_format.status(), StatusCode::OK);
    let text_format = body_json(text_format.into_body()).await;

    // Greedy decoding is deterministic, so an explicit text format must give
    // the same completion as an absent one.
    assert_eq!(
        plain["choices"][0]["message"]["content"],
        text_format["choices"][0]["message"]["content"]
    );
}
