//! A tiny checkpoint whose kernels are tuned while it answers. Its Provider is
//! the CPU's, and says that it prepares the kernels delivered to it: it runs
//! the built-in ones in their place. So this proves that the tuning runs and
//! ends, not that a kernel is faster.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use ed25519_dalek::SigningKey;
use magnetar_integration_resident_provider::prepared_kernels::RunsPreparedKernels;
use magnetar_kernel_bundle_fixture::bench::{SUITE_VERSION, evidence};
use magnetar_kernel_bundle_fixture::{Fixture, KernelBundle};
use magnetar_provider_cpu::native::NativeCpuProvider;
use magnetar_runtime::affinity::DeviceBinding;
use magnetar_runtime::hardware::HardwareIdentity;
use magnetar_runtime::kernel::KernelAdvertisement;
use magnetar_runtime::kernel_artifact::{
    CompiledKernelArtifactId, KernelArtifactBinding, PreparedKernelId, PreparedKernelIdAllocator,
};
use magnetar_runtime::kernel_artifact_manifest::KernelArtifactFormat;
use magnetar_runtime::kernel_artifact_source::signed_digest_string;
use magnetar_runtime::kernel_preparation::{
    KernelPreparationCapability, KernelPreparationError, KernelPreparationRequest,
    KernelPreparationTarget, PreparedKernelHandle, ProviderKernelPreparationApi,
};
use magnetar_runtime::kernel_qualification::DifferentialOutcome;
use magnetar_runtime::tuning_campaign::{CampaignPhase, StopReason};
use magnetar_runtime::tuning_promotion::DeviceTarget;
use magnetar_runtime::{
    Device, DeviceDescriptor, DeviceId, ProviderError, ProviderExecutionApi, ProviderMetadata,
    ProviderRegistry, ReferenceCpuProvider, kernel_signature_document,
    qualification_evidence_document,
};
use serde_json::{Value, json};

use super::*;
use crate::config::ServerConfig;
use crate::model_manager::check_kernel_tuning;

#[path = "../../tests/support/mod.rs"]
mod support;

const ARCHITECTURE: &str = "sm_86";
const PREFIX: &str = "test.prepared/";

/// The memory that the stand-in declares, half of it free.
const MEMORY: u64 = 1 << 30;

/// The CPU Provider with what a tuning asks of a GPU: a Device of a known kind
/// and memory, and the preparation of kernels. It launches none of these.
struct StandIn {
    cpu: Arc<NativeCpuProvider>,
    ids: Mutex<PreparedKernelIdAllocator>,
}

impl StandIn {
    fn on(cpu: &Arc<NativeCpuProvider>) -> Self {
        Self {
            cpu: cpu.clone(),
            ids: Mutex::default(),
        }
    }
}

impl Provider for StandIn {
    fn metadata(&self) -> ProviderMetadata {
        self.cpu.metadata()
    }
    fn register(&self, registry: &mut ProviderRegistry) -> Result<(), ProviderError> {
        self.cpu.register(registry)
    }
    fn devices(&self) -> Vec<Arc<dyn Device>> {
        let with_memory = |device: Arc<dyn Device>| -> Arc<dyn Device> {
            let mut metadata = device.metadata().clone();
            metadata.memory_capacity = MEMORY;
            Arc::new(DeviceDescriptor::new(metadata))
        };
        self.cpu.devices().into_iter().map(with_memory).collect()
    }
    fn kernel_advertisements(&self) -> Vec<KernelAdvertisement> {
        self.cpu.kernel_advertisements()
    }
    fn execution_api(&self) -> Option<Arc<dyn ProviderExecutionApi>> {
        self.cpu.execution_api()
    }
    fn kernel_preparation_api(&self) -> Option<&dyn ProviderKernelPreparationApi> {
        Some(self)
    }
    fn free_memory_bytes(&self, _: &DeviceId) -> Option<u64> {
        Some(MEMORY / 2)
    }
    fn hardware_identity(&self, _: &DeviceId) -> Option<HardwareIdentity> {
        Some(HardwareIdentity {
            device: DeviceTarget::Accelerator {
                architecture: ARCHITECTURE.into(),
            },
            driver_major: 13,
        })
    }
}

impl ProviderKernelPreparationApi for StandIn {
    fn capability(&self) -> KernelPreparationCapability {
        KernelPreparationCapability {
            targets: vec![KernelPreparationTarget {
                device: DeviceBinding::new(self.cpu.devices()[0].id().clone()),
                format: KernelArtifactFormat::new("nvidia", "cubin"),
                architecture: ARCHITECTURE.into(),
                limits: Default::default(),
            }],
        }
    }

    fn prepare(
        &self,
        request: KernelPreparationRequest,
    ) -> Result<PreparedKernelHandle, KernelPreparationError> {
        let operator = &request.semantic.operators[0];
        let mut advertisement = self
            .cpu
            .kernel_advertisements()
            .into_iter()
            .find(|advertisement| &advertisement.id.operator == operator)
            .expect("the CPU Provider implements the operator");
        let blob = signed_digest_string(&request.blob);
        advertisement.id.name = format!("{PREFIX}{}", request.bundle.key());
        advertisement.id.build_fingerprint = Some(blob.clone());
        advertisement.id.conformance_profile = None;
        advertisement.fusion = None;
        advertisement.devices = BTreeSet::from([request.device.clone()]);
        advertisement.artifact = Some(KernelArtifactBinding {
            compiled_artifact: CompiledKernelArtifactId::from_digest(blob),
            source_artifact: None,
            build_fingerprint: Some(request.bundle.key()),
        });
        Ok(PreparedKernelHandle {
            id: self.ids.lock().unwrap().allocate(),
            advertisement,
        })
    }

    fn release(&self, _: &PreparedKernelId) -> Result<(), KernelPreparationError> {
        Ok(())
    }
}

fn provider() -> Arc<dyn Provider> {
    let cpu = Arc::new(NativeCpuProvider::new());
    let runs = Arc::new(StandIn::on(&cpu));
    Arc::new(RunsPreparedKernels::new(runs, StandIn::on(&cpu), PREFIX))
}

/// A kernel for the norms of one token, `width` values wide.
struct Kernel<'a> {
    image: &'a [u8],
    width: u64,
    architecture: &'a str,
    /// Who runs it.
    provider: &'a dyn Provider,
    /// How it compares with the Reference CPU's.
    outcome: DifferentialOutcome,
}

fn publisher_key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

/// A directory with a checkpoint, a kernel for its norms and what the operator
/// writes to have it tried. Removed with the value.
pub(super) struct Files(PathBuf);

impl Files {
    pub(super) fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "magnetar-server-tuning-{}",
            uuid::Uuid::new_v4().simple()
        ));
        support::write_checkpoint(&root.join("model"));
        let files = Self(root);
        files.write_kernel(&Kernel {
            image: b"a kernel",
            width: support::HIDDEN as u64,
            architecture: ARCHITECTURE,
            provider: &NativeCpuProvider::new(),
            outcome: DifferentialOutcome::matching(),
        });
        files
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        std::fs::write(self.0.join(name), content).unwrap();
    }

    fn write_kernel(&self, kernel: &Kernel) {
        let bundle = KernelBundle::sign(
            Fixture::RmsNorm,
            1,
            kernel.width,
            kernel.architecture,
            kernel.image,
            &publisher_key(),
        )
        .expect("a bundle");
        let evidence = evidence(
            Fixture::RmsNorm,
            &bundle,
            kernel.architecture,
            &kernel.provider.metadata().version,
            &ReferenceCpuProvider::new(),
            &kernel.outcome,
        );
        std::fs::create_dir_all(self.0.join("kernels")).unwrap();
        let digest = &bundle.identity.manifest_digest().value;
        self.write(&format!("kernels/{digest}.tar"), &bundle.archive);
        self.write(
            &format!("kernels/{digest}.signature.json"),
            kernel_signature_document(&bundle.signature).expect("signature"),
        );
        self.write(
            &format!("kernels/{digest}.evidence.json"),
            qualification_evidence_document(&evidence).expect("evidence"),
        );
        let public: String = bundle
            .public_key
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.write(
            "trust.yaml",
            format!(
                "schema: magnetar-component-trust\nschema_version: 1\ntrusted_publisher_keys:\n  \
                 {}:\n    public_key: {public}\n    publisher:\n      name: acme\n",
                bundle.signature.key_id
            ),
        );
        self.write("tuning.json", self.document(digest).to_string());
    }

    fn document(&self, digest: &str) -> Value {
        json!({
            "model": "model",
            "kernels": "kernels",
            "candidates": [format!("sha256:{digest}")],
            "trust_store": "trust.yaml",
            "publisher": "acme",
            "suite": SUITE_VERSION,
            "profile": {"name": "baseline-correctness", "version": 1},
            "prompts": ["hi there"],
            "max_tokens": 4,
            "idle_seconds": 0
        })
    }

    fn tuning(&self) -> Result<Arc<KernelTuning>, String> {
        KernelTuning::read(self.0.join("tuning.json").to_str().unwrap())
    }

    /// `tuning.json` with one field changed.
    fn with(&self, field: &str, value: Value) -> Result<Arc<KernelTuning>, String> {
        let path = self.0.join("tuning.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let mut document: Value = serde_json::from_str(&text).unwrap();
        document[field] = value;
        self.write("tuning.json", document.to_string());
        let read = self.tuning();
        self.write("tuning.json", text);
        read
    }

    /// One at a time: what a tuning allows holds for the whole process, and the
    /// tests allow different things.
    pub(super) fn load(&self, tuning: Option<&KernelTuning>) -> Checkpoint {
        static LOADS: Mutex<()> = Mutex::new(());
        let _alone = LOADS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Checkpoint::load(&self.0.join("model"), || Ok(provider()), tuning, 1).expect("it loads")
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Queues a greedy request for eight tokens.
fn ask(queue: &jobs::Sender<Job>) -> StreamReceiver {
    let (events, received) = mpsc::unbounded_channel();
    let request = CheckpointRequest {
        prompt: PromptInput::PlainText("hi there".into()),
        parameters: GenerationParameters::greedy(),
        max_tokens: Some(8),
        stop: Vec::new(),
    };
    let claim = Claim::unmanaged();
    let job = Job {
        request,
        profile: QosProfile::Interactive,
        events,
        claim,
    };
    assert!(queue.send(job).is_ok(), "the model is there");
    received
}

fn text(mut received: StreamReceiver) -> String {
    let mut text = String::new();
    while let Some(event) = received.blocking_recv() {
        match event.unwrap_or_else(|error| panic!("{}", error.message)) {
            StreamItem::Text(piece) => text.push_str(&piece),
            StreamItem::Finished(_) => return text,
        }
    }
    panic!("the answer has no end")
}

#[test]
fn a_campaign_runs_between_requests_and_ends() {
    let files = Files::new();
    let tuning = files.tuning().expect("a tuning");
    let mut untuned = files.load(None);
    assert!(untuned.tuning.is_none());
    let (queue, jobs) = jobs::channel();
    let answer = ask(&queue);
    drop(queue);
    untuned.answer(&jobs);
    let expected = text(answer);
    assert!(!expected.is_empty());

    let mut checkpoint = files.load(Some(&tuning));
    assert!(checkpoint.tuning.is_some());
    let (queue, jobs) = jobs::channel();
    let host = std::thread::spawn(move || {
        let mut answers = Vec::new();
        for _ in 0..20 {
            answers.push(text(ask(&queue)));
            // The model has no request for a while.
            std::thread::sleep(Duration::from_millis(20));
        }
        answers
    });
    checkpoint.answer(&jobs);
    let operator = Fixture::RmsNorm.operator();
    let report = checkpoint.model.tuning_campaign_report(&operator);
    let spent = report.expect("a campaign").usage.compute_ticks;
    assert!(spent > 0, "kernels are compared between the requests");
    for answer in host.join().expect("the host") {
        assert_eq!(answer, expected, "a kernel changes no answer");
    }
    // Whatever is left to compare once the requests are over.
    while let Some(tuning) = &mut checkpoint.tuning {
        if !tuning.step(&mut checkpoint.model) {
            checkpoint.tuning = None;
        }
    }
    let report = checkpoint.model.tuning_campaign_report(&operator);
    let report = report.expect("a campaign");
    // The timings of this CPU mean nothing, so neither does the decision, nor
    // the last check of a candidate found faster. A failure would have ended
    // it with `Ended`.
    assert!(
        matches!(
            report.phase,
            CampaignPhase::Completed
                | CampaignPhase::AwaitingOperator { .. }
                | CampaignPhase::Stopped(StopReason::CanaryTailRegression { .. })
        ),
        "{:?}",
        report.phase
    );
    assert!(report.usage.candidate_evaluations > 0);
    checkpoint.model.unload().expect("unloads");
}

#[test]
fn a_model_whose_kernels_are_refused_still_answers() {
    let files = Files::new();
    let tuning = files
        .with("publisher", json!("another"))
        .expect("well formed");
    let mut checkpoint = files.load(Some(&tuning));
    assert!(checkpoint.tuning.is_none(), "no permission for this one");
    let (queue, jobs) = jobs::channel();
    let answer = ask(&queue);
    drop(queue);
    checkpoint.answer(&jobs);
    assert!(!text(answer).is_empty());
}

#[test]
fn a_model_unloads_in_the_middle_of_a_campaign() {
    let files = Files::new();
    let tuning = files.tuning().expect("a tuning");
    let mut checkpoint = files.load(Some(&tuning));
    for _ in 0..3 {
        let tuning = checkpoint.tuning.as_mut().expect("a campaign");
        assert!(tuning.step(&mut checkpoint.model), "it is not over");
    }
    let (_, no_request) = jobs::channel();
    assert!(checkpoint.serve(no_request).is_ok());
}

#[test]
fn a_tuning_that_would_never_run_is_refused() {
    let files = Files::new();
    let check = |tuning: Arc<KernelTuning>, provider: &dyn Provider| {
        let config = ServerConfig {
            model_dir: Some(files.0.clone()),
            kernel_tuning: Some(tuning),
            ..ServerConfig::default()
        };
        check_kernel_tuning(&config, provider)
    };
    let tuning = files.tuning().expect("a tuning");
    assert_eq!(check(tuning.clone(), provider().as_ref()), Ok(()));
    assert_eq!(
        check(tuning, &NativeCpuProvider::new()),
        Err("this device takes no kernel but its own".into())
    );
    for absent in ["modle", "../model", "kernels"] {
        let tuning = files.with("model", json!(absent)).expect("well formed");
        assert_eq!(
            check(tuning, provider().as_ref()),
            Err(format!("no checkpoint '{absent}' in the model directory"))
        );
    }
}

#[test]
fn a_file_that_says_too_little_or_too_much_is_refused() {
    let files = Files::new();
    let digest = |digit: &str| format!("sha256:{}", digit.repeat(64));
    for (field, value, reason) in [
        ("candidates", json!([]), "at least one"),
        ("candidates", json!(["sha256:ab"]), "64 lowercase hex"),
        ("candidates", json!([digest("0")]), ".signature.json"),
        ("kernels", json!("../kernels"), "without '..'"),
        ("trust_store", json!("absent.yaml"), "absent.yaml"),
        ("trust_store", json!("tuning.json"), "tuning.json"),
        ("prompts", json!([]), "at least one"),
        ("max_tokens", json!(1), "at least 2"),
        ("budget", json!({"compute_seconds": 0}), "budget"),
        ("budget", json!({"seconds": 1}), "unknown field `seconds`"),
        ("model", Value::Null, "invalid type"),
        ("pairs", json!(5), "unknown field `pairs`"),
    ] {
        match files.with(field, value.clone()) {
            Err(error) => assert!(error.contains(reason), "{field}: {error}"),
            Ok(_) => panic!("{field} = {value} was read"),
        }
    }
}

/// An answer and the time it took.
#[cfg(feature = "cuda")]
fn timed(queue: &jobs::Sender<Job>) -> (String, Duration) {
    let started = std::time::Instant::now();
    (text(ask(queue)), started.elapsed())
}

/// A kernel compiled from source, qualified and tuned on the first GPU, for the
/// Qwen checkpoint in `MAGNETAR_TEST_CHECKPOINT`. It does what the built-in one
/// does, so no gain is expected.
#[cfg(feature = "cuda")]
#[test]
#[ignore = "needs an NVIDIA GPU, NVRTC and MAGNETAR_TEST_CHECKPOINT"]
fn a_kernel_is_tuned_on_a_gpu() {
    use magnetar_kernel_bundle_fixture::bench::qualify;
    use magnetar_kernel_bundle_fixture::compile_cubin;

    const REQUESTS: usize = 40;
    let directory = std::env::var_os("MAGNETAR_TEST_CHECKPOINT").expect("a checkpoint");
    let directory = PathBuf::from(directory);
    let config = std::fs::read(directory.join("config.json")).expect("its configuration");
    let config: Value = serde_json::from_slice(&config).expect("its configuration");
    let width = config["hidden_size"].as_u64().expect("its width");
    let open = || crate::device::Device::Cuda.provider();
    let gpu = open().unwrap_or_else(|error| panic!("{}", error.message));
    let api = gpu.kernel_preparation_api().expect("it prepares kernels");
    let target = api.capability().targets.remove(0);
    let image = compile_cubin(Fixture::RmsNorm.source(), &target.architecture)
        .unwrap_or_else(|error| panic!("{error}"));
    let outcome = qualify(
        gpu.as_ref(),
        &ReferenceCpuProvider::new(),
        Fixture::RmsNorm,
        &image,
        &target,
        [1, width],
        &publisher_key(),
    )
    .outcome;
    let files = Files::new();
    std::fs::remove_dir_all(files.0.join("kernels")).unwrap();
    files.write_kernel(&Kernel {
        image: &image,
        width,
        architecture: &target.architecture,
        provider: gpu.as_ref(),
        outcome,
    });
    drop(gpu);
    let tuning = files
        .with("prompts", json!(["Write three sentences about the sea."]))
        .expect("a tuning");

    let answers = |checkpoint: &mut Checkpoint, pause: Duration| {
        let (queue, jobs) = jobs::channel();
        let host = std::thread::spawn(move || {
            let ask = |_| {
                std::thread::sleep(pause);
                timed(&queue)
            };
            (0..REQUESTS).map(ask).collect::<Vec<_>>()
        });
        checkpoint.answer(&jobs);
        let (texts, mut times): (Vec<_>, Vec<_>) =
            host.join().expect("the host").into_iter().unzip();
        times.sort();
        println!(
            "[tuning] {REQUESTS} requests: median {:?}, longest {:?}, {:?}",
            times[REQUESTS / 2],
            times[REQUESTS - 1],
            texts[0]
        );
        texts
    };
    let pause = Duration::from_millis(50);
    let mut untuned = Checkpoint::load(&directory, open, None, 1).expect("it loads");
    let expected = answers(&mut untuned, pause);
    assert!(expected.iter().all(|answer| answer == &expected[0]));
    untuned.model.unload().expect("unloads");

    let mut checkpoint = Checkpoint::load(&directory, open, Some(&tuning), 1).expect("it loads");
    assert!(checkpoint.tuning.is_some(), "the Runtime takes the kernel");
    assert_eq!(
        answers(&mut checkpoint, pause),
        expected,
        "during the tuning"
    );
    let started = std::time::Instant::now();
    while let Some(tuning) = &mut checkpoint.tuning {
        if !tuning.step(&mut checkpoint.model) {
            checkpoint.tuning = None;
        }
    }
    println!(
        "[tuning] the rest without a request: {:?}",
        started.elapsed()
    );
    assert_eq!(
        answers(&mut checkpoint, pause),
        expected,
        "after the tuning"
    );
    let operator = Fixture::RmsNorm.operator();
    let report = checkpoint.model.tuning_campaign_report(&operator);
    let report = report.expect("a campaign");
    println!("[tuning] {:?}, {:?}", report.phase, report.usage);
    let promotions = checkpoint.model.kernel_promotion_report(&operator);
    println!("[tuning] {promotions:?}");
    assert!(report.usage.candidate_evaluations > 0, "{:?}", report.phase);
    checkpoint.model.unload().expect("unloads");
}
