## 1. Implementation
- [x] 1.1 Add the `cuda` feature and `--device`, and give each checkpoint a Provider of the chosen device.
- [x] 1.2 Refuse to start, and to load a checkpoint, on a GPU that cannot be used. Test: `a_checkpoint_is_refused_without_the_gpu_it_was_to_run_on`.

## 2. Verification
- [x] 2.1 Run the service tests of the checkpoints on a real GPU (`MAGNETAR_TEST_DEVICE=cuda`).
  - 2026-12-29, commit f073bf46, RTX 3060 (driver 595.71.05): the tests of `checkpoint_service` pass (Magnetar run 52537032025). Ten serve a checkpoint on the GPU; the eleventh is for a machine without one and checks nothing there.
- [x] 2.2 Serve `Qwen2.5-0.5B-Instruct` on a real GPU: the answers, the time to start and to load, the time per token, and the GPU memory returned at unload.
  - Same run, one RTX 3060 against the CPU Provider on the same host (i7-7700, 3 cores allowed). Greedy answers of 1 to 400 tokens; the times are what the client sees.

    | | GPU | CPU |
    | --- | --- | --- |
    | Server start | 19.6 s | 0.06 s |
    | Checkpoint load, twice | 10.6 s, 10.5 s | 9.9 s, 9.6 s |
    | First token (7 requests) | 41 to 181 ms | 254 to 417 ms |
    | Per token, mean of an answer | 4.3 to 4.6 ms | 42.4 to 43.3 ms |
    | Host memory, loaded | 398 MiB | 1,436 MiB |
    | GPU memory, loaded | 1,363 MiB | |
    | GPU memory, after 5 answers | 1,483 MiB | |
    | GPU memory, unloaded | 4 MiB | |

  - The answers are plausible, and their first 90 characters, all that was printed, are the same on both.
  - The start on a GPU compiles all the kernels of the Provider. The first process of the job to open the GPU took 35 s for it, before this server was started. In a process that has opened it once, a load opens it again in under a second.
  - The GPU memory was read after five answers only. On the CPU, the memory of the process stops growing after about ten answers (200 identical requests on another machine).
