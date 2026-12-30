//! Service tests of checkpoints served from `--model-dir`
//! (`serve-resident-checkpoints`): a complete Hugging Face checkpoint, tiny
//! and with made-up weights, on the CPU Provider. They prove the serving
//! path, not the quality or the speed of a real model.

#[path = "support/runtime_api.rs"]
mod runtime_api;
mod support;

use clap::ValueEnum as _;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use magnetar_runtime::GenerationParameters;
use magnetar_server::build_router;
use magnetar_server::config::ServerConfig;
use magnetar_server::device::Device;
use magnetar_server::model_manager::ModelManager;
use runtime_api::RuntimeApi;
use serde_json::{Value, json};
use support::{VOCABULARY, write_checkpoint};
use tower::ServiceExt;

const MODEL: &str = "tiny-qwen2";

/// A model directory, removed with the value.
struct ModelDir(PathBuf);

impl ModelDir {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "magnetar-server-{name}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let dir = Self(root);
        write_checkpoint(&dir.checkpoint());
        dir
    }

    fn checkpoint(&self) -> PathBuf {
        self.0.join(MODEL)
    }

    fn app(&self) -> Router {
        self.app_answering(1)
    }

    /// A server that advances `sessions` requests of a checkpoint together.
    fn app_answering(&self, sessions: usize) -> Router {
        self.app_with(sessions, 0)
    }

    /// The same, which guesses up to `drafts` tokens at a time.
    fn app_with(&self, sessions: usize, drafts: usize) -> Router {
        build_router(ModelManager::new(ServerConfig {
            model_dir: Some(self.0.clone()),
            device: device(),
            max_active_sessions: sessions,
            max_draft_tokens: drafts,
            ..ServerConfig::default()
        }))
    }
}

/// The device of `MAGNETAR_TEST_DEVICE`, as `--device` reads it, or the CPU.
fn device() -> Device {
    std::env::var("MAGNETAR_TEST_DEVICE").map_or(Device::Cpu, |name| {
        Device::from_str(&name, false).expect("a device of this build")
    })
}

impl Drop for ModelDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn request(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn merge(into: &mut Value, from: Value) {
    let Value::Object(from) = from else {
        panic!("not an object: {from}");
    };
    into.as_object_mut().unwrap().extend(from);
}

fn chat_body(options: Value) -> Value {
    let mut body = json!({"model": MODEL, "messages": [{"role": "user", "content": "hi"}]});
    merge(&mut body, options);
    body
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn chat(app: &Router, options: Value) -> (StatusCode, Value) {
    send(app, request("/v1/chat/completions", chat_body(options))).await
}

fn text_of(completion: &Value) -> &str {
    completion["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_else(|| panic!("no text in {completion}"))
}

async fn get(app: &Router, path: &str) -> Value {
    send(app, Request::get(path).body(Body::empty()).unwrap())
        .await
        .1
}

async fn status_of(app: &Router, model: &str) -> Option<Value> {
    get(app, "/api/models/status").await["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == model)
        .cloned()
}

/// Polls `/api/system` until `predicate` holds.
async fn wait_for_system(app: &Router, predicate: impl Fn(&Value) -> bool, what: &str) -> Value {
    for _ in 0..600 {
        let system = get(app, "/api/system").await;
        if predicate(&system) {
            return system;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

/// Opens a chat stream and returns its body and session id.
async fn stream(app: &Router, options: Value) -> (Body, String) {
    let mut options = options;
    options["stream"] = true.into();
    let response = app
        .clone()
        .oneshot(request("/v1/chat/completions", chat_body(options)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let session_id = response.headers()["x-magnetar-session-id"]
        .to_str()
        .unwrap()
        .to_string();
    (response.into_body(), session_id)
}

fn events_of(sse: &str) -> Vec<Value> {
    sse.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|data| *data != "[DONE]")
        .map(|data| serde_json::from_str(data).unwrap())
        .collect()
}

/// The checkpoint is read once: later requests answer without its files.
#[tokio::test(flavor = "multi_thread")]
async fn a_loaded_checkpoint_answers_without_its_files() {
    let dir = ModelDir::new("resident");
    let app = dir.app();
    let listed = status_of(&app, MODEL).await.expect("listed before loading");
    assert_eq!(listed["provider"], device().provider_id());
    assert_eq!(listed["loaded"], false);

    let (status, body) = send(&app, request("/api/models/load", json!({"model": MODEL}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["loaded"], true);
    fs::remove_dir_all(dir.checkpoint()).unwrap();

    let (status, first) = chat(&app, json!({"max_tokens": 5})).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(!text_of(&first).is_empty());
    assert_eq!(first["choices"][0]["finish_reason"], "length");
    // Token counts of the model's own tokenizer: "hi" is one token.
    assert_eq!(first["usage"]["prompt_tokens"], 1);
    assert_eq!(first["usage"]["completion_tokens"], 5);

    let (_, second) = chat(&app, json!({"max_tokens": 5})).await;
    assert_eq!(text_of(&second), text_of(&first));

    let embedding = json!({"model": MODEL, "input": "hi"});
    let (status, body) = send(&app, request("/v1/embeddings", embedding)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "embeddings_unsupported");

    let (status, body) = send(&app, request("/api/models/unload", json!({"model": MODEL}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(status_of(&app, MODEL).await.is_none(), "its files are gone");
    let (status, body) = chat(&app, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

/// An operator is told whether the answers of a checkpoint share a computation,
/// and why when they do not.
#[tokio::test(flavor = "multi_thread")]
async fn a_loaded_checkpoint_says_whether_its_answers_share_passes() {
    for (sessions, expected) in [
        (3, json!({"answers": 3})),
        (
            1,
            json!({"answers": 1, "alone_because": "the server answers one request at a time"}),
        ),
    ] {
        let dir = ModelDir::new(&format!("passes-{sessions}"));
        let app = dir.app_answering(sessions);
        let before = status_of(&app, MODEL).await.expect("listed");
        assert!(before.get("decode_passes").is_none(), "{before}");
        send(&app, request("/api/models/load", json!({"model": MODEL}))).await;
        let after = status_of(&app, MODEL).await.expect("loaded");
        assert_eq!(after["decode_passes"], expected);
    }
}

/// A request loads the checkpoint it names, once for several requests.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_requests_load_the_checkpoint_once_and_all_answer() {
    let dir = ModelDir::new("concurrent");
    let app = dir.app();
    let requests: Vec<_> = (0..4)
        .map(|_| {
            let app = app.clone();
            tokio::spawn(async move { chat(&app, json!({"max_tokens": 5})).await })
        })
        .collect();
    let mut texts = Vec::new();
    for request in requests {
        let (status, body) = request.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
        texts.push(text_of(&body).to_string());
    }
    texts.dedup();
    assert_eq!(texts.len(), 1, "one model, one greedy answer: {texts:?}");
    let system = get(&app, "/api/system").await;
    assert_eq!(system["loaded_models"], 1);
    assert_eq!(system["active_requests"], 0);
}

/// A stream sends the text piece by piece, and it is the plain answer's.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_sends_the_text_in_pieces() {
    let dir = ModelDir::new("stream");
    let app = dir.app();
    let (_, whole) = chat(&app, json!({"max_tokens": 6})).await;
    let (body, session_id) = stream(&app, json!({"max_tokens": 6})).await;
    assert!(!session_id.is_empty());
    let bytes = body.collect().await.unwrap().to_bytes();
    let sse = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(sse.trim_end().ends_with("data: [DONE]"), "{sse}");
    let events = events_of(&sse);
    let pieces: Vec<_> = events
        .iter()
        .filter_map(|event| event["choices"][0]["delta"]["content"].as_str())
        .collect();
    // At most one per token: a special token has no text.
    assert!((2..=6).contains(&pieces.len()), "{pieces:?}");
    assert_eq!(pieces.concat(), text_of(&whole));
    assert_eq!(
        events.last().unwrap()["choices"][0]["finish_reason"],
        "length"
    );
}

/// The model's first two tokens are made the two bytes of `é`: they are sent
/// as one character, and the first one alone as a replacement character.
#[tokio::test(flavor = "multi_thread")]
async fn a_character_of_several_tokens_is_sent_whole() {
    let dir = ModelDir::new("character");
    let app = dir.app();
    let pieces = pieces_of(&app, 2).await;
    let [first, second] = &pieces[..] else {
        panic!("one piece per token: {pieces:?}");
    };
    assert!(first != second && ![first, second].contains(&&"hi".to_string()));

    let path = dir.checkpoint().join("tokenizer.json");
    let mut tokenizer: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let vocabulary = tokenizer["model"]["vocab"].as_object_mut().unwrap();
    for (token, byte) in [(first, "<0xC3>"), (second, "<0xA9>")] {
        let id = vocabulary.remove(token).unwrap();
        vocabulary.insert(byte.into(), id);
    }
    tokenizer["decoder"] = json!({"type": "ByteFallback"});
    fs::write(path, tokenizer.to_string()).unwrap();
    send(&app, request("/api/models/unload", json!({"model": MODEL}))).await;

    assert_eq!(pieces_of(&app, 2).await, ["é"]);
    assert_eq!(pieces_of(&app, 1).await, ["\u{FFFD}"]);
    let (_, whole) = chat(&app, json!({"max_tokens": 2})).await;
    assert_eq!(text_of(&whole), "é");
}

/// The pieces of text of a streamed answer.
async fn pieces_of(app: &Router, max_tokens: usize) -> Vec<String> {
    let (body, _) = stream(app, json!({"max_tokens": max_tokens})).await;
    let bytes = body.collect().await.unwrap().to_bytes();
    events_of(std::str::from_utf8(&bytes).unwrap())
        .iter()
        .filter_map(|event| event["choices"][0]["delta"]["content"].as_str())
        .map(str::to_string)
        .collect()
}

/// A client that leaves stops its generation, and the model answers the next
/// request.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_stops_its_generation() {
    let dir = ModelDir::new("leaves");
    let app = dir.app();
    let (mut body, session_id) = stream(&app, json!({"max_tokens": 1_000_000})).await;
    body.frame().await.expect("a first event").unwrap();
    assert_eq!(status_of(&app, MODEL).await.unwrap()["active_requests"], 1);
    let (status, busy) = send(&app, request("/api/models/unload", json!({"model": MODEL}))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{busy}");
    drop(body);
    let system = wait_for_system(
        &app,
        |system| system["active_requests"] == 0 && system["cancelled_requests"] == 1,
        "the generation to stop",
    )
    .await;
    assert_eq!(system["cancelled_session_ids"][0], session_id.as_str());

    // The same for a plain request whose connection closes.
    let plain = tokio::spawn({
        let app = app.clone();
        async move { chat(&app, json!({"max_tokens": 1_000_000})).await }
    });
    wait_for_system(
        &app,
        |system| system["active_requests"] == 1,
        "the plain request",
    )
    .await;
    plain.abort();
    wait_for_system(
        &app,
        |system| system["active_requests"] == 0,
        "the plain request to stop",
    )
    .await;
    let (status, body) = chat(&app, json!({"max_tokens": 2})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// A request that waits for its turn is given up with its client.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_before_its_turn_is_forgotten() {
    let dir = ModelDir::new("leaves-early");
    let app = dir.app();
    let endless = json!({"max_tokens": 1_000_000});
    let (mut running, _) = stream(&app, endless.clone()).await;
    running.frame().await.expect("a first event").unwrap();
    let (waiting, session_id) = stream(&app, endless).await;
    let active = |count: u64| move |system: &Value| system["active_requests"] == count;
    wait_for_system(&app, active(2), "both requests").await;
    drop(waiting);
    let gone = json!([session_id]);
    wait_for_system(
        &app,
        |system| active(1)(system) && system["cancelled_session_ids"] == gone,
        "the waiting one to go",
    )
    .await;
    running.frame().await.expect("the other goes on").unwrap();
    drop(running);
    let system = wait_for_system(&app, active(0), "the other to stop").await;
    let answered = system["recent_generations"].as_array().unwrap().len();
    assert_eq!(answered, 1, "no session for the one that never ran");
}

/// With several requests answered together, one that comes during a long answer
/// gets the answer it gets alone, before the long one ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_answered_beside_a_long_one() {
    let dir = ModelDir::new("beside");
    let app = dir.app_answering(2);
    let (_, whole) = chat(&app, json!({"max_tokens": 12})).await;
    let middle = text_of(&whole).len() / 2;
    let stop = &text_of(&whole)[middle..middle + 3];
    let requests = [
        json!({"max_tokens": 12}),
        json!({"max_tokens": 12, "stop": stop}),
        json!({"max_tokens": 12, "temperature": 1.5, "seed": 7}),
        json!({"max_tokens": 8, "regex": "[a-d]"}),
        json!({"max_tokens": 0}),
    ];
    let mut alone = Vec::new();
    for options in &requests {
        alone.push(chat(&app, options.clone()).await);
    }

    let (mut long, _) = stream(&app, json!({"max_tokens": 1_000_000})).await;
    long.frame().await.expect("a first event").unwrap();
    for (options, (status, alone)) in requests.iter().zip(&alone) {
        let (beside_status, beside) = chat(&app, options.clone()).await;
        assert_eq!(beside_status, *status, "{options}: {beside}");
        for field in ["message", "finish_reason"] {
            let of = |answer: &Value| answer["choices"][0][field].clone();
            assert_eq!(of(&beside), of(alone), "{options}");
        }
        assert_eq!(beside["usage"], alone["usage"], "{options}");
        let system = get(&app, "/api/system").await;
        assert_eq!(system["active_requests"], 1, "the long one goes on");
    }
    long.frame().await.expect("the long one goes on").unwrap();
    drop(long);
}

/// Guessing the next tokens changes no answer, streamed or not, alone or beside
/// others. The answer says how many guesses were right. A constrained answer is
/// not guessed.
#[tokio::test(flavor = "multi_thread")]
async fn guessed_tokens_change_no_answer() {
    let dir = ModelDir::new("guesses");
    let plain = dir.app();
    let guessing = dir.app_with(4, 7);
    let (_, whole) = chat(&plain, json!({"max_tokens": 60})).await;
    // Long enough to end where guesses are right.
    let stop = &text_of(&whole)[10..40];
    let guessed = [
        json!({"max_tokens": 60}),
        json!({"max_tokens": 60, "stop": stop}),
        json!({"max_tokens": 60, "temperature": 0.01, "seed": 7}),
    ];
    let mut alone = Vec::new();
    for options in &guessed {
        let (_, expected) = chat(&plain, options.clone()).await;
        assert!(expected["usage"]["completion_tokens_details"].is_null());
        let (status, answer) = chat(&guessing, options.clone()).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["choices"], expected["choices"], "{options}");
        let mut usage = answer["usage"].clone();
        let details = usage["completion_tokens_details"].take();
        let accepted = details["accepted_prediction_tokens"].as_u64().unwrap();
        let tokens = usage["completion_tokens"].as_u64().unwrap();
        assert!((1..tokens).contains(&accepted), "{options}: {answer}");
        assert!(details["rejected_prediction_tokens"].is_u64(), "{answer}");
        alone.push(expected);
    }
    let constrained = json!({"max_tokens": 8, "regex": "[a-d]"});
    let (_, expected) = chat(&plain, constrained.clone()).await;
    let (status, answer) = chat(&guessing, constrained).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["choices"], expected["choices"]);
    assert!(answer["usage"]["completion_tokens_details"].is_null());

    let together = futures_util::future::join_all(
        (guessed.iter()).map(|options| chat(&guessing, options.clone())),
    );
    for ((_, answer), expected) in together.await.iter().zip(&alone) {
        assert_eq!(answer["choices"], expected["choices"]);
    }
    let (body, _) = stream(&guessing, json!({"max_tokens": 60})).await;
    let bytes = body.collect().await.unwrap().to_bytes();
    let text: String = events_of(std::str::from_utf8(&bytes).unwrap())
        .iter()
        .filter_map(|event| event["choices"][0]["delta"]["content"].as_str())
        .collect();
    assert_eq!(text, text_of(&whole));
}

/// A prompt cut into pieces, for the requests beside it, gets the same answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_prompt_gets_the_same_answer_in_pieces() {
    let dir = ModelDir::new("pieces");
    let path = dir.checkpoint().join("tokenizer.json");
    let mut tokenizer: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    tokenizer["pre_tokenizer"] = json!({"type": "WhitespaceSplit"});
    fs::write(path, tokenizer.to_string()).unwrap();
    let prompt = ["hi a wo b c ld d"; 100].join(" ");
    let messages = json!([{"role": "user", "content": prompt}]);
    let mut answers = Vec::new();
    for sessions in [1, 2] {
        let app = dir.app_answering(sessions);
        let options = json!({"messages": messages, "max_tokens": 12});
        let (status, answer) = chat(&app, options).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["usage"]["prompt_tokens"], 700);
        answers.push(text_of(&answer).to_string());
    }
    assert_eq!(answers[0], answers[1]);
}

/// One chat request, and what it means for the Runtime API.
struct Case {
    prompt: &'static str,
    options: Value,
    parameters: GenerationParameters,
}

/// Greedy and sampled requests, half of them streamed.
fn cases(prompts: &[&'static str], max_tokens: usize) -> Vec<Case> {
    prompts
        .iter()
        .enumerate()
        .map(|(index, prompt)| {
            let mut options = json!({"max_tokens": max_tokens, "stream": index % 4 < 2});
            let mut parameters = GenerationParameters::greedy();
            if index % 2 == 1 {
                let sampled = json!({"temperature": 1.5, "top_p": 0.75, "seed": index});
                merge(&mut options, sampled);
                parameters.temperature = 1.5;
                parameters.top_p = Some(0.75);
                parameters.seed = Some(index as u64);
                parameters.greedy = false;
                parameters.sampling_enabled = true;
            }
            Case {
                prompt,
                options,
                parameters,
            }
        })
        .collect()
}

/// Each of several requests in flight gets the answer that the Runtime API
/// gives to it alone, and is attributed to a Runtime session of its own. So is
/// the one whose client leaves meanwhile. One more than the server admits is
/// refused, and gets no session.
///
/// `MAGNETAR_TEST_CHECKPOINT` names the directory of a real checkpoint to use
/// in place of the tiny one.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_requests_keep_their_answers_and_their_sessions() {
    keep_their_answers_and_their_sessions(1).await;
}

/// The same when three of them are answered together.
#[tokio::test(flavor = "multi_thread")]
async fn requests_answered_together_keep_their_answers_and_their_sessions() {
    keep_their_answers_and_their_sessions(3).await;
}

async fn keep_their_answers_and_their_sessions(together: usize) {
    let (_tiny, checkpoint, long, cases) = match std::env::var_os("MAGNETAR_TEST_CHECKPOINT") {
        Some(checkpoint) => {
            let prompts = [
                "Name three primary colours.",
                "Write a sentence about the sea.",
                "What is the capital of Japan?",
                "Tell me about your favourite animal.",
                "Count from one to ten.",
                "Invent a name for a boat.",
            ];
            (None, checkpoint.into(), 2000, cases(&prompts, 24))
        }
        None => {
            let tiny = ModelDir::new("sessions");
            let checkpoint = tiny.checkpoint();
            let prompts = ["hi", "wo", "ld", "a", "b", "c"];
            (Some(tiny), checkpoint, 1_000_000, cases(&prompts, 12))
        }
    };
    let (alone, cases) = tokio::task::spawn_blocking({
        let checkpoint = checkpoint.clone();
        move || {
            let mut api = RuntimeApi::load(&checkpoint, device().provider().unwrap());
            let answer = |case: &Case| {
                let max_tokens = case.options["max_tokens"].as_u64().unwrap() as usize;
                api.chat(case.prompt, case.parameters.clone(), max_tokens)
            };
            let answers: Vec<String> = cases.iter().map(answer).collect();
            (answers, cases)
        }
    })
    .await
    .unwrap();
    let distinct: BTreeSet<_> = alone.iter().collect();
    assert_eq!(distinct.len(), cases.len(), "tells them apart: {alone:?}");

    let all = cases.len() + 1;
    let app = build_router(ModelManager::new(ServerConfig {
        model_dir: Some(checkpoint.parent().unwrap().into()),
        device: device(),
        max_concurrent_requests: Some(all),
        max_active_sessions: together,
        ..ServerConfig::default()
    }));
    let model = checkpoint.file_name().unwrap().to_str().unwrap();
    let ask = |prompt: &str, options: &Value| {
        let messages = json!([{"role": "user", "content": prompt}]);
        let mut body = json!({"model": model, "messages": messages});
        merge(&mut body, options.clone());
        let answer = app.clone().oneshot(request("/v1/chat/completions", body));
        async move {
            let answer = answer.await.unwrap();
            assert_eq!(answer.status(), StatusCode::OK);
            let session = &answer.headers()["x-magnetar-session-id"];
            (session.to_str().unwrap().to_string(), answer.into_body())
        }
    };
    let endless = json!({"max_tokens": long, "stream": true});
    let (left, mut body) = ask(cases[0].prompt, &endless).await;
    body.frame().await.expect("a first event").unwrap();
    let mut endless = Some(body);
    let waiting: Vec<_> = cases
        .iter()
        .map(|case| {
            let answer = ask(case.prompt, &case.options);
            let streamed = case.options["stream"] == true;
            tokio::spawn(async move {
                let (session, body) = answer.await;
                let bytes = body.collect().await.unwrap().to_bytes();
                let body = std::str::from_utf8(&bytes).unwrap();
                let text = if streamed {
                    events_of(body)
                        .iter()
                        .filter_map(|event| event["choices"][0]["delta"]["content"].as_str())
                        .collect()
                } else {
                    text_of(&serde_json::from_str(body).unwrap()).to_string()
                };
                (session, text)
            })
        })
        .collect();
    // One at a time, all wait behind the endless one until its client leaves.
    // Together, it goes on until they are all answered: they run beside it.
    if together == 1 {
        wait_for_system(&app, |system| system["active_requests"] == all, "them all").await;
        let (status, refused) = chat(&app, json!({"model": model})).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{refused}");
        endless = None;
    }
    let mut sessions = vec![left.clone()];
    for (answer, alone) in waiting.into_iter().zip(alone) {
        let (session, text) = answer.await.unwrap();
        assert_eq!(text, alone);
        sessions.push(session);
    }
    drop(endless);

    // The cancellation is recorded by a task of its own, after the client left.
    let gone = json!([left]);
    let system = wait_for_system(
        &app,
        |system| system["active_requests"] == 0 && system["cancelled_session_ids"] == gone,
        "the cancellation of the client that left",
    )
    .await;
    let generations = system["recent_generations"].as_array().unwrap();
    let mut answered_in = BTreeSet::new();
    for session in &sessions {
        let mut of_it = generations
            .iter()
            .filter(|generation| generation["session_id"] == session.as_str());
        let generation = of_it.next().expect("its generation");
        assert!(of_it.next().is_none(), "{generations:?}");
        assert_eq!(generation["cancelled"], *session == left);
        let runtime = generation["runtime_session_id"].as_str().unwrap();
        // The Runtime's own form, from its process-wide counter. A random id
        // of this server would not have it.
        assert!(
            runtime
                .strip_prefix("session-")
                .is_some_and(|number| number.parse::<u64>().is_ok()),
            "not a Runtime session id: {runtime}"
        );
        answered_in.insert(runtime);
    }
    assert_eq!(answered_in.len(), all, "one each: {generations:?}");
    assert_eq!(generations.len(), all);
}

/// Thirty-three generations: the first is forgotten, and the other 32 are
/// listed in the order they ended, the latest last.
#[tokio::test(flavor = "multi_thread")]
async fn the_last_32_generations_are_listed_in_order() {
    let dir = ModelDir::new("remembered");
    let app = dir.app();
    let mut sessions = Vec::new();
    for _ in 0..33 {
        let response = app
            .clone()
            .oneshot(request(
                "/v1/chat/completions",
                chat_body(json!({"max_tokens": 1})),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        sessions.push(
            response.headers()["x-magnetar-session-id"]
                .to_str()
                .unwrap()
                .to_string(),
        );
        response.into_body().collect().await.unwrap();
    }
    let system = get(&app, "/api/system").await;
    let listed: Vec<String> = system["recent_generations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|generation| generation["session_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(listed, sessions[1..]);
}

/// A client that stops reading holds its own stream, not the model.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_does_not_block_the_model() {
    let dir = ModelDir::new("stalled");
    let app = dir.app();
    let (stalled, _) = stream(&app, json!({"max_tokens": 200})).await;
    let answer = tokio::time::timeout(
        Duration::from_secs(60),
        chat(&app, json!({"max_tokens": 2})),
    )
    .await
    .expect("the model is free although the first stream is not read");
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    drop(stalled);
}

#[tokio::test(flavor = "multi_thread")]
async fn sampling_and_stop_options_are_followed() {
    let dir = ModelDir::new("options");
    let app = dir.app();
    let (_, greedy) = chat(&app, json!({"max_tokens": 12})).await;
    let greedy = text_of(&greedy).to_string();

    let sampled = |seed: u64| {
        chat(
            &app,
            json!({"max_tokens": 12, "temperature": 1.5, "seed": seed}),
        )
    };
    let first = sampled(7).await.1;
    assert_eq!(text_of(&first), text_of(&sampled(7).await.1));
    let mut others = Vec::new();
    for seed in 8..12 {
        others.push(text_of(&sampled(seed).await.1).to_string());
    }
    assert!(
        others.iter().any(|text| text != text_of(&first)),
        "another seed gives another text: {others:?}"
    );
    let mut unseeded = Vec::new();
    for _ in 0..5 {
        let (_, body) = chat(&app, json!({"max_tokens": 12, "temperature": 1.5})).await;
        unseeded.push(text_of(&body).to_string());
    }
    unseeded.dedup();
    assert!(unseeded.len() > 1, "no seed, yet always {unseeded:?}");

    // The text ends before the stop sequence, whichever token it starts in.
    let middle = greedy.len() / 2;
    let stop = &greedy[middle..middle + 3];
    let (_, stopped) = chat(&app, json!({"max_tokens": 12, "stop": stop})).await;
    assert_eq!(
        text_of(&stopped),
        &greedy[..greedy.find(stop).unwrap()],
        "{greedy:?} stopped at {stop:?}"
    );
    assert_eq!(stopped["choices"][0]["finish_reason"], "stop");
    let computed = stopped["usage"]["completion_tokens"].as_u64();
    assert!(
        computed.is_some_and(|tokens| tokens < 12),
        "it goes on after the stop: {computed:?}"
    );

    for (options, code) in [
        (json!({"max_tokens": 0}), "invalid_max_tokens"),
        (json!({"stop": ["x", ""]}), "empty_stop"),
        (json!({"temperature": -1.0}), "invalid_parameters"),
        (json!({"top_p": -1.0}), "invalid_parameters"),
        (json!({"top_p": 1.5, "stream": true}), "invalid_parameters"),
        (
            json!({"temperature": 1.0, "top_p": 1.5}),
            "invalid_parameters",
        ),
        (
            json!({"temperature": -1.0, "stream": true}),
            "invalid_parameters",
        ),
    ] {
        let (status, body) = chat(&app, options.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{options}: {body}");
        assert_eq!(body["error"]["code"], code, "{options}");
    }
}

/// The Runtime stops at the end tokens it is given, which the checkpoint
/// states in up to three files.
#[tokio::test(flavor = "multi_thread")]
async fn a_generation_ends_at_an_end_token_of_the_checkpoint() {
    let dir = ModelDir::new("end");
    let app = dir.app();
    let (_, whole) = chat(&app, json!({"max_tokens": 12})).await;
    let text = text_of(&whole).to_string();
    // Any token the model does generate, declared as a second end token.
    let (id, token) = (2..VOCABULARY.len())
        .map(|id| (id, VOCABULARY[id]))
        .filter(|(_, token)| token.len() > 1 && text.contains(token))
        .min_by_key(|(_, token)| text.find(token))
        .expect("a token of several letters");
    fs::write(
        dir.checkpoint().join("generation_config.json"),
        json!({"eos_token_id": [1, id]}).to_string(),
    )
    .unwrap();
    send(&app, request("/api/models/unload", json!({"model": MODEL}))).await;
    let (status, ended) = chat(&app, json!({"max_tokens": 12})).await;
    assert_eq!(status, StatusCode::OK, "{ended}");
    assert_eq!(text_of(&ended), &text[..text.find(token).unwrap()]);
    assert_eq!(ended["choices"][0]["finish_reason"], "stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_constraint_binds_a_checkpoint() {
    let dir = ModelDir::new("constraint");
    let app = dir.app();
    let (status, body) = chat(&app, json!({"max_tokens": 8, "regex": "[a-d]"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        ["a", "b", "c", "d"].contains(&text_of(&body)),
        "{:?}",
        text_of(&body)
    );
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checkpoint_without_a_chat_template_only_completes() {
    let dir = ModelDir::new("template");
    let config = dir.checkpoint().join("tokenizer_config.json");
    fs::write(&config, r#"{"bos_token": "<bos>", "eos_token": "<eos>"}"#).unwrap();
    let app = dir.app();
    let (status, body) = chat(&app, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "missing_chat_template");
    let completion = json!({"model": MODEL, "prompt": "hi", "max_tokens": 3});
    let (status, body) = send(&app, request("/v1/completions", completion)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["usage"]["completion_tokens"], 3);

    // The template of recent checkpoints, in its own file.
    send(&app, request("/api/models/unload", json!({"model": MODEL}))).await;
    fs::write(
        dir.checkpoint().join("chat_template.jinja"),
        "{{ messages[0].content }}",
    )
    .unwrap();
    let (status, body) = chat(&app, json!({"max_tokens": 3})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// A checkpoint elsewhere on the machine is not served, however it is named.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_model_directory_is_served() {
    let dir = ModelDir::new("authorized");
    let elsewhere = ModelDir::new("elsewhere");
    let path = elsewhere.checkpoint();
    let from_dir = |prefix: &str| {
        let sibling = elsewhere.0.file_name().unwrap().to_str().unwrap();
        format!("{prefix}../{sibling}/{MODEL}")
    };
    let app = dir.app();
    for model in [
        path.to_str().unwrap().to_string(),
        format!("file://{}", path.display()),
        from_dir(""),
        from_dir(&format!("{MODEL}/../")),
    ] {
        let load = request("/api/models/load", json!({"model": model}));
        let (status, body) = send(&app, load).await;
        assert!(status.is_client_error(), "{model}: {status} {body}");
        let (status, body) = chat(&app, json!({"model": model})).await;
        assert!(status.is_client_error(), "{model}: {status} {body}");
    }
    let system = get(&app, "/api/system").await;
    assert_eq!(system["loaded_models"], 0);
    assert_eq!(system["recent_generations"], json!([]));
}

/// What cannot be served is refused, and nothing is kept loaded.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_checkpoint_cannot_do_is_refused() {
    let dir = ModelDir::new("refused");
    let app = dir.app();
    let embedding = json!({"model": MODEL, "input": "hi"});
    let (status, body) = send(&app, request("/v1/embeddings", embedding)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "embeddings_unsupported");

    let config = dir.checkpoint().join("config.json");
    let original = fs::read_to_string(&config).unwrap();
    for (changed, code) in [
        (
            original.replace("\"qwen2\"", "\"llama\""),
            "unsupported_architecture",
        ),
        ("{".to_string(), "artifact-invalid"),
        // The weights do not have the shapes this announces.
        (
            original.replace("\"intermediate_size\":8", "\"intermediate_size\":16"),
            "artifact-invalid",
        ),
        // The Model Component builds no graph for this one.
        (
            original.replace("\"hidden_size\":8", "\"hidden_size\":16"),
            "artifact-invalid",
        ),
    ] {
        assert_ne!(changed, original);
        fs::write(&config, &changed).unwrap();
        let (status, body) = chat(&app, json!({})).await;
        assert!(status.is_client_error(), "{changed}: {status} {body}");
        assert_eq!(body["error"]["code"], code, "{changed}: {body}");
        assert_eq!(status_of(&app, MODEL).await.unwrap()["loaded"], false);
    }
    fs::write(&config, &original).unwrap();
    let (status, body) = chat(&app, json!({"max_tokens": 2})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let system = get(&app, "/api/system").await;
    assert_eq!(system["active_requests"], 0);
}

/// Never a silent return to the CPU. Proves nothing on a machine with a GPU.
#[cfg(feature = "cuda")]
#[tokio::test(flavor = "multi_thread")]
async fn a_checkpoint_is_refused_without_the_gpu_it_was_to_run_on() {
    if Device::Cuda.provider().is_ok() {
        return;
    }
    let dir = ModelDir::new("no-gpu");
    let app = build_router(ModelManager::new(ServerConfig {
        model_dir: Some(dir.0.clone()),
        device: Device::Cuda,
        ..ServerConfig::default()
    }));
    let (status, body) = send(&app, request("/api/models/load", json!({"model": MODEL}))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["code"], "device_unavailable");
    assert_eq!(status_of(&app, MODEL).await.unwrap()["loaded"], false);
}
