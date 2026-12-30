# Proposal: Serve checkpoints on an NVIDIA GPU

## Why
The server runs every checkpoint on the CPU. `implement-openai-http-server`
planned GPU Providers behind optional Cargo features, and none is wired. Tuning
kernels while the server is idle needs one too: only the CUDA Provider prepares
kernels delivered to a running model.

## What Changes
- A `cuda` Cargo feature, off by default, brings `magnetar-provider-cuda`.
- `--device cuda` (`MAGNETAR_DEVICE`) runs the checkpoints on the first GPU that
  the driver shows. The default stays `cpu`.
- The server refuses to start on a device it cannot use, and a model is refused
  with a `503` if the GPU goes away later. It never falls back to the CPU.
- `/api/system` and the model lists name the Provider in use.

## Not in this change
- Several GPUs, or a device for each model.
- Published binaries and a Docker image with the feature.
- Kernel tuning.

## Impact
- Code: `src/device.rs` (new), `src/config.rs`, `src/main.rs`,
  `src/resident_model.rs`, `src/model_manager.rs`.
- Dependencies: `magnetar-provider-cuda`, optional, pinned to the commit Magnetar
  pins. It loads the driver at run time and links nothing.
