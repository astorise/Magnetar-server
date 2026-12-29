use std::net::SocketAddr;

use clap::Parser;
use magnetar_server::build_router;
use magnetar_server::config::ServerConfig;
use magnetar_server::model_manager::ModelManager;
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
    // A server on another device than the one asked for would only be noticed
    // by its speed.
    if let Err(err) = config.device.provider() {
        eprintln!(
            "magnetar-server cannot use {}: {}",
            config.device.description(),
            err.message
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
