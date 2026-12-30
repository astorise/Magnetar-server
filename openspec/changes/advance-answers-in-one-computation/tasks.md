## 1. Implementation
- [x] 1.1 Report how many answers one pass advances, and why when it is one. Test: `a_loaded_checkpoint_says_whether_its_answers_share_passes`.
- [ ] 1.2 Pin the merged Runtime and Providers that share passes.

## 2. Verification
- [x] 2.1 Compare with the previous server, 1, 2, 4 and 8 clients, on a CPU and on a GPU.
  - 2026-12-30, `Qwen2.5-0.5B-Instruct`, four cloud cores, answers of 60 tokens, medians of 5: 30.5, 29.4, 29.9 and 27.3 pieces per second in turn, 34.1, 47.2, 80.8 and 105.2 in one pass.
  - RTX 3060, answers of 300 tokens, medians of 5 (GPU run 52790829591 of Magnetar): 233.1, 234.5, 233.5 and 184.2 in turn, 231.8, 305.3, 463.3 and 473.8 in one pass.
  - Every answer is the one the same request gets alone.
