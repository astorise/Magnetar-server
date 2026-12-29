## 1. Implementation
- [x] 1.1 Read the file of `--kernel-tuning` and what it names, and refuse to start when one of them cannot be used. Test: `a_file_that_says_too_little_or_too_much_is_refused`.
- [x] 1.2 Refuse to start on a device that takes no delivered kernel, or for a checkpoint that is not there. Test of the check: `a_tuning_that_would_never_run_is_refused`.
- [x] 1.3 Compare the kernels on the model's thread while it has no request. Test: `a_campaign_runs_between_requests_and_ends`, on a CPU stand-in that runs the built-in kernels in place of those delivered.
- [x] 1.4 Unload the model whatever the tuning is doing. Test: `a_model_unloads_in_the_middle_of_a_campaign`.
- [x] 1.5 Serve without the kernels that the Runtime refuses. Test: `a_model_whose_kernels_are_refused_still_answers`.
- [x] 1.6 Document the option, its file and its limits in the README.

## 2. Verification
- [ ] 2.1 Tune a checkpoint on a real GPU with a delivered kernel: the campaign ends, and the answers are the same before, during and after it. Test: `a_kernel_is_tuned_on_a_gpu`, ignored without a GPU.
- [ ] 2.2 Let a kernel that is faster than the built-in one serve after a tuning. None exists yet.
