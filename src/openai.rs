use std::convert::Infallible;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderName, HeaderValue};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use magnetar_runtime::ChatMessage;
use magnetar_runtime::output_constraints::OutputConstraint;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ApiError;
use crate::model_manager::{ModelManager, TurnPrompt, TurnRequest};
use crate::resident_model::{Finished, StreamItem, StreamReceiver, model_failed};

/// Response header naming the session of a request, as `/api/system` does.
const SESSION_ID_HEADER: HeaderName = HeaderName::from_static("x-magnetar-session-id");

fn with_session_id(session_id: &str, response: impl IntoResponse) -> Result<Response, ApiError> {
    let session_id = HeaderValue::from_str(session_id).map_err(|_| {
        ApiError::internal(
            "invalid_session_id",
            "runtime session id is not a valid header value",
        )
    })?;
    Ok(([(SESSION_ID_HEADER, session_id)], response).into_response())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// --- /v1/models ---

#[derive(Debug, Serialize)]
pub struct OpenAiModelObject {
    pub id: String,
    pub object: &'static str,
    pub created: u64,
    pub owned_by: &'static str,
}

#[derive(Debug, Serialize)]
pub struct OpenAiModelList {
    pub object: &'static str,
    pub data: Vec<OpenAiModelObject>,
}

pub async fn list_models(State(manager): State<Arc<ModelManager>>) -> Json<OpenAiModelList> {
    let data = manager
        .list_models()
        .into_iter()
        .map(|m| OpenAiModelObject {
            id: m.id,
            object: "model",
            created: m.loaded_at.unwrap_or(0),
            owned_by: "magnetar",
        })
        .collect();
    Json(OpenAiModelList {
        object: "list",
        data,
    })
}

pub async fn get_model(
    State(manager): State<Arc<ModelManager>>,
    Path(model_id): Path<String>,
) -> Result<Json<OpenAiModelObject>, ApiError> {
    let model = manager.get_model(&model_id).ok_or_else(|| {
        ApiError::not_found("model_not_found", format!("model '{model_id}' not found"))
    })?;
    Ok(Json(OpenAiModelObject {
        id: model.id,
        object: "model",
        created: model.loaded_at.unwrap_or(0),
        owned_by: "magnetar",
    }))
}

// --- /v1/chat/completions ---

#[derive(Debug, Deserialize, Serialize)]
pub struct ChatMessagePayload {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessagePayload>,
    #[serde(default)]
    pub stream: bool,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub top_p: Option<f32>,
    #[serde(default)]
    pub max_tokens: Option<usize>,
    #[serde(default)]
    pub stop: Option<StopSequences>,
    #[serde(default)]
    pub seed: Option<u64>,
    /// OpenAI `response_format`: `{"type":"text"}` (default) or
    /// `{"type":"json_schema","json_schema":{"schema":{...}}}`.
    #[serde(default)]
    pub response_format: Option<ResponseFormat>,
    /// Server extension: a regex (supported subset) the whole output must
    /// match. Mutually exclusive with a `json_schema` response format.
    #[serde(default)]
    pub regex: Option<String>,
}

/// OpenAI `stop`: one sequence or several.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum StopSequences {
    One(String),
    Several(Vec<String>),
}

impl StopSequences {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::One(stop) => vec![stop],
            Self::Several(stops) => stops,
        }
    }
}

fn check_limits(max_tokens: Option<usize>, stop: &[String]) -> Result<(), ApiError> {
    if max_tokens == Some(0) {
        return Err(ApiError::bad_request(
            "invalid_max_tokens",
            "field 'max_tokens' must be at least 1",
        ));
    }
    if stop.iter().any(String::is_empty) {
        return Err(ApiError::bad_request(
            "empty_stop",
            "field 'stop' must not hold an empty sequence",
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct ResponseFormat {
    #[serde(rename = "type")]
    pub format_type: String,
    #[serde(default)]
    pub json_schema: Option<JsonSchemaFormat>,
}

#[derive(Debug, Deserialize)]
pub struct JsonSchemaFormat {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub schema: Option<serde_json::Value>,
    #[serde(default)]
    pub strict: Option<bool>,
}

/// The output constraint a chat request asks for, if any. `text` and an absent
/// `response_format` with no `regex` are unconstrained. Any other format, or a
/// malformed field, is a 400 before generation starts.
fn requested_output_constraint(
    req: &ChatCompletionRequest,
) -> Result<Option<OutputConstraint>, ApiError> {
    let from_format = match &req.response_format {
        None => None,
        Some(format) => match format.format_type.as_str() {
            "text" => None,
            "json_schema" => {
                let schema = format
                    .json_schema
                    .as_ref()
                    .and_then(|spec| spec.schema.as_ref())
                    .ok_or_else(|| {
                        ApiError::bad_request(
                            "missing_json_schema",
                            "response_format of type 'json_schema' requires json_schema.schema",
                        )
                    })?;
                Some(OutputConstraint::json_schema(schema.to_string()))
            }
            other => {
                return Err(ApiError::bad_request(
                    "unsupported_response_format",
                    format!(
                        "response_format type '{other}' is not supported; use 'text' or 'json_schema'"
                    ),
                ));
            }
        },
    };
    let from_regex = match req.regex.as_deref() {
        None => None,
        Some("") => {
            return Err(ApiError::bad_request(
                "empty_regex",
                "field 'regex' must not be empty",
            ));
        }
        Some(pattern) => Some(OutputConstraint::regex(pattern)),
    };
    match (from_format, from_regex) {
        (Some(_), Some(_)) => Err(ApiError::bad_request(
            "conflicting_output_constraints",
            "set either 'response_format' (json_schema) or 'regex', not both",
        )),
        (format, regex) => Ok(format.or(regex)),
    }
}

#[derive(Debug, Serialize)]
pub struct UsageStats {
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
    pub total_tokens: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion_tokens_details: Option<CompletionTokensDetails>,
}

/// The tokens guessed, under OpenAI's names. Here the rejected ones are not
/// counted in `completion_tokens`.
#[derive(Debug, Serialize)]
pub struct CompletionTokensDetails {
    pub accepted_prediction_tokens: u64,
    pub rejected_prediction_tokens: u64,
}

impl From<&Finished> for UsageStats {
    fn from(finished: &Finished) -> Self {
        Self {
            prompt_tokens: finished.prompt_tokens,
            completion_tokens: finished.completion_tokens,
            total_tokens: finished.prompt_tokens + finished.completion_tokens,
            completion_tokens_details: finished.drafts.map(|drafts| CompletionTokensDetails {
                accepted_prediction_tokens: drafts.accepted,
                rejected_prediction_tokens: drafts.rejected,
            }),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ChatCompletionChoice {
    pub index: usize,
    pub message: ChatMessagePayload,
    pub finish_reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ChatCompletionResponse {
    pub id: String,
    pub object: &'static str,
    pub created: u64,
    pub model: String,
    pub choices: Vec<ChatCompletionChoice>,
    pub usage: UsageStats,
}

#[derive(Debug, Serialize)]
struct ChatDelta {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
}

#[derive(Debug, Serialize)]
struct ChatChunkChoice {
    index: usize,
    delta: ChatDelta,
    finish_reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct ChatCompletionChunk {
    id: String,
    object: &'static str,
    created: u64,
    model: String,
    choices: Vec<ChatChunkChoice>,
}

pub async fn chat_completions(
    State(manager): State<Arc<ModelManager>>,
    Json(req): Json<ChatCompletionRequest>,
) -> Result<Response, ApiError> {
    if req.messages.is_empty() {
        return Err(ApiError::bad_request(
            "empty_messages",
            "field 'messages' must contain at least one message",
        ));
    }
    let constraint = requested_output_constraint(&req)?;
    let stop = req.stop.map(StopSequences::into_vec).unwrap_or_default();
    check_limits(req.max_tokens, &stop)?;
    let turn = TurnRequest {
        prompt: TurnPrompt::Chat(
            req.messages
                .into_iter()
                .map(|message| ChatMessage::new(message.role, message.content))
                .collect(),
        ),
        max_tokens: req.max_tokens,
        temperature: req.temperature,
        top_p: req.top_p,
        seed: req.seed,
        stop,
        constraint,
    };
    let completion_id = format!("chatcmpl-{}", Uuid::new_v4().simple());
    let created = now_unix();

    if req.stream {
        let stream = manager.generate_stream(&req.model, turn).await?;
        let session_id = stream.session_id.clone();
        let mut rx = stream.rx;
        let model = req.model.clone();
        let sse_stream = async_stream(
            completion_id,
            created,
            model,
            stream.decision,
            move |tx| async move {
                let mut first = true;
                let finish_reason = loop {
                    let Some(event) = next_event(&mut rx, &tx).await else {
                        return;
                    };
                    match event {
                        Ok(StreamItem::Finished(finished)) => break finished.reason,
                        Ok(StreamItem::Text(token)) => {
                            let chunk = ChatCompletionChunk {
                                id: tx.id.clone(),
                                object: "chat.completion.chunk",
                                created: tx.created,
                                model: tx.model.clone(),
                                choices: vec![ChatChunkChoice {
                                    index: 0,
                                    delta: ChatDelta {
                                        role: if first { Some("assistant") } else { None },
                                        content: Some(token),
                                    },
                                    finish_reason: None,
                                }],
                            };
                            first = false;
                            if let Ok(json) = serde_json::to_string(&chunk)
                                && tx
                                    .events
                                    .send(Ok(Event::default().data(json)))
                                    .await
                                    .is_err()
                            {
                                return;
                            }
                        }
                        Err(err) => {
                            let err_json = serde_json::json!({
                                "error": {
                                    "message": err.message,
                                    "type": err.error_type,
                                    "code": err.code,
                                }
                            });
                            let _ = tx
                                .events
                                .send(Ok(Event::default().data(err_json.to_string())))
                                .await;
                            let _ = tx.events.send(Ok(Event::default().data("[DONE]"))).await;
                            return;
                        }
                    }
                };
                let final_chunk = ChatCompletionChunk {
                    id: tx.id.clone(),
                    object: "chat.completion.chunk",
                    created: tx.created,
                    model: tx.model.clone(),
                    choices: vec![ChatChunkChoice {
                        index: 0,
                        delta: ChatDelta {
                            role: None,
                            content: None,
                        },
                        finish_reason: Some(finish_reason),
                    }],
                };
                if let Ok(json) = serde_json::to_string(&final_chunk)
                    && tx
                        .events
                        .send(Ok(Event::default().data(json)))
                        .await
                        .is_err()
                {
                    return;
                }
                let _ = tx.events.send(Ok(Event::default().data("[DONE]"))).await;
            },
        );

        let response = Sse::new(sse_stream).keep_alive(KeepAlive::default());
        with_session_id(&session_id, response)
    } else {
        let completion = manager.generate(&req.model, turn).await?;
        let response = ChatCompletionResponse {
            id: completion_id,
            object: "chat.completion",
            created,
            model: req.model,
            choices: vec![ChatCompletionChoice {
                index: 0,
                message: ChatMessagePayload {
                    role: "assistant".to_string(),
                    content: completion.text,
                },
                finish_reason: completion.finished.reason,
            }],
            usage: UsageStats::from(&completion.finished),
        };
        with_session_id(&completion.session_id, Json(response))
    }
}

// --- /v1/completions ---

#[derive(Debug, Deserialize)]
pub struct CompletionRequest {
    pub model: String,
    pub prompt: String,
    #[serde(default)]
    pub stream: bool,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub top_p: Option<f32>,
    #[serde(default)]
    pub max_tokens: Option<usize>,
    #[serde(default)]
    pub stop: Option<StopSequences>,
    #[serde(default)]
    pub seed: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct CompletionChoice {
    pub text: String,
    pub index: usize,
    pub finish_reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct CompletionResponse {
    pub id: String,
    pub object: &'static str,
    pub created: u64,
    pub model: String,
    pub choices: Vec<CompletionChoice>,
    pub usage: UsageStats,
}

pub async fn completions(
    State(manager): State<Arc<ModelManager>>,
    Json(req): Json<CompletionRequest>,
) -> Result<Response, ApiError> {
    let completion_id = format!("cmpl-{}", Uuid::new_v4().simple());
    let created = now_unix();
    let stop = req.stop.map(StopSequences::into_vec).unwrap_or_default();
    check_limits(req.max_tokens, &stop)?;
    let turn = TurnRequest {
        prompt: TurnPrompt::Text(req.prompt),
        max_tokens: req.max_tokens,
        temperature: req.temperature,
        top_p: req.top_p,
        seed: req.seed,
        stop,
        constraint: None,
    };

    if req.stream {
        let stream = manager.generate_stream(&req.model, turn).await?;
        let session_id = stream.session_id.clone();
        let mut rx = stream.rx;
        let model = req.model.clone();
        let sse_stream = async_stream(
            completion_id,
            created,
            model,
            stream.decision,
            move |tx| async move {
                loop {
                    let Some(event) = next_event(&mut rx, &tx).await else {
                        return;
                    };
                    match event {
                        Ok(item) => {
                            let (text, finish_reason) = match item {
                                StreamItem::Text(text) => (text, None),
                                StreamItem::Finished(finished) => {
                                    (String::new(), Some(finished.reason))
                                }
                            };
                            let chunk = serde_json::json!({
                                "id": tx.id,
                                "object": "text_completion",
                                "created": tx.created,
                                "model": tx.model,
                                "choices": [{
                                    "text": text,
                                    "index": 0,
                                    "finish_reason": finish_reason
                                }]
                            });
                            if tx
                                .events
                                .send(Ok(Event::default().data(chunk.to_string())))
                                .await
                                .is_err()
                            {
                                return;
                            }
                            if finish_reason.is_some() {
                                break;
                            }
                        }
                        Err(err) => {
                            let err_json = serde_json::json!({
                                "error": {
                                    "message": err.message,
                                    "type": err.error_type,
                                    "code": err.code,
                                }
                            });
                            let _ = tx
                                .events
                                .send(Ok(Event::default().data(err_json.to_string())))
                                .await;
                            break;
                        }
                    }
                }
                let _ = tx.events.send(Ok(Event::default().data("[DONE]"))).await;
            },
        );

        let response = Sse::new(sse_stream).keep_alive(KeepAlive::default());
        with_session_id(&session_id, response)
    } else {
        let completion = manager.generate(&req.model, turn).await?;
        let response = CompletionResponse {
            id: completion_id,
            object: "text_completion",
            created,
            model: req.model,
            choices: vec![CompletionChoice {
                text: completion.text,
                index: 0,
                finish_reason: completion.finished.reason,
            }],
            usage: UsageStats::from(&completion.finished),
        };
        with_session_id(&completion.session_id, Json(response))
    }
}

// --- /v1/embeddings ---

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum EmbeddingInput {
    Single(String),
    Batch(Vec<String>),
}

#[derive(Debug, Deserialize)]
pub struct EmbeddingRequest {
    pub model: String,
    pub input: EmbeddingInput,
}

#[derive(Debug, Serialize)]
pub struct EmbeddingData {
    pub object: &'static str,
    pub embedding: Vec<f32>,
    pub index: usize,
}

#[derive(Debug, Serialize)]
pub struct EmbeddingUsage {
    pub prompt_tokens: usize,
    pub total_tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct EmbeddingResponse {
    pub object: &'static str,
    pub data: Vec<EmbeddingData>,
    pub model: String,
    pub usage: EmbeddingUsage,
}

pub async fn embeddings(
    State(manager): State<Arc<ModelManager>>,
    Json(req): Json<EmbeddingRequest>,
) -> Result<Json<EmbeddingResponse>, ApiError> {
    let inputs = match req.input {
        EmbeddingInput::Single(s) => vec![s],
        EmbeddingInput::Batch(v) => v,
    };
    if inputs.is_empty() {
        return Err(ApiError::bad_request(
            "empty_input",
            "field 'input' must not be empty",
        ));
    }

    let (vectors, prompt_tokens) = manager.embed(&req.model, &inputs).await?;
    let data = vectors
        .into_iter()
        .enumerate()
        .map(|(index, embedding)| EmbeddingData {
            object: "embedding",
            embedding,
            index,
        })
        .collect();

    Ok(Json(EmbeddingResponse {
        object: "list",
        data,
        model: req.model,
        usage: EmbeddingUsage {
            prompt_tokens,
            total_tokens: prompt_tokens,
        },
    }))
}

struct StreamContext {
    id: String,
    created: u64,
    model: String,
    events: tokio::sync::mpsc::Sender<Result<Event, Infallible>>,
}

/// The next event of a generation, or `None` once the client left: returning
/// then drops the receiver, which stops the generation.
async fn next_event(
    rx: &mut StreamReceiver,
    tx: &StreamContext,
) -> Option<Result<StreamItem, ApiError>> {
    tokio::select! {
        event = rx.recv() => Some(event.unwrap_or_else(|| Err(model_failed()))),
        () = tx.events.closed() => None,
    }
}

fn async_stream<F, Fut>(
    id: String,
    created: u64,
    model: String,
    decision: tokio::sync::oneshot::Sender<()>,
    producer: F,
) -> impl futures_util::Stream<Item = Result<Event, Infallible>>
where
    F: FnOnce(StreamContext) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    // Capacity 1: the producer stays at most one event ahead of the HTTP
    // consumer, so a dropped connection is detected on the next send.
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let ctx = StreamContext {
        id,
        created,
        model,
        events: tx,
    };
    tokio::spawn(producer(ctx));
    // Completion is confirmed by the consumer, not the producer: the
    // decision is sent only once the HTTP body has polled the event channel
    // to its end, meaning every event (including [DONE]) was delivered.
    // Dropping the body with undelivered events drops the sender instead,
    // which signals client disconnect to the runtime bridge.
    stream::unfold((rx, Some(decision)), |(mut rx, mut decision)| async move {
        match rx.recv().await {
            Some(item) => Some((item, (rx, decision))),
            None => {
                if let Some(tx) = decision.take() {
                    let _ = tx.send(());
                }
                None
            }
        }
    })
}
