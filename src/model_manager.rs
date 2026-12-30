use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use magnetar_runtime::output_constraints::{self, OutputConstraint};
use magnetar_runtime::serving_loop::QosProfile;
use magnetar_runtime::speculative_generation::SpeculationSettings;
use magnetar_runtime::{
    ChatMessage, FirstNativeChatSession, GenerationParameters, InferenceSessionId, ModelRef,
    PromptInput, Provider, register_qwen_component_artifact,
};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use uuid::Uuid;

use crate::config::ServerConfig;
use crate::device::Device;
use crate::error::ApiError;
use crate::kernel_tuning::check_device;
use crate::resident_model::{
    CheckpointRequest, DecodePasses, Finished, ModelHandle, ResidentModel, StreamItem,
    StreamReceiver, model_failed,
};

/// The built-in test model, always available.
const FIXTURE_MODEL: &str = "qwen-test";

/// The Provider on which the Runtime runs the test model.
const REFERENCE_CPU: &str = "reference-cpu";

pub(crate) const QWEN_COMPONENT_BYTES: &[u8] =
    include_bytes!("../fixtures/qwen-real.component.wasm");
pub(crate) const QWEN_COMPONENT_MANIFEST_BYTES: &[u8] =
    include_bytes!("../fixtures/qwen-real.component.wasm.magnetar-component.yaml");

/// New-token budget per generation of the test model, matching the runtime's
/// first-native success path (`run_success_path_with_prompt`).
const MAX_NEW_TOKENS: usize = 4;

/// How many cancelled session ids, and how many generations, `/api/system`
/// remembers.
const MAX_REMEMBERED_SESSIONS: usize = 32;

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
    /// `None` for the test model and for a checkpoint that is not loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_passes: Option<DecodePasses>,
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
    /// The last generations on checkpoints, the latest one last.
    pub recent_generations: Vec<GenerationRecord>,
}

/// Which Runtime session answered a request to a checkpoint.
#[derive(Clone, Debug, Serialize)]
pub struct GenerationRecord {
    /// The id that the client was given.
    pub session_id: String,
    /// Unique in this process, whatever the model.
    pub runtime_session_id: String,
    /// Whether the generation stopped because the client had left.
    pub cancelled: bool,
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

/// The prompt of one request.
pub enum TurnPrompt {
    Text(String),
    Chat(Vec<ChatMessage>),
}

impl TurnPrompt {
    /// The prompt as one text, for the test model, which has no chat template.
    fn flattened(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Chat(messages) => messages
                .iter()
                .map(|message| format!("{}: {}\n", message.role, message.content))
                .collect(),
        }
    }
}

/// What one inference request asks for. The test model only follows the
/// prompt and the constraint: it is greedy and stops after [`MAX_NEW_TOKENS`].
pub struct TurnRequest {
    pub prompt: TurnPrompt,
    pub max_tokens: Option<usize>,
    /// Greedy when absent or zero.
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub seed: Option<u64>,
    pub stop: Vec<String>,
    pub constraint: Option<OutputConstraint>,
}

impl TurnRequest {
    /// The request for a loaded checkpoint, refused here when it is invalid so
    /// that a stream answers `400` before it starts.
    fn for_checkpoint(
        self,
        checkpoint: &ModelHandle,
        mut parameters: GenerationParameters,
        max_draft_tokens: usize,
    ) -> Result<CheckpointRequest, ApiError> {
        let prompt = match self.prompt {
            TurnPrompt::Text(text) => PromptInput::PlainText(text),
            TurnPrompt::Chat(messages) if checkpoint.has_chat_template() => {
                PromptInput::ChatMessages(messages)
            }
            TurnPrompt::Chat(_) => {
                return Err(ApiError::bad_request(
                    "missing_chat_template",
                    "this model has no chat template; use /v1/completions",
                ));
            }
        };
        parameters.top_p = self.top_p;
        if let Some(temperature) = self.temperature.filter(|value| *value != 0.0) {
            parameters.temperature = temperature;
            parameters.greedy = false;
            parameters.sampling_enabled = true;
            // Without a seed the Runtime derives one from the scores, which
            // would answer the same request the same way every time.
            parameters.seed = self.seed.or_else(|| Some(Uuid::new_v4().as_u64_pair().0));
        }
        // The Runtime refuses the two together: the state of a constraint does
        // not go back over a wrong guess.
        if max_draft_tokens > 0 && parameters.output_constraint.is_none() {
            parameters.speculation = SpeculationSettings {
                enabled: true,
                max_draft_tokens,
                ..SpeculationSettings::default()
            };
        }
        parameters
            .validate()
            .map_err(|err| ApiError::bad_request("invalid_parameters", err.to_string()))?;
        if parameters.greedy {
            // It changes nothing there, and the Runtime picks a token faster
            // without it.
            parameters.top_p = None;
        }
        Ok(CheckpointRequest {
            prompt,
            parameters,
            max_tokens: self.max_tokens,
            stop: self.stop,
        })
    }
}

/// The outcome of a non-streaming generation.
pub struct Completion {
    pub session_id: String,
    pub text: String,
    pub finished: Finished,
}

struct ResidentEntry {
    loaded_at: u64,
    last_used_at: u64,
    active_requests: u64,
    /// `None` for the test model, which the Runtime opens for each request.
    checkpoint: Option<ResidentModel>,
}

impl ResidentEntry {
    fn info(&self, id: &str, device: Device) -> ResidentModelInfo {
        ResidentModelInfo {
            loaded: true,
            loaded_at: Some(self.loaded_at),
            last_used_at: Some(self.last_used_at),
            active_requests: self.active_requests,
            decode_passes: (self.checkpoint.as_ref())
                .map(|checkpoint| checkpoint.handle().decode_passes().clone()),
            ..ResidentModelInfo::unloaded(id, device)
        }
    }
}

impl ResidentModelInfo {
    fn unloaded(id: &str, device: Device) -> Self {
        Self {
            id: id.to_string(),
            loaded: false,
            loaded_at: None,
            last_used_at: None,
            active_requests: 0,
            provider: if id == FIXTURE_MODEL {
                REFERENCE_CPU
            } else {
                device.provider_id()
            }
            .to_string(),
            decode_passes: None,
        }
    }
}

/// A streaming generation in flight: its session id, the event receiver, and
/// the delivery-confirmation channel. The id is the Runtime's for the test
/// model. A checkpoint may answer other requests first, and the Runtime opens
/// the session only then: the id is the server's, and a [`GenerationRecord`]
/// has both.
/// The `decision` sender is held by the HTTP response stream: it is sent
/// only once the consumer has polled every event (clean completion), and
/// dropping the body early drops it, signalling client disconnect.
pub struct GenerationStream {
    pub session_id: String,
    pub rx: StreamReceiver,
    pub decision: oneshot::Sender<()>,
}

/// RAII guard that returns the in-flight request accounting to zero when the
/// request ends, on every exit path.
struct RequestAccounting {
    manager: Arc<ModelManager>,
}

impl Drop for RequestAccounting {
    fn drop(&mut self) {
        self.manager.active_requests.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What a request holds until its generation ends: its admission permit, its
/// place in the accounting, and its model, which cannot be unloaded meanwhile.
/// It travels with the generation, so a client that leaves releases nothing
/// while the Runtime still works for it.
pub struct Claim {
    model_id: String,
    /// The server's name for the request's session.
    session_id: String,
    accounting: RequestAccounting,
    _permit: Option<OwnedSemaphorePermit>,
}

impl Claim {
    /// Attributes the request to the Runtime session that answered it.
    pub(crate) fn answered_in(&self, session: &InferenceSessionId, cancelled: bool) {
        let record = GenerationRecord {
            session_id: self.session_id.clone(),
            runtime_session_id: session.to_string(),
            cancelled,
        };
        tracing::info!(
            session_id = %record.session_id,
            runtime_session_id = %record.runtime_session_id,
            cancelled,
            model = %self.model_id,
            "generation ended"
        );
        remember(&self.accounting.manager.recent_generations, record);
    }

    /// The claim of a request that no [`ModelManager`] admitted.
    #[cfg(test)]
    pub(crate) fn unmanaged() -> Self {
        Self {
            model_id: FIXTURE_MODEL.to_string(),
            session_id: String::new(),
            accounting: ModelManager::new(ServerConfig::default()).begin_request(),
            _permit: None,
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut models) = self.accounting.manager.models.lock()
            && let Some(entry) = models.get_mut(&self.model_id)
        {
            entry.active_requests = entry.active_requests.saturating_sub(1);
            entry.last_used_at = unix_timestamp_secs();
        }
    }
}

/// Adds `item`, dropping the oldest one beyond [`MAX_REMEMBERED_SESSIONS`].
fn remember<T>(items: &Mutex<VecDeque<T>>, item: T) {
    let mut items = items.lock().unwrap_or_else(PoisonError::into_inner);
    if items.len() == MAX_REMEMBERED_SESSIONS {
        items.pop_front();
    }
    items.push_back(item);
}

fn remembered<T: Clone>(items: &Mutex<VecDeque<T>>) -> Vec<T> {
    let items = items.lock().unwrap_or_else(PoisonError::into_inner);
    items.iter().cloned().collect()
}

fn parse_model_ref(model_id: &str) -> Result<ModelRef, ApiError> {
    ModelRef::new(model_id)
        .map_err(|err| ApiError::bad_request("invalid_model_ref", err.to_string()))
}

/// Manages resident model lifecycle, request accounting, and inference bridging
/// to `magnetar-runtime`.
pub struct ModelManager {
    started_at: Instant,
    config: ServerConfig,
    models: Mutex<BTreeMap<String, ResidentEntry>>,
    /// Held while a model loads or unloads: two requests never load it twice,
    /// and a model asked for again while it unloads is not in memory twice.
    loading: Mutex<()>,
    total_requests: AtomicU64,
    active_requests: AtomicU64,
    admission: Option<Arc<Semaphore>>,
    cancelled_requests: AtomicU64,
    cancelled_session_ids: Mutex<VecDeque<String>>,
    recent_generations: Mutex<VecDeque<GenerationRecord>>,
    /// Test builds only: held by the next fixture worker, see [`FixtureGate`].
    #[cfg(test)]
    fixture_gate: Mutex<Option<FixtureGate>>,
}

/// Test builds only: the next fixture worker reports that it has entered,
/// then waits until the test releases it, and reports when it has ended.
#[cfg(test)]
struct FixtureGate {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
    finished: std::sync::mpsc::Sender<()>,
}

#[cfg(test)]
impl FixtureGate {
    fn hold(&self) {
        let _ = self.entered.send(());
        // A dropped release sender lets the worker go too.
        let _ = self.release.recv();
    }
}

/// Sent when the worker ends, after its [`Claim`] is released.
#[cfg(test)]
impl Drop for FixtureGate {
    fn drop(&mut self) {
        let _ = self.finished.send(());
    }
}

/// The checkpoint a reference names: a direct child of the model directory. A
/// `ModelRef` holds no separator, `..` or drive, so the result stays inside the
/// directory.
fn checkpoint_directory(config: &ServerConfig, model_ref: &ModelRef) -> Option<PathBuf> {
    if model_ref.as_str() == FIXTURE_MODEL {
        return None;
    }
    let directory = config.model_dir.as_ref()?.join(model_ref.as_str());
    directory.join("config.json").is_file().then_some(directory)
}

/// Refuses a `--kernel-tuning` that would never run: its checkpoint is not
/// there, or `provider` takes no kernel.
pub fn check_kernel_tuning(config: &ServerConfig, provider: &dyn Provider) -> Result<(), String> {
    let Some(tuning) = &config.kernel_tuning else {
        return Ok(());
    };
    check_device(provider)?;
    let model = tuning.model();
    ModelRef::new(model)
        .ok()
        .and_then(|model_ref| checkpoint_directory(config, &model_ref))
        .map(drop)
        .ok_or_else(|| format!("no checkpoint '{model}' in the model directory"))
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
            loading: Mutex::new(()),
            total_requests: AtomicU64::new(0),
            active_requests: AtomicU64::new(0),
            admission,
            cancelled_requests: AtomicU64::new(0),
            cancelled_session_ids: Mutex::default(),
            recent_generations: Mutex::default(),
            #[cfg(test)]
            fixture_gate: Mutex::default(),
        });
        if let Some(default_model) = config.default_model
            && let Err(err) = manager.load_model(&default_model)
        {
            tracing::error!(model = %default_model, error = %err.message, "default model not loaded");
        }
        manager
    }

    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// Loads a model and keeps it until it is unloaded. Blocks: a checkpoint
    /// is read from disk. A model already loaded is not read again.
    pub fn load_model(&self, model_id: &str) -> Result<ResidentModelInfo, ApiError> {
        let model_ref = parse_model_ref(model_id)?;
        self.with_loaded(&model_ref, |entry| {
            entry.last_used_at = unix_timestamp_secs();
            entry.info(model_ref.as_str(), self.config.device)
        })
    }

    /// Runs `update` on the entry of a model, loading the model first if it is
    /// not loaded.
    fn with_loaded<T>(
        &self,
        model_ref: &ModelRef,
        update: impl FnOnce(&mut ResidentEntry) -> T,
    ) -> Result<T, ApiError> {
        if let Some(entry) = self.lock_models()?.get_mut(model_ref.as_str()) {
            return Ok(update(entry));
        }
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        // Another request may have loaded it during the wait.
        if let Some(entry) = self.lock_models()?.get_mut(model_ref.as_str()) {
            return Ok(update(entry));
        }
        let checkpoint = match self.checkpoint_directory(model_ref) {
            Some(directory) => {
                let started = Instant::now();
                let device = self.config.device;
                let tuning = self.config.kernel_tuning.clone();
                let tuning = tuning.filter(|tuning| tuning.model() == model_ref.as_str());
                let checkpoint = ResidentModel::load(
                    directory,
                    move || device.provider(),
                    tuning,
                    self.config.max_active_sessions,
                )?;
                let handle = checkpoint.handle();
                let passes = handle.decode_passes();
                tracing::info!(
                    model = %model_ref,
                    seconds = started.elapsed().as_secs_f32(),
                    answers_per_pass = passes.answers,
                    alone_because = passes.alone_because,
                    "checkpoint loaded"
                );
                Some(checkpoint)
            }
            None => {
                // Validate that the runtime can open a session for this model.
                FirstNativeChatSession::open(model_ref).map_err(ApiError::from_runtime_error)?;
                None
            }
        };
        let now = unix_timestamp_secs();
        Ok(update(
            self.lock_models()?
                .entry(model_ref.as_str().to_string())
                .or_insert(ResidentEntry {
                    loaded_at: now,
                    last_used_at: now,
                    active_requests: 0,
                    checkpoint,
                }),
        ))
    }

    fn lock_models(&self) -> Result<MutexGuard<'_, BTreeMap<String, ResidentEntry>>, ApiError> {
        self.models
            .lock()
            .map_err(|_| ApiError::internal("lock_poisoned", "model registry lock poisoned"))
    }

    fn checkpoint_directory(&self, model_ref: &ModelRef) -> Option<PathBuf> {
        checkpoint_directory(&self.config, model_ref)
    }

    /// Admits a request and takes its model for it, loading the model if
    /// needed.
    async fn claim(
        self: &Arc<Self>,
        model_ref: &ModelRef,
    ) -> Result<(Claim, Option<ModelHandle>), ApiError> {
        let permit = self.try_acquire_admission()?;
        let accounting = self.begin_request();
        let model_ref = model_ref.clone();
        on_blocking_thread(move || {
            let checkpoint = accounting.manager.with_loaded(&model_ref, |entry| {
                entry.last_used_at = unix_timestamp_secs();
                entry.active_requests += 1;
                entry.checkpoint.as_ref().map(ResidentModel::handle)
            })?;
            let claim = Claim {
                model_id: model_ref.as_str().to_string(),
                session_id: Uuid::new_v4().to_string(),
                accounting,
                _permit: permit,
            };
            Ok((claim, checkpoint))
        })
        .await
    }

    pub fn unload_model(&self, model_id: &str) -> Result<ResidentModelInfo, ApiError> {
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        let removed = {
            let mut models = self.lock_models()?;
            match models.get(model_id) {
                None => {
                    return Err(ApiError::not_found(
                        "model_not_loaded",
                        format!("model '{model_id}' is not currently loaded"),
                    ));
                }
                Some(entry) if entry.active_requests > 0 => {
                    return Err(ApiError::conflict(
                        "model_busy",
                        format!(
                            "model '{model_id}' has {} active in-flight request(s)",
                            entry.active_requests
                        ),
                    ));
                }
                Some(_) => models.remove(model_id),
            }
        };
        if let Some(checkpoint) = removed.and_then(|entry| entry.checkpoint) {
            checkpoint.unload()?;
        }
        Ok(ResidentModelInfo::unloaded(model_id, self.config.device))
    }

    /// The loaded models, then those that can be loaded.
    pub fn list_models(&self) -> Vec<ResidentModelInfo> {
        let device = self.config.device;
        let mut models: Vec<_> = self
            .lock_models()
            .map(|models| {
                let info = |(id, entry): (&String, &ResidentEntry)| entry.info(id, device);
                models.iter().map(info).collect()
            })
            .unwrap_or_default();
        let on_disk = self
            .config
            .model_dir
            .iter()
            .filter_map(|directory| std::fs::read_dir(directory).ok())
            .flatten()
            .filter_map(|child| ModelRef::new(child.ok()?.file_name().into_string().ok()?).ok())
            .filter(|model_ref| self.checkpoint_directory(model_ref).is_some())
            .map(|model_ref| model_ref.as_str().to_string());
        let mut available: Vec<_> = on_disk.chain([FIXTURE_MODEL.to_string()]).collect();
        available.sort();
        for id in available {
            if !models.iter().any(|model| model.id == id) {
                models.push(ResidentModelInfo::unloaded(&id, device));
            }
        }
        models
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
            providers: [
                (self.config.device.provider_id(), self.config.device),
                (REFERENCE_CPU, Device::Cpu),
            ]
            .map(|(id, device)| ProviderStatus {
                id: id.to_string(),
                available: true,
                device: device.description(),
            })
            .into(),
            loaded_models,
            active_requests: self.active_requests.load(Ordering::Relaxed),
            total_requests: self.total_requests.load(Ordering::Relaxed),
            cancelled_requests: self.cancelled_requests.load(Ordering::Relaxed),
            cancelled_session_ids: remembered(&self.cancelled_session_ids),
            recent_generations: remembered(&self.recent_generations),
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
        remember(&self.cancelled_session_ids, session_id.to_string());
    }

    /// Executes a non-streaming generation. A constraint makes every emitted
    /// token follow its grammar; an unsupported or invalid one fails with 400
    /// before admission. When this future is dropped, a checkpoint stops
    /// generating.
    pub async fn generate(
        self: &Arc<Self>,
        model_id: &str,
        request: TurnRequest,
    ) -> Result<Completion, ApiError> {
        let model_ref = parse_model_ref(model_id)?;
        let parameters = chat_turn_parameters(request.constraint.clone())?;
        let (claim, checkpoint) = self.claim(&model_ref).await?;
        let Some(checkpoint) = checkpoint else {
            #[cfg(test)]
            let gate = self
                .fixture_gate
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            return on_blocking_thread(move || {
                #[cfg(test)]
                let _gate = gate;
                let _claim = claim;
                #[cfg(test)]
                if let Some(gate) = &_gate {
                    gate.hold();
                }
                generate_with_fixture(&model_ref, request.prompt.flattened(), parameters)
            })
            .await;
        };
        let request =
            request.for_checkpoint(&checkpoint, parameters, self.config.max_draft_tokens)?;
        let session_id = claim.session_id.clone();
        let mut events = checkpoint.submit(request, QosProfile::Batch, claim)?;
        let mut text = String::new();
        while let Some(event) = events.recv().await {
            match event? {
                StreamItem::Text(piece) => text.push_str(&piece),
                StreamItem::Finished(finished) => {
                    return Ok(Completion {
                        session_id,
                        text,
                        finished,
                    });
                }
            }
        }
        Err(model_failed())
    }

    /// Executes a generation and streams its text. The returned
    /// [`GenerationStream`] carries the session id; its `decision` sender is
    /// confirmed by the HTTP consumer once every event has been polled, and
    /// dropping the response body early drops it, which cancels the
    /// generation. A checkpoint streams each token as it is produced; the test
    /// model streams its text once complete.
    pub async fn generate_stream(
        self: &Arc<Self>,
        model_id: &str,
        request: TurnRequest,
    ) -> Result<GenerationStream, ApiError> {
        let model_ref = parse_model_ref(model_id)?;
        let parameters = chat_turn_parameters(request.constraint.clone())?;
        let (claim, checkpoint) = self.claim(&model_ref).await?;
        let model_key = model_ref.as_str().to_string();
        let (decision_tx, decision_rx) = oneshot::channel::<()>();
        let manager = Arc::clone(self);
        if let Some(checkpoint) = checkpoint {
            let request =
                request.for_checkpoint(&checkpoint, parameters, self.config.max_draft_tokens)?;
            let session_id = claim.session_id.clone();
            let rx = checkpoint.submit(request, QosProfile::Interactive, claim)?;
            tracing::info!(%session_id, model = %model_key, "streaming generation queued");
            tokio::spawn({
                let session_id = session_id.clone();
                async move {
                    if decision_rx.await.is_ok() {
                        tracing::info!(%session_id, "stream delivered");
                    } else {
                        manager.record_cancellation(&session_id);
                        tracing::warn!(%session_id, "stream cancelled after client disconnect");
                    }
                }
            });
            return Ok(GenerationStream {
                session_id,
                rx,
                decision: decision_tx,
            });
        }

        let (tx, rx) = mpsc::unbounded_channel();
        let (session_id_tx, session_id_rx) = oneshot::channel::<Result<String, ApiError>>();
        tokio::task::spawn_blocking(move || {
            let _claim = claim;
            let prompt = request.prompt.flattened();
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
            match session.turn_with_parameters(&prompt, MAX_NEW_TOKENS, parameters) {
                Ok(generated) => {
                    let words: Vec<&str> = generated.text.split_inclusive(' ').collect();
                    let chunks: Vec<&str> = if words.is_empty() {
                        vec![generated.text.as_str()]
                    } else {
                        words
                    };
                    for chunk in chunks {
                        if tx.send(Ok(StreamItem::Text(chunk.to_string()))).is_err() {
                            break;
                        }
                    }
                    let _ = tx.send(Ok(StreamItem::Finished(fixture_finished(
                        &prompt,
                        &generated.text,
                    ))));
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
                    let _ = tx.send(Err(ApiError::from_runtime_error(err)));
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

    /// Deterministic embedding projection backed by model verification, for
    /// the test model. The Runtime computes no embeddings from a checkpoint,
    /// and a projection of the bytes must not pass for one.
    pub async fn embed(
        self: &Arc<Self>,
        model_id: &str,
        inputs: &[String],
    ) -> Result<(Vec<Vec<f32>>, usize), ApiError> {
        let model_ref = parse_model_ref(model_id)?;
        let unsupported = || {
            ApiError::bad_request(
                "embeddings_unsupported",
                format!("model '{model_ref}' does not produce embeddings"),
            )
        };
        if self.checkpoint_directory(&model_ref).is_some() {
            return Err(unsupported());
        }
        let _permit = self.try_acquire_admission()?;
        // It may wait for another model to load.
        let (manager, wanted) = (Arc::clone(self), model_ref.clone());
        let is_checkpoint = on_blocking_thread(move || {
            manager.with_loaded(&wanted, |entry| {
                entry.last_used_at = unix_timestamp_secs();
                entry.checkpoint.is_some()
            })
        });
        // A loaded checkpoint answers without its files.
        if is_checkpoint.await? {
            return Err(unsupported());
        }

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

    fn begin_request(self: &Arc<Self>) -> RequestAccounting {
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        self.active_requests.fetch_add(1, Ordering::Relaxed);
        RequestAccounting {
            manager: Arc::clone(self),
        }
    }
}

async fn on_blocking_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| ApiError::internal("worker_join_error", err.to_string()))?
}

/// The test model's usage, counted in words.
fn fixture_finished(prompt: &str, text: &str) -> Finished {
    Finished {
        reason: "stop",
        prompt_tokens: prompt.split_whitespace().count().max(1),
        completion_tokens: text.split_whitespace().count().max(1),
        drafts: None,
    }
}

/// One turn of the test model, inside its own persistent runtime session.
fn generate_with_fixture(
    model_ref: &ModelRef,
    prompt: String,
    parameters: GenerationParameters,
) -> Result<Completion, ApiError> {
    let mut session =
        FirstNativeChatSession::open(model_ref).map_err(ApiError::from_runtime_error)?;
    let session_id = session.session_id().as_str().to_string();
    tracing::info!(%session_id, model = %model_ref, "runtime session opened for generation");
    match session.turn_with_parameters(&prompt, MAX_NEW_TOKENS, parameters) {
        Ok(generated) => {
            if let Err(err) = session.close() {
                tracing::warn!(%session_id, error = ?err, "failed to close runtime session");
            }
            Ok(Completion {
                session_id,
                finished: fixture_finished(&prompt, &generated.text),
                text: generated.text,
            })
        }
        Err(err) => {
            let _ = session.cancel();
            let _ = session.close();
            Err(ApiError::from_runtime_error(err))
        }
    }
}

#[cfg(test)]
mod permit_tests;

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// On a runtime of one thread, a request that waited for the lock on it
    /// would stop everything else.
    #[tokio::test]
    async fn embeddings_wait_for_a_load_without_stopping_the_server() {
        let manager = ModelManager::new(ServerConfig::default());
        let (locked, is_locked) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let loading = std::thread::spawn({
            let manager = Arc::clone(&manager);
            move || {
                let _loading = manager.loading.lock().unwrap();
                locked.send(()).unwrap();
                released.recv_timeout(Duration::from_secs(5)).is_ok()
            }
        });
        is_locked.recv().unwrap();
        let embeddings =
            tokio::spawn(async move { manager.embed(FIXTURE_MODEL, &["hi".to_string()]).await });
        // The request goes first, up to its wait.
        tokio::task::yield_now().await;
        let _ = release.send(());
        assert!(loading.join().unwrap(), "the request stopped the server");
        assert_eq!(embeddings.await.unwrap().unwrap().0.len(), 1);
    }
}
