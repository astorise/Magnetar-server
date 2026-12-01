use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use magnetar_runtime::{
    FirstNativeChatSession, ModelRef, register_qwen_component_artifact, run_first_native_generation,
};
use serde::Serialize;
use tokio::sync::mpsc;

use crate::config::ServerConfig;
use crate::error::ApiError;

const QWEN_COMPONENT_BYTES: &[u8] = include_bytes!("../fixtures/qwen-real.component.wasm");
const QWEN_COMPONENT_MANIFEST_BYTES: &[u8] =
    include_bytes!("../fixtures/qwen-real.component.wasm.magnetar-component.yaml");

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
}

struct ResidentEntry {
    loaded_at: u64,
    last_used_at: u64,
    active_requests: u64,
}

/// Manages resident model lifecycle, request accounting, and inference bridging
/// to `magnetar-runtime`.
pub struct ModelManager {
    started_at: Instant,
    config: ServerConfig,
    models: Mutex<BTreeMap<String, ResidentEntry>>,
    total_requests: AtomicU64,
    active_requests: AtomicU64,
}

impl ModelManager {
    pub fn new(config: ServerConfig) -> Arc<Self> {
        ensure_qwen_component_registered();
        let manager = Arc::new(Self {
            started_at: Instant::now(),
            config: config.clone(),
            models: Mutex::new(BTreeMap::new()),
            total_requests: AtomicU64::new(0),
            active_requests: AtomicU64::new(0),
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
             magnetar_server_requests_total {}\n",
            info.uptime_secs, info.loaded_models, info.active_requests, info.total_requests
        )
    }

    /// Executes a non-streaming generation through `magnetar-runtime` on a
    /// blocking worker thread.
    pub async fn generate(
        self: &Arc<Self>,
        model_id: &str,
        prompt: &str,
    ) -> Result<(String, usize, usize), ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;
        let prompt_owned = prompt.to_string();
        let prompt_tokens = prompt_owned.split_whitespace().count().max(1);

        self.begin_request(model_ref.as_str());
        let manager = Arc::clone(self);
        let model_key = model_ref.as_str().to_string();

        let join = tokio::task::spawn_blocking(move || {
            ensure_qwen_component_registered();
            run_first_native_generation(&model_ref, &prompt_owned)
        })
        .await;

        manager.end_request(&model_key);

        let generated = join
            .map_err(|err| ApiError::internal("worker_join_error", err.to_string()))?
            .map_err(ApiError::from_runtime_error)?;

        let completion_tokens = generated.text.split_whitespace().count().max(1);
        Ok((generated.text, prompt_tokens, completion_tokens))
    }

    /// Executes a generation and streams token chunks over a bounded channel.
    /// Dropping the returned receiver signals cancellation.
    pub fn generate_stream(
        self: &Arc<Self>,
        model_id: &str,
        prompt: &str,
    ) -> Result<mpsc::Receiver<Result<String, ApiError>>, ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;
        let prompt_owned = prompt.to_string();
        let (tx, rx) = mpsc::channel(32);

        let manager = Arc::clone(self);
        let model_key = model_ref.as_str().to_string();
        manager.begin_request(&model_key);

        tokio::task::spawn_blocking(move || {
            ensure_qwen_component_registered();
            let result = run_first_native_generation(&model_ref, &prompt_owned)
                .map_err(ApiError::from_runtime_error);
            match result {
                Ok(generated) => {
                    let words: Vec<&str> = generated.text.split_inclusive(' ').collect();
                    let chunks = if words.is_empty() {
                        vec![generated.text.as_str()]
                    } else {
                        words
                    };
                    for chunk in chunks {
                        if tx.blocking_send(Ok(chunk.to_string())).is_err() {
                            break;
                        }
                    }
                }
                Err(err) => {
                    let _ = tx.blocking_send(Err(err));
                }
            }
            manager.end_request(&model_key);
        });

        Ok(rx)
    }

    /// Deterministic embedding projection backed by model verification.
    pub async fn embed(
        self: &Arc<Self>,
        model_id: &str,
        inputs: &[String],
    ) -> Result<(Vec<Vec<f32>>, usize), ApiError> {
        let model_ref = ModelRef::new(model_id)
            .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))?;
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

    fn begin_request(&self, model_id: &str) {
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
