use magnetar_runtime::{GenerationParameters, PromptInput};
use tokio::sync::mpsc;

use super::super::CheckpointRequest;
use super::super::tuning_tests::Files;
use super::*;

#[test]
fn a_prompt_is_cut_up_only_beside_others() {
    let mut model = Files::new().load(None).model;
    let mut chunk = |sessions| {
        let policy = serving_policy(&mut model, sessions).expect("a policy");
        policy.validate().expect("the Runtime takes it");
        assert_eq!(policy.max_active_sessions, sessions);
        policy.max_prefill_chunk_tokens
    };
    assert!(chunk(1) > 1_000_000, "no request to make room for");
    assert_eq!(chunk(2), QosProfile::INTERACTIVE_PREFILL_CHUNK_TOKENS);
}

/// The last step of a generation can carry text after its last token's.
#[test]
fn nothing_is_sent_after_a_stop_sequence() {
    let (events, mut received) = mpsc::unbounded_channel();
    let mut answer = Answer {
        events,
        claim: Claim::unmanaged(),
        filter: StopFilter::new(vec!["stop".into()]),
        stopped: false,
    };
    for text in ["before st", "op", " after"] {
        answer.push(text);
    }
    drop(answer);
    let mut sent = String::new();
    while let Ok(Ok(StreamItem::Text(text))) = received.try_recv() {
        sent.push_str(&text);
    }
    assert_eq!(sent, "before ");
}

/// Answers the requests of `jobs`, all there before the first step.
fn answered(
    jobs: impl IntoIterator<Item = (QosProfile, GenerationParameters, usize)>,
) -> Vec<Result<Finished, String>> {
    let mut checkpoint = Files::new().load(None);
    let (events, mut received) = mpsc::unbounded_channel();
    let (queue, waiting) = jobs::channel();
    for (profile, parameters, max_tokens) in jobs {
        let request = CheckpointRequest {
            prompt: PromptInput::PlainText("hi there".into()),
            parameters,
            max_tokens: Some(max_tokens),
            stop: Vec::new(),
        };
        let job = Job {
            request,
            profile,
            events: events.clone(),
            claim: Claim::unmanaged(),
        };
        assert!(queue.send(job).is_ok(), "the model is there");
    }
    drop((events, queue));
    checkpoint.answer(&waiting);
    let mut ends = Vec::new();
    while let Ok(event) = received.try_recv() {
        match event {
            Ok(StreamItem::Finished(finished)) => ends.push(Ok(finished)),
            Ok(_) => {}
            Err(error) => ends.push(Err(error.message)),
        }
    }
    ends
}

/// Of the requests that wait, the one that streams goes first.
#[test]
fn a_streamed_request_goes_before_one_that_is_not() {
    let greedy = GenerationParameters::greedy;
    let ends = answered([
        (QosProfile::Batch, greedy(), 3),
        (QosProfile::Interactive, greedy(), 5),
    ]);
    let lengths: Vec<_> = ends
        .into_iter()
        .map(|end| end.expect("an answer").completion_tokens)
        .collect();
    assert_eq!(lengths, [5, 3]);
}

/// Its client hears why, and the next request is answered.
#[test]
fn a_request_that_the_runtime_refuses_is_told_so() {
    let greedy = GenerationParameters::greedy();
    let wrong = GenerationParameters {
        temperature: -1.0,
        ..greedy.clone()
    };
    let ends = answered([
        (QosProfile::Batch, wrong, 3),
        (QosProfile::Batch, greedy, 3),
    ]);
    let [Err(reason), Ok(_)] = &ends[..] else {
        panic!("one refusal, then one answer");
    };
    assert!(reason.contains("temperature"), "{reason}");
}
