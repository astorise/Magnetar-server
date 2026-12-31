use clap::Parser;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;

use crate::device::Device;
use crate::kernel_tuning::KernelTuning;

/// Command-line and environment configuration for `magnetar-server`.
#[derive(Clone, Debug, Parser)]
#[command(
    name = "magnetar-server",
    version,
    about = "OpenAI-compatible HTTP server for Magnetar Runtime"
)]
pub struct ServerConfig {
    /// Interface address to bind (defaults to loopback 127.0.0.1 for local security).
    #[arg(long, env = "MAGNETAR_HOST", default_value = "127.0.0.1")]
    pub host: IpAddr,

    /// TCP port to listen on.
    #[arg(long, env = "MAGNETAR_PORT", default_value_t = 11434)]
    pub port: u16,

    /// Optional bearer token required on /v1/* and /api/* requests.
    #[arg(long, env = "MAGNETAR_API_KEY")]
    pub api_key: Option<String>,

    /// Directory of Hugging Face checkpoints, one per subdirectory, whose name
    /// is the model id. Every checkpoint in it is trusted.
    #[arg(long, env = "MAGNETAR_MODEL_DIR")]
    pub model_dir: Option<PathBuf>,

    /// Where the checkpoints run. `cuda` needs a build with `--features cuda`.
    #[arg(long, env = "MAGNETAR_DEVICE", value_enum, default_value_t)]
    pub device: Device,

    /// JSON file naming kernels to try on one checkpoint while it has no
    /// request. Off when absent. Needs `--device cuda`.
    #[arg(
        long,
        env = "MAGNETAR_KERNEL_TUNING",
        value_name = "FILE",
        requires = "model_dir",
        value_parser = KernelTuning::read
    )]
    pub kernel_tuning: Option<Arc<KernelTuning>>,

    /// Optional default model reference to pre-load at startup (e.g. "qwen-test").
    #[arg(long, env = "MAGNETAR_DEFAULT_MODEL")]
    pub default_model: Option<String>,

    /// Comma-separated list of allowed CORS origins (defaults to permissive local development).
    #[arg(long, env = "MAGNETAR_CORS_ORIGINS")]
    pub cors_origins: Option<String>,

    /// Optional idle timeout in seconds before unloading unused resident models.
    #[arg(long, env = "MAGNETAR_IDLE_TIMEOUT_SECS")]
    pub idle_timeout_secs: Option<u64>,

    /// Maximum number of concurrent inference requests admitted before the
    /// server answers 429. Unset means unbounded.
    #[arg(
        long,
        env = "MAGNETAR_MAX_CONCURRENT_REQUESTS",
        value_parser = parse_positive_usize
    )]
    pub max_concurrent_requests: Option<usize>,

    /// How many requests of one checkpoint advance together, each by a token at
    /// a time. The others wait.
    #[arg(
        long,
        env = "MAGNETAR_MAX_ACTIVE_SESSIONS",
        default_value_t = DEFAULT_ACTIVE_SESSIONS,
        value_parser = parse_positive_usize
    )]
    pub max_active_sessions: usize,
}

/// See [`ServerConfig::max_active_sessions`].
const DEFAULT_ACTIVE_SESSIONS: usize = 4;

fn parse_positive_usize(raw: &str) -> Result<usize, String> {
    let value: usize = raw
        .parse()
        .map_err(|err| format!("invalid positive integer '{raw}': {err}"))?;
    if value == 0 {
        return Err("must be at least 1".to_string());
    }
    Ok(value)
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: IpAddr::from([127, 0, 0, 1]),
            port: 11434,
            api_key: None,
            model_dir: None,
            device: Device::default(),
            kernel_tuning: None,
            default_model: None,
            cors_origins: None,
            idle_timeout_secs: None,
            max_concurrent_requests: None,
            max_active_sessions: DEFAULT_ACTIVE_SESSIONS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_requests_are_answered_at_once_unless_the_operator_says_otherwise() {
        let sessions = |arguments: &[&str]| {
            ServerConfig::try_parse_from([&["magnetar-server"], arguments].concat())
                .map(|config| config.max_active_sessions)
        };
        assert_eq!(sessions(&[]).unwrap(), 4);
        assert_eq!(ServerConfig::default().max_active_sessions, 4);
        assert_eq!(sessions(&["--max-active-sessions", "1"]).unwrap(), 1);
        for refused in ["0", "-1", "many"] {
            let option = format!("--max-active-sessions={refused}");
            assert!(sessions(&[&option]).is_err(), "{refused}");
        }
    }
}
