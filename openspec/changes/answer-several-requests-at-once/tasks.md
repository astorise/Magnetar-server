## 1. Implementation
- [x] 1.1 Read `--max-active-sessions`, 1 by default, and refuse 0.
  - The default is 4 since the measurement of 2.2. Test: `several_requests_are_answered_at_once_unless_the_operator_says_otherwise`.
- [x] 1.2 Answer the requests of a checkpoint through the Runtime's serving, and take in new ones between two steps. Test: `a_request_is_answered_beside_a_long_one`.
- [x] 1.3 Give each request the same answer as alone, and its own Runtime session. Test: `requests_answered_together_keep_their_answers_and_their_sessions`.
- [x] 1.4 Cut a long prompt only when several requests may run. Tests: `a_prompt_is_cut_up_only_beside_others`, `a_long_prompt_gets_the_same_answer_in_pieces`.
- [x] 1.5 Put streamed requests before the others. Test: `a_streamed_request_goes_before_one_that_is_not`.
- [x] 1.6 Forget a request whose client left before its turn. Test: `a_client_that_leaves_before_its_turn_is_forgotten`.
- [x] 1.7 Document the option and its limits in the README.

## 2. Verification
- [x] 2.1 Compare with the previous server on a real checkpoint, on a CPU.
  - 2026-12-30, `Qwen2.5-0.5B-Instruct`, four cloud cores, one run each. A second client arrives 0.6 s into a 150-token answer. Its first token takes 3.91 s with the previous server and 0.19 s with `--max-active-sessions 2`. Both answers are complete after 4.70 s and 3.88 s, a difference one run cannot tell from noise.
  - With 2 sessions, a prompt of about 700 tokens pauses the other client for 1.0 s at most, against 2.6 s when it is read in one go.
  - Every answer is the one the same request gets alone.
  - One client at a time, the default against the previous server, 7 runs each in turn: 23.2 and 25.4 ms per token at the median, 166 and 145 ms for the first token.
- [x] 2.2 Measure the same on a GPU, then decide the default.
  - 2026-12-30, `Qwen2.5-0.5B-Instruct`, RTX 3060, one run each (GPU runs 52689690487, 52702397323 and 52754373607 of Magnetar). A client that comes during a long answer gets its first token after 2.04 s with one session and 0.05 s with four. The long answer pauses for 0.05 s at most.
  - A lone client: 4.25 ms per token with one session and 4.23 ms with four. Its first token comes after 76 and 96 ms for a prompt of about 720 tokens, and after 479 and 307 ms for one of about 2,080.
  - Four long answers at once give as many tokens per second with one session (231) as with four (229): the sessions take turns.
  - Four requests that each reserve 130,000 tokens do not fit on the card together. The fourth gets its first token after 3.5 s, once another ends, and none fails or gets another answer than alone, in two rounds. In an earlier run (52711989775), before the Runtime and the CUDA Provider told a full Device from other failures, one request of each round failed instead.
  - Decision: 4 by default. A lone client loses at most 22 ms on a GPU, and a second one no longer waits for the end of the first answer. On four cloud cores a lone client's prompt of 676 tokens takes 4.2 s instead of 3.5 s (median of 5): an operator who serves one client on a CPU can ask for 1.
