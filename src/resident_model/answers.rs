//! The requests of one model, answered together.

use std::collections::BTreeMap;
use std::sync::mpsc as jobs;

use magnetar_runtime::generation::GenerationDiagnosticKind;
use magnetar_runtime::serving_loop::{QosProfile, ServingPolicy, ServingSessionId};
use magnetar_runtime::{
    ChatTemplateFormatter, EosPolicy, FinishReason, GenerationResult, GenerationStreamEvent,
    InferenceApiError, ProductionGenerationRequest, ProductionLoadedModel, ProductionServing,
    ServedEvent, ServedUpdate, StopConditions, TokenId,
};

use super::{
    Checkpoint, DEFAULT_MAX_TOKENS, Drafts, Finished, Job, StopFilter, StreamItem, StreamSender,
};
use crate::error::ApiError;
use crate::model_manager::Claim;

/// How at most `sessions` requests share `model`. The others wait.
pub(super) fn serving_policy(
    model: &mut ProductionLoadedModel,
    sessions: usize,
) -> Result<ServingPolicy, ApiError> {
    const CHUNK: usize = QosProfile::INTERACTIVE_PREFILL_CHUNK_TOKENS;
    // The Runtime adds two of these up.
    const NO_LIMIT: usize = usize::MAX / 2;
    // Cutting a prompt up only serves the requests beside it.
    let chunk = if sessions > 1
        && model
            .splits_prompts(CHUNK)
            .map_err(ApiError::from_inference_error)?
    {
        CHUNK
    } else {
        NO_LIMIT / 2
    };
    Ok(ServingPolicy {
        max_step_tokens: 2 * chunk,
        max_prefill_chunk_tokens: chunk,
        max_active_sessions: sessions,
        // Not counted in tokens: the device refuses what does not fit, and a
        // request refused beside others waits for one of them to end.
        kv_capacity_tokens: NO_LIMIT,
        // Each step's tokens are taken at once.
        stream_capacity: 1,
        stall_budget_steps: 1,
        aging_steps_per_level: QosProfile::BATCH_AGING_STEPS_PER_LEVEL,
        prefill_time_budget_micros: None,
        prefill_token_cost_micros: 0,
    })
}

/// A request that waits for its turn or is being answered.
struct Answer {
    events: StreamSender,
    claim: Claim,
    filter: StopFilter,
    /// A stop sequence ended the text.
    stopped: bool,
}

impl Answer {
    /// Sends what `text` settles. The filter lets nothing pass after a stop
    /// sequence.
    fn push(&mut self, text: &str) {
        self.stopped = self.filter.push(text, &mut send_to(&self.events));
    }

    /// Ends the answer as the Runtime ended its session.
    fn end(self, result: Result<GenerationResult, InferenceApiError>) {
        let last = result
            .map_err(ApiError::from_inference_error)
            .and_then(|result| {
                for diagnostic in &result.output.diagnostics {
                    if diagnostic.kind == GenerationDiagnosticKind::SpeculationUnsupported {
                        tracing::info!(reason = %diagnostic.message, "answered without guesses");
                    }
                }
                if let Some(session) = &result.session {
                    self.claim.answered_in(session, self.events.is_closed());
                }
                if !self.stopped {
                    self.filter.finish(&mut send_to(&self.events));
                }
                finished(&result, self.stopped)
            });
        // Before the last event: a client that has it may unload the model.
        drop(self.claim);
        let _ = self.events.send(last.map(StreamItem::Finished));
    }
}

/// A client that left gets nothing.
fn send_to(events: &StreamSender) -> impl FnMut(String) {
    |text| {
        let _ = events.send(Ok(StreamItem::Text(text)));
    }
}

fn finished(result: &GenerationResult, stopped: bool) -> Result<Finished, ApiError> {
    let reason = match result.output.finish_reason {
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
    Ok(Finished {
        reason,
        prompt_tokens: result.output.usage.prompt_tokens,
        completion_tokens: result.output.usage.generated_tokens,
        drafts: result.output.usage.speculation.map(|stats| Drafts {
            accepted: stats.accepted_tokens,
            rejected: stats.drafted_tokens - stats.accepted_tokens,
        }),
    })
}

/// The requests that a [`Checkpoint`] answers until none is left.
struct Answers<'a> {
    serving: ProductionServing<'a>,
    template: Option<&'a dyn ChatTemplateFormatter>,
    end_tokens: &'a [TokenId],
    going: BTreeMap<ServingSessionId, Answer>,
}

impl Checkpoint {
    /// Answers `first` and the requests that come before the model has none.
    pub(super) fn answer_together(&mut self, first: Job, queue: &jobs::Receiver<Job>) {
        let mut answers = Answers {
            serving: self
                .model
                .serve(self.policy)
                .expect("the policy is one of `serving_policy`"),
            template: self
                .chat_template
                .as_ref()
                .map(|template| template as &dyn ChatTemplateFormatter),
            end_tokens: &self.end_tokens,
            going: BTreeMap::new(),
        };
        answers.begin(first);
        loop {
            for job in queue.try_iter() {
                answers.begin(job);
            }
            answers.leave();
            if answers.going.is_empty() {
                return;
            }
            magnetar_runtime::span("answer", || answers.step());
        }
    }
}

impl Answers<'_> {
    fn begin(&mut self, job: Job) {
        let Job {
            request,
            profile,
            events,
            claim,
        } = job;
        let submitted = self.serving.submit(
            ProductionGenerationRequest {
                prompt: request.prompt,
                parameters: request.parameters,
                stop_conditions: StopConditions {
                    eos: EosPolicy {
                        eos_token_ids: self.end_tokens.to_vec(),
                        ..EosPolicy::default()
                    },
                    ..StopConditions::default()
                },
                max_new_tokens: Some(request.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS)),
                max_generation_millis: None,
            },
            self.template,
            profile,
        );
        let answer = Answer {
            events,
            claim,
            filter: StopFilter::new(request.stop),
            stopped: false,
        };
        match submitted {
            Ok(session) => {
                self.going.insert(session, answer);
            }
            Err(error) => answer.end(Err(error)),
        }
    }

    /// Ends the requests whose client left.
    fn leave(&mut self) {
        for (session, answer) in self
            .going
            .extract_if(.., |_, answer| answer.events.is_closed())
        {
            if let Some(result) = self.serving.cancel(session) {
                answer.end(result);
            }
        }
    }

    /// Gives each request its next token, or its next piece of prompt.
    fn step(&mut self) {
        for ServedEvent { session, update } in self.serving.step() {
            match update {
                ServedUpdate::Stream(
                    GenerationStreamEvent::Token { text_delta, .. }
                    | GenerationStreamEvent::Finished { text_delta, .. },
                ) => {
                    let Some(text) = text_delta else { continue };
                    let Some(answer) = self.going.get_mut(&session) else {
                        continue;
                    };
                    answer.push(&text);
                    // Nothing to cancel when its last event is in this step.
                    if answer.stopped
                        && let Some(result) = self.serving.cancel(session)
                        && let Some(answer) = self.going.remove(&session)
                    {
                        answer.end(result);
                    }
                }
                ServedUpdate::Ended(result) => {
                    if let Some(answer) = self.going.remove(&session) {
                        answer.end(*result);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
