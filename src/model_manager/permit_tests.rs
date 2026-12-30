//! The admission permit of a request whose handler future is dropped while its
//! worker still runs: the permit belongs to the worker, not to the handler.

use std::sync::mpsc;

use axum::http::StatusCode;

use super::*;

fn text_turn(prompt: &str) -> TurnRequest {
    TurnRequest {
        prompt: TurnPrompt::Text(prompt.to_string()),
        max_tokens: None,
        temperature: None,
        top_p: None,
        seed: None,
        stop: Vec::new(),
        constraint: None,
    }
}

#[tokio::test]
async fn dropped_handler_future_keeps_permit_until_worker_ends() {
    let config = ServerConfig {
        max_concurrent_requests: Some(1),
        ..ServerConfig::default()
    };
    let manager = ModelManager::new(config);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();
    *manager.fixture_gate.lock().unwrap() = Some(FixtureGate {
        entered: entered_tx,
        release: release_rx,
        finished: finished_tx,
    });

    let mut handler = tokio::spawn({
        let manager = Arc::clone(&manager);
        async move {
            manager
                .generate(FIXTURE_MODEL, text_turn("hello"))
                .await
                .map(|_| ())
                .map_err(|err| err.status)
        }
    });

    // The worker reports that it entered the gate. A dropped sender ends the
    // wait at once, and a handler that ends first fails the test at once.
    let entered = tokio::task::spawn_blocking(move || entered_rx.recv());
    tokio::select! {
        entered = entered => assert!(
            entered.unwrap().is_ok(),
            "the gate's sender was dropped before the worker entered it"
        ),
        result = &mut handler => panic!(
            "the request ended before its worker entered the gate: {result:?}"
        ),
    }

    // The handler future is dropped mid-await while the worker is held.
    handler.abort();
    assert!(handler.await.unwrap_err().is_cancelled());

    // The worker still holds the only permit: the next request is refused.
    let refused = manager.generate(FIXTURE_MODEL, text_turn("hi")).await;
    assert_eq!(
        refused.err().map(|err| err.status),
        Some(StatusCode::TOO_MANY_REQUESTS),
        "the permit was released with the handler future"
    );

    // Release the worker. It ends after its claim is dropped, which signals
    // `finished`; then the permit is free again.
    release_tx
        .send(())
        .expect("the worker left the gate before it was released");
    let finished = tokio::task::spawn_blocking(move || finished_rx.recv())
        .await
        .unwrap();
    assert!(finished.is_ok(), "the worker never reported its end");
    let again = manager.generate(FIXTURE_MODEL, text_turn("hi again")).await;
    assert!(
        again.is_ok(),
        "the permit was not freed when the worker ended"
    );
}
