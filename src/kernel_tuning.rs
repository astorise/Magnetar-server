//! Kernels that the operator offers for one model, compared with those that
//! serve it while it has no request.
//!
//! The Runtime decides: it delivers a kernel only if its publisher is trusted
//! and allowed and a test bench qualified it, and it lets one serve only if it
//! is faster by the margin of its promotion policy. This module reads what the
//! operator put on disk, and gives the Runtime the idle time.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use magnetar_runtime::ab_comparison::{Bootstrap, DEFAULT_RESAMPLES};
use magnetar_runtime::affinity::{DeviceBinding, ProviderBinding};
use magnetar_runtime::artifact_signature::SignatureRecord;
use magnetar_runtime::kernel_artifact_manifest::KernelBlobDigest;
use magnetar_runtime::kernel_artifact_source::{KernelBundleIdentity, SourceReadLimits};
use magnetar_runtime::kernel_execution_trust::{KernelExecutionPermission, KernelTrustStore};
use magnetar_runtime::kernel_preparation::KernelPreparationTarget;
use magnetar_runtime::kernel_qualification::{
    KernelQualificationEvidence, KernelQualificationRequirement, QualificationProfile,
};
use magnetar_runtime::tuning_campaign::{CampaignBudget, CampaignConfig};
use magnetar_runtime::tuning_promotion::{ObservationWindows, PromotionPolicy};
use magnetar_runtime::{
    GenerationParameters, KernelDeliveryRequest, KernelTrialConfig, KernelTrialWorkload,
    KernelTuner, KernelTunerConfig, OperatorId, PrimaryLatency, ProductionGenerationRequest,
    ProductionLoadedModel, PromptInput, Provider, RuntimeConfig, StopConditions,
    parse_kernel_signature, parse_qualification_evidence,
};
use serde::Deserialize;

/// The id of the prompts of `--kernel-tuning` in the Runtime's records.
const WORKLOAD: &str = "operator-prompts";
/// Measured runs of each kernel in one comparison. The Runtime wants 5 or more.
const MEASURED_PAIRS: u32 = 10;
/// Comparisons a campaign may make for each candidate: one decides, and those
/// that fall in the pause after a promotion are made again.
const COMPARISONS_PER_CANDIDATE: u32 = 4;
/// In seconds. Nothing watches a kernel once it serves, so the window in which
/// the Runtime could still take it back is the shortest there is.
const ROLLBACK_WINDOW: u64 = 1;

/// The file of `--kernel-tuning`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    model: String,
    kernels: PathBuf,
    candidates: Vec<String>,
    trust_store: PathBuf,
    publisher: String,
    suite: String,
    profile: Profile,
    prompts: Vec<String>,
    #[serde(default = "default_max_tokens")]
    max_tokens: usize,
    #[serde(default = "default_idle_seconds")]
    idle_seconds: u64,
    #[serde(default)]
    budget: Budget,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: String,
    version: u32,
}

/// What a tuning may spend, from the load of the model to its end.
#[derive(Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Budget {
    compute_seconds: u64,
    memory_mib: u64,
    elapsed_seconds: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            compute_seconds: 600,
            memory_mib: 1024,
            elapsed_seconds: 24 * 60 * 60,
        }
    }
}

fn default_max_tokens() -> usize {
    16
}

fn default_idle_seconds() -> u64 {
    5
}

/// `--kernel-tuning`: its file and the files it names, read once. Whether the
/// Runtime accepts them is known when the model loads.
#[derive(Debug)]
pub struct KernelTuning {
    model: String,
    /// The directory of the kernels, as the Runtime names a source.
    kernels: String,
    trust: KernelTrustStore,
    publisher: String,
    requirement: KernelQualificationRequirement,
    operator: OperatorId,
    candidates: Vec<Candidate>,
    prompts: Vec<String>,
    max_tokens: usize,
    idle: Duration,
    budget: CampaignBudget,
}

#[derive(Debug)]
struct Candidate {
    manifest: KernelBlobDigest,
    signature: SignatureRecord,
    evidence: KernelQualificationEvidence,
}

impl KernelTuning {
    /// Reads `file` and what it names. The paths in it are relative to its
    /// directory.
    pub fn read(file: &str) -> Result<Arc<Self>, String> {
        let file = std::path::absolute(file).map_err(|err| err.to_string())?;
        let document: Document =
            serde_json::from_str(&read_text(&file)?).map_err(|err| err.to_string())?;
        let beside = |path: &Path| match file.parent() {
            Some(directory) => directory.join(path),
            None => path.to_path_buf(),
        };

        let kernels = beside(&document.kernels);
        // The Runtime reads no source whose name could mean another one.
        if kernels
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return Err("kernels: a path without '..' is expected".into());
        }
        let trust_store = beside(&document.trust_store);
        let trust = KernelTrustStore::from_trust_store_document(&read_text(&trust_store)?)
            .map_err(|err| format!("{}: {err}", trust_store.display()))?;
        let candidates = document
            .candidates
            .iter()
            .map(|digest| Candidate::read(&kernels, digest))
            .collect::<Result<Vec<_>, _>>()?;
        let operator = match candidates.split_first() {
            None => return Err("candidates: at least one is expected".into()),
            Some((first, others)) => {
                let operator = first.evidence.operator.clone();
                if others.iter().any(|one| one.evidence.operator != operator) {
                    return Err("candidates: they are not all kernels of one operator".into());
                }
                operator
            }
        };
        if document.prompts.is_empty() {
            return Err("prompts: at least one is expected".into());
        }
        if document.max_tokens < 2 {
            // The time per token is that of the tokens after the first.
            return Err("max_tokens: at least 2 are expected".into());
        }
        let kernels = kernels
            .to_str()
            .ok_or("kernels: the path is not Unicode text")?
            .to_string();
        let Budget {
            compute_seconds,
            memory_mib,
            elapsed_seconds,
        } = document.budget;
        let budget = CampaignBudget::new(
            u32::try_from(candidates.len())
                .unwrap_or(u32::MAX)
                .saturating_mul(COMPARISONS_PER_CANDIDATE),
            compute_seconds.saturating_mul(1_000_000),
            memory_mib.saturating_mul(1024 * 1024),
            elapsed_seconds,
        )
        .map_err(|err| format!("budget: {err}"))?;
        Ok(Arc::new(Self {
            model: document.model,
            kernels,
            trust,
            publisher: document.publisher,
            requirement: KernelQualificationRequirement {
                suite_version: document.suite,
                profile: QualificationProfile::new(document.profile.name, document.profile.version),
            },
            operator,
            candidates,
            prompts: document.prompts,
            max_tokens: document.max_tokens,
            idle: Duration::from_secs(document.idle_seconds),
            budget,
        }))
    }

    /// The id of the model whose kernels are tuned.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Lets the models loaded from now on run the kernels of the publisher that
    /// the operator named, on `provider`. The Runtime delivers none otherwise.
    pub fn allow(&self, provider: &dyn Provider) -> Result<(), String> {
        let target = delivery_target(provider)?;
        let mut config = RuntimeConfig {
            kernel_sources: [self.kernels.clone()].into(),
            kernel_qualification: Some(self.requirement.clone()),
            ..RuntimeConfig::default()
        };
        config
            .kernel_execution
            .permissions
            .insert(KernelExecutionPermission {
                provider: provider.metadata().name,
                artifact_format: target.format.to_string(),
                publisher: self.publisher.clone(),
            });
        magnetar_runtime::set_production_runtime_config(Some(config));
        Ok(())
    }

    fn deliver(
        &self,
        candidate: &Candidate,
        model: &mut ProductionLoadedModel,
        provider: &str,
        device: &DeviceBinding,
    ) -> Result<KernelBundleIdentity, String> {
        let (source, descriptor) = model
            .resolve_kernel_bundle(&candidate.manifest)
            .map_err(|err| err.to_string())?;
        let started = Instant::now();
        let delivered = model
            .deliver_kernel(
                &KernelDeliveryRequest {
                    source: &source,
                    descriptor: &descriptor,
                    limits: SourceReadLimits::default(),
                    trust: &self.trust,
                    signature: Some(&candidate.signature),
                    evidence: std::slice::from_ref(&candidate.evidence),
                    operator: self.operator.clone(),
                    provider: ProviderBinding::new(provider),
                    device: device.clone(),
                },
                // The default limits count in milliseconds.
                &mut || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            )
            .map_err(|err| err.to_string())?;
        Ok(delivered.record.identity().clone())
    }

    fn workload(&self) -> KernelTrialWorkload {
        let request = |prompt: &String| ProductionGenerationRequest {
            prompt: PromptInput::PlainText(prompt.clone()),
            parameters: GenerationParameters::greedy(),
            stop_conditions: StopConditions::default(),
            max_new_tokens: Some(self.max_tokens),
            max_generation_millis: None,
        };
        KernelTrialWorkload {
            id: WORKLOAD.into(),
            requests: self.prompts.iter().map(request).collect(),
            primary: PrimaryLatency::Tpot,
        }
    }
}

impl Candidate {
    /// Reads the signature and the evidence that lie beside the bundle, which
    /// the Runtime reads itself.
    fn read(kernels: &Path, digest: &str) -> Result<Self, String> {
        let manifest = digest
            .strip_prefix("sha256:")
            .map(KernelBlobDigest::sha256)
            .filter(KernelBlobDigest::is_well_formed)
            .ok_or_else(|| {
                format!("candidates: '{digest}' is not 'sha256:<64 lowercase hex digits>'")
            })?;
        let read = |part: &str| {
            let path = kernels.join(format!("{}.{part}.json", manifest.value));
            read_text(&path).map(|text| (text, path))
        };
        let (text, path) = read("signature")?;
        let signature =
            parse_kernel_signature(&text).map_err(|err| format!("{}: {err}", path.display()))?;
        let (text, path) = read("evidence")?;
        let evidence = parse_qualification_evidence(&text)
            .map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(Self {
            manifest,
            signature,
            evidence,
        })
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))
}

/// What the Device that serves the models takes as a delivered kernel.
fn delivery_target(provider: &dyn Provider) -> Result<KernelPreparationTarget, String> {
    let device = provider
        .devices()
        .first()
        .map(|device| DeviceBinding::new(device.id().clone()));
    provider
        .kernel_preparation_api()
        .into_iter()
        .flat_map(|api| api.capability().targets)
        .find(|target| Some(&target.device) == device.as_ref())
        .ok_or_else(|| "this device takes no kernel but its own".to_string())
}

/// Refuses a tuning that `provider` could never run.
pub(crate) fn check_device(provider: &dyn Provider) -> Result<(), String> {
    delivery_target(provider).map(drop)
}

/// The tuning of a loaded model, on the thread of the model.
pub struct IdleTuning {
    tuner: KernelTuner,
    operator: OperatorId,
    idle: Duration,
    /// How long the model must stay without a request before the next step.
    wait: Duration,
    started: Instant,
    /// The seconds since `started` that the Runtime was told.
    told: u64,
}

impl IdleTuning {
    /// Delivers the candidates to `model`, which was loaded after
    /// [`KernelTuning::allow`] on `provider`. One that the Runtime refuses is
    /// left out. Nothing is measured yet, and what serves does not change.
    pub fn start(
        tuning: &KernelTuning,
        model: &mut ProductionLoadedModel,
        provider: &dyn Provider,
    ) -> Result<Self, String> {
        let device = delivery_target(provider)?.device;
        let name = provider.metadata().name;
        let mut delivered = Vec::new();
        for candidate in &tuning.candidates {
            match tuning.deliver(candidate, model, &name, &device) {
                Ok(bundle) => delivered.push(bundle),
                Err(reason) => tracing::warn!(
                    kernel = %candidate.manifest.value, %reason, "kernel refused"
                ),
            }
        }
        if delivered.is_empty() {
            return Err("no kernel was accepted".into());
        }

        let operator = &tuning.operator;
        let target = model
            .hardware_target(&name, device.id())
            .map_err(|err| err.to_string())?;
        let policy = PromotionPolicy::default()
            .with_qualified_workloads([WORKLOAD])
            .map_err(|err| err.to_string())?;
        let windows = ObservationWindows::new(ROLLBACK_WINDOW, ROLLBACK_WINDOW)
            .map_err(|err| err.to_string())?;
        model
            .start_kernel_promotions(operator, target, policy, windows)
            .map_err(|err| err.to_string())?;
        // A second promotion waits until the first can no longer be taken back.
        let config =
            CampaignConfig::new(1, ROLLBACK_WINDOW + 1, 1, false).map_err(|err| err.to_string())?;
        model
            .start_tuning_campaign(operator, delivered, tuning.budget, config)
            .map_err(|err| err.to_string())?;
        let tuner = KernelTuner::new(
            operator.clone(),
            tuning.workload(),
            KernelTunerConfig {
                trial: KernelTrialConfig {
                    measured_pairs: MEASURED_PAIRS,
                    device_memory_bytes: None,
                },
                evidence_prefix: "idle".into(),
                bootstrap: Bootstrap {
                    resamples: DEFAULT_RESAMPLES,
                    seed: 1,
                },
            },
        )
        .map_err(|err| err.to_string())?;
        Ok(Self {
            tuner,
            operator: operator.clone(),
            idle: tuning.idle,
            wait: tuning.idle,
            started: Instant::now(),
            told: 0,
        })
    }

    /// How long to wait for a request before the next [`Self::step`].
    pub fn wait(&self) -> Duration {
        self.wait
    }

    /// A request came: the model is not idle, nor will be right after it.
    pub fn interrupted(&mut self) {
        self.wait = self.idle;
    }

    /// Runs the prompts a few times, on one kernel. `false` once there is
    /// nothing left to do. A failure ends the tuning, and what serves stays.
    pub fn step(&mut self, model: &mut ProductionLoadedModel) -> bool {
        self.wait = Duration::ZERO;
        let operator = &self.operator;
        let elapsed = self.started.elapsed().as_secs();
        let step = model
            .advance_kernel_promotions(operator, elapsed - self.told)
            .map_err(|err| err.to_string())
            .and_then(|_| {
                self.told = elapsed;
                model
                    .step_kernel_tuning(&mut self.tuner)
                    .map_err(|err| err.to_string())
            });
        let running = match step {
            Ok(step) => {
                if let Some(reason) = step.dropped {
                    tracing::warn!(%operator, %reason, "kernel given up");
                } else if step.submitted {
                    tracing::info!(%operator, now = ?step.phase, "kernel compared");
                }
                step.phase.is_running()
            }
            Err(reason) => {
                tracing::warn!(%operator, %reason, "kernel tuning failed");
                // Refused only when the campaign is already over.
                let _ = model.end_tuning_campaign(operator);
                false
            }
        };
        if !running {
            self.log_outcome(model);
        }
        running
    }

    fn log_outcome(&self, model: &mut ProductionLoadedModel) {
        let operator = &self.operator;
        let campaign = model.tuning_campaign_report(operator);
        let Some((campaign, promotions)) = campaign.zip(model.kernel_promotion_report(operator))
        else {
            return;
        };
        let serving = match &promotions.bundle {
            Some(bundle) => bundle.manifest_digest().value.as_str(),
            None => "built-in",
        };
        tracing::info!(
            %operator,
            serving,
            end = ?campaign.phase,
            measured_seconds = campaign.usage.compute_ticks as f64 / 1e6,
            last_decision = ?promotions.decisions.last().map(|record| &record.decision),
            "kernel tuning ended"
        );
    }
}
