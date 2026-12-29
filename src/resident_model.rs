//! A checkpoint loaded from the model directory and kept between requests.
//!
//! The Runtime's loaded model stays on the thread that made it, so each model
//! has its own: it loads the checkpoint, answers the requests one at a time in
//! their order of arrival, and unloads. It may compare kernels meanwhile, when
//! no request waits (see [`crate::kernel_tuning`]).

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, mpsc as jobs};
use std::thread::JoinHandle;

use axum::http::StatusCode;
use magnetar_loader_huggingface::{
    HuggingFaceChatTemplateFormatter, HuggingFaceIngestor, HuggingFaceTokenizer,
    parse_tokenizer_config,
};
use magnetar_runtime::model::ModelTrustStore;
use magnetar_runtime::production_model_ingestion::{
    ProductionModelArtifactIngestor, ProductionModelSource,
};
use magnetar_runtime::tokenizer::{SpecialTokenKind, Tokenizer};
use magnetar_runtime::{
    ChatTemplateFormatter, ComponentDigest, ComponentTrustStore, EosPolicy, FinishReason,
    GenerationParameters, GenerationStreamEvent, ModelArtifactSource, ProductionGenerationRequest,
    ProductionLoadOptions, ProductionLoadedModel, PromptInput, Provider, StopConditions, TokenId,
    production_model_fixture, register_inference_component_artifact,
};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::error::ApiError;
use crate::kernel_tuning::{IdleTuning, KernelTuning};
use crate::model_manager::{Claim, QWEN_COMPONENT_BYTES, QWEN_COMPONENT_MANIFEST_BYTES};

/// New tokens a request gets when it sets no `max_tokens`.
const DEFAULT_MAX_TOKENS: usize = 512;

/// One generation on a [`ResidentModel`].
pub struct CheckpointRequest {
    pub prompt: PromptInput,
    pub parameters: GenerationParameters,
    pub max_tokens: Option<usize>,
    pub stop: Vec<String>,
}

/// How a generation ended, in OpenAI terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    pub reason: &'static str,
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
}

/// One event of a generation.
pub enum StreamItem {
    Text(String),
    /// The last event of a generation that did not fail.
    Finished(Finished),
}

/// Unbounded so that a client that stops reading never holds the model: it
/// keeps at most one generation's text in memory.
pub type StreamSender = mpsc::UnboundedSender<Result<StreamItem, ApiError>>;
pub type StreamReceiver = mpsc::UnboundedReceiver<Result<StreamItem, ApiError>>;

struct Job {
    request: CheckpointRequest,
    events: StreamSender,
    claim: Claim,
}

/// A loaded model, until [`Self::unload`].
pub struct ResidentModel {
    handle: ModelHandle,
    thread: JoinHandle<Result<(), ApiError>>,
}

/// Sends requests to a [`ResidentModel`].
#[derive(Clone)]
pub struct ModelHandle {
    jobs: jobs::Sender<Job>,
    has_chat_template: bool,
}

/// The error of a request whose model's thread is gone.
pub fn model_failed() -> ApiError {
    ApiError::internal(
        "model_failed",
        "a generation on this model crashed; unload it and load it again",
    )
}

impl ResidentModel {
    /// Loads the checkpoint in `directory` on `provider`, which the model's
    /// thread opens. Blocks until it is loaded.
    pub fn load(
        directory: PathBuf,
        provider: impl FnOnce() -> Result<Arc<dyn Provider>, ApiError> + Send + 'static,
        tuning: Option<Arc<KernelTuning>>,
    ) -> Result<Self, ApiError> {
        let (jobs, queue) = jobs::channel();
        let (ready, loaded) = jobs::channel();
        let thread = std::thread::Builder::new()
            .name("magnetar-model".into())
            .spawn(move || {
                let checkpoint = match Checkpoint::load(&directory, provider, tuning.as_deref()) {
                    Ok(checkpoint) => checkpoint,
                    Err(err) => {
                        let _ = ready.send(Err(err));
                        return Ok(());
                    }
                };
                let _ = ready.send(Ok(checkpoint.chat_template.is_some()));
                let unloaded = checkpoint.serve(queue);
                return_freed_memory();
                unloaded
            })
            .map_err(|err| ApiError::internal("thread_spawn_error", err.to_string()))?;
        let has_chat_template = loaded
            .recv()
            .map_err(|_| ApiError::internal("model_load_crashed", "loading the model crashed"))??;
        Ok(Self {
            handle: ModelHandle {
                jobs,
                has_chat_template,
            },
            thread,
        })
    }

    pub fn handle(&self) -> ModelHandle {
        self.handle.clone()
    }

    /// Releases the model once its requests are answered. Blocks until then.
    pub fn unload(self) -> Result<(), ApiError> {
        drop(self.handle);
        // A crashed generation already released the model.
        self.thread.join().unwrap_or(Ok(()))
    }
}

impl ModelHandle {
    /// Whether the checkpoint has a chat template, without which it cannot
    /// answer chat messages.
    pub fn has_chat_template(&self) -> bool {
        self.has_chat_template
    }

    /// Queues a request. The generation stops at the next token once the
    /// returned receiver is dropped. `claim` is released when it ends.
    pub fn submit(
        &self,
        request: CheckpointRequest,
        claim: Claim,
    ) -> Result<StreamReceiver, ApiError> {
        let (events, received) = mpsc::unbounded_channel();
        self.jobs
            .send(Job {
                request,
                events,
                claim,
            })
            .map_err(|_| model_failed())?;
        Ok(received)
    }
}

/// The part of `generation_config.json` the server reads.
#[derive(Deserialize)]
struct GenerationConfig {
    #[serde(default)]
    eos_token_id: EndTokens,
}

/// A chat model often has several: the end of a turn and the end of a text.
#[derive(Deserialize)]
#[serde(untagged)]
enum EndTokens {
    One(TokenId),
    Several(Vec<TokenId>),
}

impl Default for EndTokens {
    fn default() -> Self {
        Self::Several(Vec::new())
    }
}

impl EndTokens {
    fn into_vec(self) -> Vec<TokenId> {
        match self {
            Self::One(id) => vec![id],
            Self::Several(ids) => ids,
        }
    }
}

/// The model and what its requests need, on the model's thread.
struct Checkpoint {
    model: ProductionLoadedModel,
    chat_template: Option<HuggingFaceChatTemplateFormatter>,
    /// The Runtime stops at the end tokens of the request, not of the model.
    end_tokens: Vec<TokenId>,
    /// Until it ends.
    tuning: Option<IdleTuning>,
}

impl Checkpoint {
    /// Loads the Hugging Face checkpoint in `directory`, which the operator
    /// authorized with `--model-dir`: that is what makes its digest trusted.
    /// The Runtime still checks the artifact, its shapes and its digests.
    fn load(
        directory: &Path,
        provider: impl FnOnce() -> Result<Arc<dyn Provider>, ApiError>,
        tuning: Option<&KernelTuning>,
    ) -> Result<Self, ApiError> {
        let source = ProductionModelSource::authorized_local_bundle(
            ModelArtifactSource::LocalPath(directory.to_path_buf()),
            directory.to_path_buf(),
        );
        let ingested = HuggingFaceIngestor::new()
            .ingest(&source)
            .map_err(ApiError::from_ingestion_error)?;
        let manifest = ingested.manifest;

        let component_digest = ComponentDigest::sha256(QWEN_COMPONENT_BYTES);
        let component = register_inference_component_artifact(
            QWEN_COMPONENT_BYTES.to_vec(),
            QWEN_COMPONENT_MANIFEST_BYTES.to_vec(),
            &ComponentTrustStore::default().trust_digest(component_digest.value),
        )
        .map_err(ApiError::from_conformance_error)?;
        let family = &manifest.architecture.family;
        if !component
            .manifest
            .supported_architecture_families
            .contains(family.as_str())
        {
            return Err(ApiError::bad_request(
                "unsupported_architecture",
                format!("no bundled Model Component runs the '{family}' architecture"),
            ));
        }

        let read = |name: &str| {
            let path = source
                .resolve(name)
                .map_err(ApiError::from_ingestion_error)?;
            std::fs::read(path)
                .map_err(|err| ApiError::bad_request("artifact-invalid", format!("{name}: {err}")))
        };
        let has = |name: &str| directory.join(name).is_file();
        let invalid = |name: &str, err: &dyn std::fmt::Display| {
            ApiError::bad_request("artifact-invalid", format!("{name}: {err}"))
        };
        let tokenizer_config = if has("tokenizer_config.json") {
            let bytes = read("tokenizer_config.json")?;
            Some(
                parse_tokenizer_config(&bytes)
                    .map_err(|err| invalid("tokenizer_config.json", &err))?,
            )
        } else {
            None
        };
        let tokenizer = HuggingFaceTokenizer::from_bytes(
            &read("tokenizer.json")?,
            tokenizer_config.as_ref(),
            "tokenizer",
            manifest
                .architecture_config
                .as_ref()
                .map(|config| config.vocab_size),
        )
        .map_err(|err| invalid("tokenizer.json", &err))?;
        // Recent checkpoints keep the template in its own file.
        let chat_template = if has("chat_template.jinja") {
            let bytes = read("chat_template.jinja")?;
            Some(String::from_utf8(bytes).map_err(|err| invalid("chat_template.jinja", &err))?)
        } else {
            tokenizer_config.and_then(|config| config.chat_template_reference)
        };
        let chat_template = chat_template
            .map(HuggingFaceChatTemplateFormatter::new)
            .transpose()
            .map_err(|err| invalid("chat template", &err))?;

        let mut end_tokens = if has("generation_config.json") {
            let bytes = read("generation_config.json")?;
            serde_json::from_slice::<GenerationConfig>(&bytes)
                .map_err(|err| invalid("generation_config.json", &err))?
                .eos_token_id
                .into_vec()
        } else {
            Vec::new()
        };
        end_tokens.extend(
            manifest
                .architecture_config
                .as_ref()
                .and_then(|config| config.eos_token_id),
        );
        let metadata = tokenizer.metadata();
        end_tokens.extend(
            metadata
                .special_token(SpecialTokenKind::Eos)
                .map(|token| token.id),
        );
        // The Runtime refuses a request that names a token without text.
        end_tokens.retain(|id| metadata.token_id_range.contains(*id));

        let trust = ModelTrustStore::default().trust_digest(manifest.id.digest.value.clone());
        let fixture =
            production_model_fixture(manifest, tokenizer.metadata().clone(), Arc::new(tokenizer))
                .map_err(ApiError::from_conformance_error)?;
        let provider = provider()?;
        let allowed = tuning.map(|tuning| tuning.allow(provider.as_ref()).map(|()| tuning));
        let model = ProductionLoadedModel::load_with_options(
            fixture,
            ingested.payload_source.as_ref(),
            trust,
            provider.clone(),
            Some(component.digest),
            ProductionLoadOptions::default(),
        )
        .map_err(ApiError::from_inference_error)?;
        let mut checkpoint = Self {
            model,
            chat_template,
            end_tokens,
            tuning: None,
        };
        checkpoint.check_that_it_runs()?;
        // The model serves without the operator's kernels too.
        checkpoint.tuning = allowed.and_then(|allowed| {
            allowed
                .and_then(|tuning| {
                    IdleTuning::start(tuning, &mut checkpoint.model, provider.as_ref())
                })
                .inspect_err(|reason| tracing::warn!(%reason, "no kernel is tuned"))
                .ok()
        });
        Ok(checkpoint)
    }

    /// Generates one token: a configuration the Component or the weights do
    /// not fit loads, and fails only then.
    fn check_that_it_runs(&mut self) -> Result<(), ApiError> {
        self.model
            .generate_streaming(
                ProductionGenerationRequest {
                    prompt: PromptInput::TokenIds(vec![0]),
                    parameters: GenerationParameters::default(),
                    stop_conditions: StopConditions::default(),
                    max_new_tokens: Some(1),
                    max_generation_millis: None,
                },
                None,
                &mut |_| ControlFlow::Continue(()),
            )
            .map(drop)
            .map_err(|error| {
                let message = format!("the checkpoint loads but does not run: {error}");
                let error = ApiError::from_inference_error(error);
                if error.status == StatusCode::INTERNAL_SERVER_ERROR {
                    ApiError::bad_request("artifact-invalid", message)
                } else {
                    error
                }
            })
    }

    /// Answers the queued requests until every [`ModelHandle`] is gone.
    fn serve(mut self, queue: jobs::Receiver<Job>) -> Result<(), ApiError> {
        self.answer(&queue);
        self.model.unload().map_err(ApiError::from_inference_error)
    }

    /// The next request, or `None` once every [`ModelHandle`] is gone. The
    /// tuning goes on while there is none.
    fn next(&mut self, queue: &jobs::Receiver<Job>) -> Option<Job> {
        while let Some(tuning) = &mut self.tuning {
            match queue.recv_timeout(tuning.wait()) {
                Ok(job) => {
                    tuning.interrupted();
                    return Some(job);
                }
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    if !tuning.step(&mut self.model) {
                        self.tuning = None;
                    }
                }
            }
        }
        queue.recv().ok()
    }

    fn answer(&mut self, queue: &jobs::Receiver<Job>) {
        while let Some(Job {
            request,
            events,
            claim,
        }) = self.next(queue)
        {
            let result = self.generate(request, &events);
            // Before the last event: a client that has it may unload the model.
            drop(claim);
            if let Some(finished) = result.transpose() {
                let _ = events.send(finished.map(StreamItem::Finished));
            }
        }
    }

    /// Generates, sending each piece of text as it is produced. `Ok(None)`
    /// when the client left.
    fn generate(
        &mut self,
        request: CheckpointRequest,
        events: &StreamSender,
    ) -> Result<Option<Finished>, ApiError> {
        // The wait in the queue can be long.
        if events.is_closed() {
            return Ok(None);
        }
        let emit = &mut |text| {
            let _ = events.send(Ok(StreamItem::Text(text)));
        };
        let mut filter = StopFilter::new(request.stop);
        let mut written = String::new();
        let mut left = false;
        let mut stopped = false;
        let outcome = self
            .model
            .generate_streaming(
                ProductionGenerationRequest {
                    prompt: request.prompt,
                    parameters: request.parameters,
                    stop_conditions: StopConditions {
                        eos: EosPolicy {
                            eos_token_ids: self.end_tokens.clone(),
                            ..EosPolicy::default()
                        },
                        ..StopConditions::default()
                    },
                    max_new_tokens: Some(request.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS)),
                    max_generation_millis: None,
                },
                self.chat_template
                    .as_ref()
                    .map(|template| template as &dyn ChatTemplateFormatter),
                &mut |event| {
                    let GenerationStreamEvent::Token { text_delta, .. } = event else {
                        return ControlFlow::Continue(());
                    };
                    if events.is_closed() {
                        left = true;
                        return ControlFlow::Break(());
                    }
                    if let Some(text) = text_delta {
                        written.push_str(&text);
                        stopped = filter.push(&text, emit);
                    }
                    if stopped {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                },
            )
            .map_err(ApiError::from_inference_error)?;
        if left {
            return Ok(None);
        }
        if !stopped {
            // What the decoder was still holding, such as half a character.
            let rest = outcome.text.strip_prefix(&written).unwrap_or_default();
            stopped = filter.push(rest, emit);
        }
        if !stopped {
            filter.finish(emit);
        }
        let usage = outcome.result.output.usage;
        let reason = match outcome.result.output.finish_reason {
            _ if stopped => "stop",
            FinishReason::EosToken | FinishReason::StopToken | FinishReason::StopSequence => "stop",
            FinishReason::MaxNewTokens
            | FinishReason::MaxTotalTokens
            | FinishReason::LengthLimit
            | FinishReason::MemoryLimit => "length",
            other => {
                return Err(ApiError::internal(
                    "generation-failed",
                    format!("the generation ended with {other:?}"),
                ));
            }
        };
        Ok(Some(Finished {
            reason,
            prompt_tokens: usage.prompt_tokens,
            completion_tokens: usage.generated_tokens,
        }))
    }
}

/// Gives the system back what an unloaded model used. glibc keeps most of it
/// otherwise: 2.8 GB of the 4.9 GB of a checkpoint of 1 GB.
fn return_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` has no precondition and may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Ends the text at the first stop sequence, which is not part of the answer.
/// Text that may be the start of one is held until the next piece decides.
/// This works on text, not on tokens: a sequence can straddle tokens that the
/// tokenizer would not produce for the sequence alone.
struct StopFilter {
    stops: Vec<String>,
    held: String,
}

impl StopFilter {
    fn new(stops: Vec<String>) -> Self {
        Self {
            stops,
            held: String::new(),
        }
    }

    /// Emits what `text` settles; `true` when a stop sequence was reached.
    fn push(&mut self, text: &str, emit: &mut dyn FnMut(String)) -> bool {
        self.held.push_str(text);
        let reached = self
            .stops
            .iter()
            .filter_map(|stop| self.held.find(stop.as_str()))
            .min();
        let settled = reached.unwrap_or_else(|| {
            let started = self
                .stops
                .iter()
                .map(|stop| started_length(&self.held, stop))
                .max()
                .unwrap_or(0);
            self.held.len() - started
        });
        let rest = self.held.split_off(settled);
        let settled = std::mem::replace(&mut self.held, rest);
        if !settled.is_empty() {
            emit(settled);
        }
        reached.is_some()
    }

    /// Emits what is still held: the text ended without a stop sequence.
    fn finish(self, emit: &mut dyn FnMut(String)) {
        if !self.held.is_empty() {
            emit(self.held);
        }
    }
}

/// Bytes at the end of `text` that are the start of `stop`.
fn started_length(text: &str, stop: &str) -> usize {
    (1..stop.len())
        .rev()
        .filter(|length| stop.is_char_boundary(*length))
        .find(|length| text.ends_with(&stop[..*length]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tuning_tests;

#[cfg(test)]
mod tests {
    use super::StopFilter;

    fn filtered(stops: &[&str], pieces: &[&str]) -> (Vec<String>, bool) {
        let mut filter = StopFilter::new(stops.iter().map(ToString::to_string).collect());
        let mut sent = Vec::new();
        for piece in pieces {
            if filter.push(piece, &mut |text| sent.push(text)) {
                return (sent, true);
            }
        }
        filter.finish(&mut |text| sent.push(text));
        (sent, false)
    }

    #[test]
    fn text_without_a_stop_sequence_passes_piece_by_piece() {
        assert_eq!(
            filtered(&[], &["a", "", "é"]),
            (vec!["a".into(), "é".into()], false)
        );
    }

    #[test]
    fn a_stop_sequence_across_pieces_is_never_sent() {
        assert_eq!(
            filtered(&["\n\nUser:"], &["ok", "\n", "\nUs", "er: more"]),
            (vec!["ok".into()], true)
        );
    }

    #[test]
    fn held_text_is_sent_once_it_is_no_stop_sequence() {
        assert_eq!(
            filtered(&["éa"], &["xé", "b", "é"]),
            (vec!["x".into(), "éb".into(), "é".into()], false)
        );
    }

    #[test]
    fn the_first_of_several_stop_sequences_ends_the_text() {
        assert_eq!(
            filtered(&["three", "two"], &["one two three"]),
            (vec!["one ".into()], true)
        );
    }
}
