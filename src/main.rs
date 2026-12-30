use std::net::SocketAddr;

use clap::Parser;
use magnetar_server::build_router;
use magnetar_server::config::ServerConfig;
use magnetar_server::model_manager::{ModelManager, check_kernel_tuning};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = ServerConfig::parse();
    // A server on another device than the one asked for, or that tunes nothing,
    // would only be noticed by its speed.
    let usable = config.device.provider().map_err(|err| err.message);
    let usable = usable.and_then(|provider| {
        check_kernel_tuning(&config, provider.as_ref())
            .map_err(|reason| format!("--kernel-tuning: {reason}"))
    });
    if let Err(reason) = usable {
        eprintln!(
            "magnetar-server cannot use {}: {reason}",
            config.device.description()
        );
        std::process::exit(1);
    }
    let addr = SocketAddr::new(config.host, config.port);
    let manager = ModelManager::new(config);
    let app = build_router(manager);

    let listener = TcpListener::bind(addr)
        .await
        .unwrap_or_else(|err| panic!("failed to bind magnetar-server on {addr}: {err}"));

    tracing::info!(%addr, "magnetar-server listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server exited with error");
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received, stopping magnetar-server");
}
