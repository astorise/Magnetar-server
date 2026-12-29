//! A checkpoint loaded and asked through the Runtime's API alone, as the
//! reference of what the server answers.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use magnetar_loader_huggingface::{
    HuggingFaceChatTemplateFormatter, HuggingFaceIngestor, HuggingFaceTokenizer,
    parse_tokenizer_config,
};
use magnetar_runtime::model::ModelTrustStore;
use magnetar_runtime::production_model_ingestion::{
    ProductionModelArtifactIngestor, ProductionModelSource,
};
use magnetar_runtime::{
    ChatMessage, ComponentDigest, ComponentTrustStore, EosPolicy, GenerationParameters,
    ModelArtifactSource, ProductionGenerationRequest, ProductionLoadedModel, PromptInput, Provider,
    StopConditions, TokenId, production_model_fixture, register_inference_component_artifact,
};
use serde_json::Value;

const COMPONENT: &[u8] = include_bytes!("../../fixtures/qwen-real.component.wasm");
const COMPONENT_MANIFEST: &[u8] =
    include_bytes!("../../fixtures/qwen-real.component.wasm.magnetar-component.yaml");

pub struct RuntimeApi {
    model: ProductionLoadedModel,
    chat_template: HuggingFaceChatTemplateFormatter,
    end_tokens: Vec<TokenId>,
}

impl RuntimeApi {
    pub fn load(checkpoint: &Path, provider: Arc<dyn Provider>) -> Self {
        let read = |name: &str| fs::read(checkpoint.join(name)).unwrap();
        let ingested = HuggingFaceIngestor::new()
            .ingest(&ProductionModelSource::authorized_local_bundle(
                ModelArtifactSource::LocalPath(checkpoint.into()),
                checkpoint.into(),
            ))
            .unwrap();
        let config = parse_tokenizer_config(&read("tokenizer_config.json")).unwrap();
        let architecture = ingested.manifest.architecture_config.as_ref().unwrap();
        let tokenizer = HuggingFaceTokenizer::from_bytes(
            &read("tokenizer.json"),
            Some(&config),
            "tokenizer",
            Some(architecture.vocab_size),
        )
        .unwrap();
        let mut end_tokens: Vec<TokenId> = architecture.eos_token_id.into_iter().collect();
        if checkpoint.join("generation_config.json").is_file() {
            let config: Value = serde_json::from_slice(&read("generation_config.json")).unwrap();
            let listed = config["eos_token_id"].as_array().expect("a list");
            end_tokens.extend(listed.iter().map(|id| id.as_u64().unwrap() as TokenId));
        }
        let trust =
            ModelTrustStore::default().trust_digest(ingested.manifest.id.digest.value.clone());
        let component = register_inference_component_artifact(
            COMPONENT.to_vec(),
            COMPONENT_MANIFEST.to_vec(),
            &ComponentTrustStore::default().trust_digest(ComponentDigest::sha256(COMPONENT).value),
        )
        .unwrap();
        let metadata = magnetar_runtime::tokenizer::Tokenizer::metadata(&tokenizer).clone();
        let fixture =
            production_model_fixture(ingested.manifest, metadata, Arc::new(tokenizer)).unwrap();
        let source = ingested.payload_source.as_ref();
        let model = ProductionLoadedModel::load_with_component(
            fixture,
            source,
            trust,
            provider,
            Some(component.digest),
        )
        .unwrap();
        Self {
            model,
            chat_template: HuggingFaceChatTemplateFormatter::new(
                config.chat_template_reference.unwrap(),
            )
            .unwrap(),
            end_tokens,
        }
    }

    /// The answer to one user message.
    pub fn chat(
        &mut self,
        message: &str,
        parameters: GenerationParameters,
        max_tokens: usize,
    ) -> String {
        let request = ProductionGenerationRequest {
            prompt: PromptInput::ChatMessages(vec![ChatMessage::new("user", message)]),
            parameters,
            stop_conditions: StopConditions {
                eos: EosPolicy {
                    eos_token_ids: self.end_tokens.clone(),
                    ..EosPolicy::default()
                },
                ..StopConditions::default()
            },
            max_new_tokens: Some(max_tokens),
            max_generation_millis: None,
        };
        let answer = self.model.generate(request, Some(&self.chat_template));
        answer.unwrap().text
    }
}
