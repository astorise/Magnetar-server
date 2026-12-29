## 1. Implementation
- [x] 1.1 Add the `cuda` feature and `--device`, and give each checkpoint a Provider of the chosen device.
- [x] 1.2 Refuse to start, and to load a checkpoint, on a GPU that cannot be used. Test: `a_checkpoint_is_refused_without_the_gpu_it_was_to_run_on`.

## 2. Verification
- [ ] 2.1 Run the service tests of the checkpoints on a real GPU (`MAGNETAR_TEST_DEVICE=cuda`).
- [ ] 2.2 Serve `Qwen2.5-0.5B-Instruct` on a real GPU: the answers, the time to start and to load, the time per token, and the GPU memory returned at unload.
