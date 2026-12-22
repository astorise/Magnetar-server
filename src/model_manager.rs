use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use magnetar_runtime::output_constraints::{self, OutputConstraint};
use magnetar_runtime::{
    FirstNativeChatSession, GenerationParameters, ModelRef, register_qwen_component_artifact,
};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};

use crate::config::ServerConfig;
use crate::error::ApiError;

const QWEN_COMPONENT_BYTES: &[u8] = include_bytes!("../fixtures/qwen-real.component.wasm");
const QWEN_COMPONENT_MANIFEST_BYTES: &[u8] =
    include_bytes!("../fixtures/qwen-real.component.wasm.magnetar-component.yaml");

/// New-token budget per generation, matching the runtime's first-native
/// success path (`run_success_path_with_prompt`).
const MAX_NEW_TOKENS: usize = 4;

/// How many cancelled runtime session ids `/api/system` remembers.
const MAX_REMEMBERED_CANCELLATIONS: usize = 32;

fn ensure_qwen_component_registered() {
    register_qwen_component_artifact(
        QWEN_COMPONENT_BYTES.to_vec(),
        QWEN_COMPONENT_MANIFEST_BYTES.to_vec(),
    );
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Serialize)]
pub struct ResidentModelInfo {
    pub id: String,
    pub loaded: bool,
    pub loaded_at: Option<u64>,
    pub last_used_at: Option<u64>,
    pub active_requests: u64,
    pub provider: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderStatus {
    pub id: String,
    pub available: bool,
    pub device: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SystemInfo {
    pub server_version: String,
    pub os: String,
    pub arch: String,
    pub uptime_secs: u64,
    pub providers: Vec<ProviderStatus>,
    pub loaded_models: usize,
    pub active_requests: u64,
    pub total_requests: u64,
    pub cancelled_requests: u64,
    pub cancelled_session_ids: Vec<String>,
}

/// Builds the generation parameters for one turn. Without a constraint these
/// are `GenerationParameters::greedy()`, the same parameters `turn` uses, so
/// unconstrained output is unchanged. A constraint is compiled once here, under
/// its budgets, so an unsupported or invalid grammar is a 400 before any
/// session opens. The runtime binds the vocabulary when the turn starts.
pub fn chat_turn_parameters(
    constraint: Option<OutputConstraint>,
) -> Result<GenerationParameters, ApiError> {
    let mut parameters = GenerationParameters::greedy();
    if let Some(constraint) = constraint {
        output_constraints::compile(&constraint.grammar, &constraint.budgets)
            .map_err(ApiError::from_constraint_error)?;
        parameters.output_constraint = Some(constraint);
    }
    Ok(parameters)
}

struct ResidentEntry {
    loaded_at: u64,
    last_used_at: u64,
    active_requests: u64,
}

/// A streaming generation in flight: the runtime session id it executes
/// through, the token chunk receiver, and the delivery-confirmation channel.
/// The `decision` sender is held by the HTTP response stream: it is sent
/// only once the consumer has polled every event (clean completion), and
/// dropping the body early drops it, signalling client disconnect.
pub struct GenerationStream {
    pub session_id: String,
    pub rx: mpsc::Receiver<Result<String, ApiError>>,
    pub decision: oneshot::Sender<()>,
}

/// RAII guard that returns the in-flight request accounting to zero when the
/// request ends, on every exit path.
struct RequestAccounting {
    manager: Arc<ModelManager>,
    model_key: String,
}

impl Drop for RequestAccounting {
    fn drop(&mut self) {
        self.manager.end_request(&self.model_key);
    }
}

/// Manages resident model lifecycle, request accounting, and inference bridging
/// to `magnetar-runtime`.
pub struct ModelManager {
    started_at: Instant,
    config: ServerConfig,
    models: Mutex<BTreeMap<String, ResidentEntry>>,
    total_requests: AtomicU64,
    active_requests: AtomicU64,
    admission: Option<Arc<Semaphore>>,
    cancelled_requests: AtomicU64,
    cancelled_session_ids: Mutex<Vec<String>>,
}

impl ModelManager {
    pub fn new(config: ServerConfig) -> Arc<Self> {
        ensure_qwen_component_registered();
        let admission = config
            .max_concurrent_requests
            .map(|max| Arc::new(Semaphore::new(max)));
        let manager = Arc::new(Self {
            started_at: Instant::now(),
            config: config.clone(),
            models: Mutex::new(BTreeMap::new()),
            total_requests: AtomicU64::new(0),
            active_requests: AtomicU64::new(0),
            admission,
            cancelled_requests: AtomicU64::new(0),
            cancelled_session_ids: Mutex::new(Vec::new()),
        });
        if let Some(default_model) = config.default_model {
            let _ = manager.load_model(&default_model);
        }
        manager
    }

    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    pub fn load_model(&self, model_id: &str) -> Result<ResidentModelInfo, ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;

        // Validate that the runtime can open a resident session for this model.
        ensure_qwen_component_registered();
        let _session =
            FirstNativeChatSession::open(&model_ref).map_err(ApiError::from_runtime_error)?;

        let now = unix_timestamp_secs();
        let mut guard = self
            .models
            .lock()
            .map_err(|_| ApiError::internal("lock_poisoned", "model registry lock poisoned"))?;
        let entry = guard
            .entry(model_ref.as_str().to_string())
            .or_insert(ResidentEntry {
                loaded_at: now,
                last_used_at: now,
                active_requests: 0,
            });
        entry.last_used_at = now;

        Ok(ResidentModelInfo {
            id: model_ref.as_str().to_string(),
            loaded: true,
            loaded_at: Some(entry.loaded_at),
            last_used_at: Some(entry.last_used_at),
            active_requests: entry.active_requests,
            provider: "reference-cpu".to_string(),
        })
    }

    pub fn unload_model(&self, model_id: &str) -> Result<ResidentModelInfo, ApiError> {
        let mut guard = self
            .models
            .lock()
            .map_err(|_| ApiError::internal("lock_poisoned", "model registry lock poisoned"))?;
        match guard.get(model_id) {
            None => Err(ApiError::not_found(
                "model_not_loaded",
                format!("model '{model_id}' is not currently loaded"),
            )),
            Some(entry) if entry.active_requests > 0 => Err(ApiError::conflict(
                "model_busy",
                format!(
                    "model '{model_id}' has {} active in-flight request(s)",
                    entry.active_requests
                ),
            )),
            Some(_) => {
                guard.remove(model_id);
                Ok(ResidentModelInfo {
                    id: model_id.to_string(),
                    loaded: false,
                    loaded_at: None,
                    last_used_at: None,
                    active_requests: 0,
                    provider: "reference-cpu".to_string(),
                })
            }
        }
    }

    pub fn list_models(&self) -> Vec<ResidentModelInfo> {
        let guard = self.models.lock().ok();
        let mut result = Vec::new();
        let mut has_qwen_test = false;

        if let Some(map) = guard {
            for (id, entry) in map.iter() {
                if id == "qwen-test" {
                    has_qwen_test = true;
                }
                result.push(ResidentModelInfo {
                    id: id.clone(),
                    loaded: true,
                    loaded_at: Some(entry.loaded_at),
                    last_used_at: Some(entry.last_used_at),
                    active_requests: entry.active_requests,
                    provider: "reference-cpu".to_string(),
                });
            }
        }

        if !has_qwen_test {
            result.push(ResidentModelInfo {
                id: "qwen-test".to_string(),
                loaded: false,
                loaded_at: None,
                last_used_at: None,
                active_requests: 0,
                provider: "reference-cpu".to_string(),
            });
        }

        result
    }

    pub fn get_model(&self, model_id: &str) -> Option<ResidentModelInfo> {
        self.list_models().into_iter().find(|m| m.id == model_id)
    }

    pub fn system_info(&self) -> SystemInfo {
        let loaded_models = self.models.lock().map(|m| m.len()).unwrap_or(0);
        let cancelled_session_ids = self
            .cancelled_session_ids
            .lock()
            .map(|ids| ids.clone())
            .unwrap_or_default();
        SystemInfo {
            server_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            uptime_secs: self.started_at.elapsed().as_secs(),
            providers: vec![ProviderStatus {
                id: "reference-cpu".to_string(),
                available: true,
                device: format!("cpu ({})", std::env::consts::ARCH),
            }],
            loaded_models,
            active_requests: self.active_requests.load(Ordering::Relaxed),
            total_requests: self.total_requests.load(Ordering::Relaxed),
            cancelled_requests: self.cancelled_requests.load(Ordering::Relaxed),
            cancelled_session_ids,
        }
    }

    pub fn metrics_text(&self) -> String {
        let info = self.system_info();
        format!(
            "# HELP magnetar_server_uptime_seconds Server uptime in seconds\n\
             # TYPE magnetar_server_uptime_seconds gauge\n\
             magnetar_server_uptime_seconds {}\n\
             # HELP magnetar_server_loaded_models Number of resident loaded models\n\
             # TYPE magnetar_server_loaded_models gauge\n\
             magnetar_server_loaded_models {}\n\
             # HELP magnetar_server_active_requests Currently active inference requests\n\
             # TYPE magnetar_server_active_requests gauge\n\
             magnetar_server_active_requests {}\n\
             # HELP magnetar_server_requests_total Total inference requests handled\n\
             # TYPE magnetar_server_requests_total counter\n\
             magnetar_server_requests_total {}\n\
             # HELP magnetar_server_cancelled_requests_total Runtime sessions cancelled after client disconnect\n\
             # TYPE magnetar_server_cancelled_requests_total counter\n\
             magnetar_server_cancelled_requests_total {}\n",
            info.uptime_secs,
            info.loaded_models,
            info.active_requests,
            info.total_requests,
            info.cancelled_requests
        )
    }

    /// Acquires one admission permit when a concurrency bound is configured.
    /// Returns a 429 OpenAI error envelope when the bound is reached.
    fn try_acquire_admission(self: &Arc<Self>) -> Result<Option<OwnedSemaphorePermit>, ApiError> {
        match &self.admission {
            None => Ok(None),
            Some(semaphore) => semaphore
                .clone()
                .try_acquire_owned()
                .map(Some)
                .map_err(|_| {
                    ApiError::too_many_requests(
                        "admission_limit_exceeded",
                        format!(
                            "server admission limit of {} concurrent inference request(s) reached",
                            self.config.max_concurrent_requests.unwrap_or(0)
                        ),
                    )
                }),
        }
    }

    /// Records a runtime session cancelled after its HTTP client disconnected.
    fn record_cancellation(&self, session_id: &str) {
        self.cancelled_requests.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.cancelled_session_ids.lock() {
            guard.push(session_id.to_string());
            if guard.len() > MAX_REMEMBERED_CANCELLATIONS {
                let excess = guard.len() - MAX_REMEMBERED_CANCELLATIONS;
                guard.drain(0..excess);
            }
        }
    }

    /// Executes a non-streaming generation through `magnetar-runtime` on a
    /// blocking worker thread, inside its own persistent runtime session.
    /// `constraint` (when `Some`) makes every emitted token follow the grammar;
    /// an unsupported or invalid constraint fails with 400 before admission.
    pub async fn generate(
        self: &Arc<Self>,
        model_id: &str,
        prompt: &str,
        constraint: Option<OutputConstraint>,
    ) -> Result<(String, usize, usize), ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;
        let parameters = chat_turn_parameters(constraint)?;
        let permit = self.try_acquire_admission()?;
        let accounting = self.begin_request(model_ref.as_str());
        let prompt_owned = prompt.to_string();
        let prompt_tokens = prompt_owned.split_whitespace().count().max(1);
        let model_key = model_ref.as_str().to_string();

        let join = tokio::task::spawn_blocking(move || {
            // Held inside the worker so a dropped handler future cannot
            // release admission or accounting while runtime work continues.
            let _permit = permit;
            let _accounting = accounting;
            ensure_qwen_component_registered();
            let mut session = FirstNativeChatSession::open(&model_ref)
                .map_err(ApiError::from_runtime_error)?;
            let session_id = session.session_id().as_str().to_string();
            tracing::info!(%session_id, model = %model_key, "runtime session opened for generation");
            match session.turn_with_parameters(&prompt_owned, MAX_NEW_TOKENS, parameters) {
                Ok(generated) => {
                    if let Err(err) = session.close() {
                        tracing::warn!(%session_id, error = ?err, "failed to close runtime session");
                    }
                    Ok(generated.text)
                }
                Err(err) => {
                    let _ = session.cancel();
                    let _ = session.close();
                    Err(ApiError::from_runtime_error(err))
                }
            }
        })
        .await;

        let text =
            join.map_err(|err| ApiError::internal("worker_join_error", err.to_string()))??;

        let completion_tokens = text.split_whitespace().count().max(1);
        Ok((text, prompt_tokens, completion_tokens))
    }

    /// Executes a generation and streams token chunks over a bounded channel,
    /// inside its own persistent runtime session. The returned
    /// [`GenerationStream`] carries the runtime session id; its `decision`
    /// sender is confirmed by the HTTP consumer once every event has been
    /// polled, and dropping the response body early drops it, which cancels
    /// the runtime session.
    pub async fn generate_stream(
        self: &Arc<Self>,
        model_id: &str,
        prompt: &str,
        constraint: Option<OutputConstraint>,
    ) -> Result<GenerationStream, ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;
        let parameters = chat_turn_parameters(constraint)?;
        let permit = self.try_acquire_admission()?;
        let accounting = self.begin_request(model_ref.as_str());
        let prompt_owned = prompt.to_string();
        let model_key = model_ref.as_str().to_string();
        let (tx, rx) = mpsc::channel(32);
        let (session_id_tx, session_id_rx) = oneshot::channel::<Result<String, ApiError>>();
        let (decision_tx, decision_rx) = oneshot::channel::<()>();

        let manager = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let _accounting = accounting;
            ensure_qwen_component_registered();
            let mut session = match FirstNativeChatSession::open(&model_ref) {
                Ok(session) => session,
                Err(err) => {
                    let _ = session_id_tx.send(Err(ApiError::from_runtime_error(err)));
                    return;
                }
            };
            let session_id = session.session_id().as_str().to_string();
            tracing::info!(%session_id, model = %model_key, "runtime session opened for streaming generation");
            if session_id_tx.send(Ok(session_id.clone())).is_err() {
                // The HTTP handler is gone before headers were sent.
                let _ = session.cancel();
                let _ = session.close();
                manager.record_cancellation(&session_id);
                return;
            }
            match session.turn_with_parameters(&prompt_owned, MAX_NEW_TOKENS, parameters) {
                Ok(generated) => {
                    let words: Vec<&str> = generated.text.split_inclusive(' ').collect();
                    let chunks: Vec<&str> = if words.is_empty() {
                        vec![generated.text.as_str()]
                    } else {
                        words
                    };
                    for chunk in chunks {
                        if tx.blocking_send(Ok(chunk.to_string())).is_err() {
                            break;
                        }
                    }
                    drop(tx);
                    // Wait for the HTTP side to confirm delivery or vanish.
                    match decision_rx.blocking_recv() {
                        Ok(()) => {
                            if let Err(err) = session.close() {
                                tracing::warn!(%session_id, error = ?err, "failed to close runtime session");
                            }
                            tracing::info!(%session_id, "runtime session closed after completed stream");
                        }
                        Err(_) => {
                            // The producer dropped without confirming: the
                            // client disconnected mid-stream.
                            match session.cancel() {
                                Ok(()) => {
                                    let _ = session.close();
                                    manager.record_cancellation(&session_id);
                                    tracing::warn!(%session_id, "runtime session cancelled after client disconnect");
                                }
                                Err(err) => {
                                    let _ = session.close();
                                    tracing::warn!(%session_id, error = ?err, "runtime session cancel failed after client disconnect");
                                }
                            }
                        }
                    }
                }
                Err(err) => {
                    let _ = tx.blocking_send(Err(ApiError::from_runtime_error(err)));
                    drop(tx);
                    let _ = session.cancel();
                    let _ = session.close();
                }
            }
        });

        let session_id = session_id_rx.await.map_err(|_| {
            ApiError::internal(
                "session_open_cancelled",
                "runtime session open did not report back",
            )
        })??;

        Ok(GenerationStream {
            session_id,
            rx,
            decision: decision_tx,
        })
    }

    /// Deterministic embedding projection backed by model verification.
    pub async fn embed(
        self: &Arc<Self>,
        model_id: &str,
        inputs: &[String],
    ) -> Result<(Vec<Vec<f32>>, usize), ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;
        let _permit = self.try_acquire_admission()?;
        let _ = self.load_model(model_ref.as_str())?;

        let mut embeddings = Vec::with_capacity(inputs.len());
        let mut total_tokens = 0usize;
        const DIMS: usize = 64;

        for input in inputs {
            total_tokens += input.split_whitespace().count().max(1);
            let mut vec = vec![0.0f32; DIMS];
            for (idx, byte) in input.bytes().enumerate() {
                vec[idx % DIMS] += (f32::from(byte) - 64.0) / 128.0;
            }
            let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
            if norm > 0.0 {
                for v in &mut vec {
                    *v /= norm;
                }
            }
            embeddings.push(vec);
        }

        Ok((embeddings, total_tokens))
    }

    fn begin_request(self: &Arc<Self>, model_id: &str) -> RequestAccounting {
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        self.active_requests.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.models.lock() {
            let now = unix_timestamp_secs();
            let entry = guard.entry(model_id.to_string()).or_insert(ResidentEntry {
                loaded_at: now,
                last_used_at: now,
                active_requests: 0,
            });
            entry.last_used_at = now;
            entry.active_requests += 1;
        }
        RequestAccounting {
            manager: Arc::clone(self),
            model_key: model_id.to_string(),
        }
    }

    fn end_request(&self, model_id: &str) {
        self.active_requests.fetch_sub(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.models.lock()
            && let Some(entry) = guard.get_mut(model_id)
        {
            entry.active_requests = entry.active_requests.saturating_sub(1);
            entry.last_used_at = unix_timestamp_secs();
        }
    }
}
