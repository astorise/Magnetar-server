//! Where the checkpoints run.

use std::sync::Arc;

use clap::ValueEnum;
use magnetar_provider_cpu::native::NativeCpuProvider;
use magnetar_runtime::Provider;

use crate::error::ApiError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Device {
    /// The optimized CPU Provider
    #[default]
    Cpu,
    /// The first NVIDIA GPU that the driver shows
    #[cfg(feature = "cuda")]
    Cuda,
}

impl Device {
    /// What the API calls the Provider of this device.
    pub fn provider_id(self) -> &'static str {
        match self {
            Self::Cpu => "native-cpu",
            #[cfg(feature = "cuda")]
            Self::Cuda => "cuda",
        }
    }

    pub fn description(self) -> String {
        match self {
            Self::Cpu => format!("cpu ({})", std::env::consts::ARCH),
            #[cfg(feature = "cuda")]
            Self::Cuda => "cuda:0".to_string(),
        }
    }

    /// Opens the device. Each model has its own Provider, which goes with it.
    pub fn provider(self) -> Result<Arc<dyn Provider>, ApiError> {
        match self {
            Self::Cpu => Ok(Arc::new(NativeCpuProvider::new())),
            #[cfg(feature = "cuda")]
            Self::Cuda => {
                let cuda = magnetar_provider_cuda::CudaProvider::new();
                let missing = if !cuda.is_available() {
                    "no NVIDIA GPU, or no driver for it"
                } else if cuda.executor().is_none() {
                    "the GPU's kernels do not compile; is libnvrtc of CUDA 13 installed?"
                } else {
                    return Ok(Arc::new(cuda));
                };
                Err(ApiError::service_unavailable("device_unavailable", missing))
            }
        }
    }
}
