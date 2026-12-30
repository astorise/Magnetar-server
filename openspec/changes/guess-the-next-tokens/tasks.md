## 1. Implementation
- [x] 1.1 Read `--max-draft-tokens`, 0 by default, and refuse more than the Runtime allows. Test: `no_token_is_guessed_unless_the_operator_asks_for_it`.
- [x] 1.2 Ask the Runtime for guesses, except under a constraint, and report them in `usage`. Test: `guessed_tokens_change_no_answer`.
- [ ] 1.3 Pin the merged Runtime whose served sessions speculate.

## 2. Verification
- [x] 2.1 Measure a client alone, four at once and one that arrives during a long answer, with 0, 4 and 7 guesses, on a CPU.
  - 2026-12-30, `Qwen2.5-0.5B-Instruct`, four cloud cores, medians of 3. The README has the table: a Python class is rewritten at 34.6 tokens per second without guesses and 68.6 with up to 7. The other requests, and four clients at once, stay within the ranges.
  - The first token of a client that arrives during the rewriting: 267 ms (178–270) without guesses, 279 ms (231–497) with up to 4, 334 ms (324–368) with up to 7.
  - Every answer is the one the server gives without guesses.
- [x] 2.2 Measure the same on a GPU.
  - 2026-12-30, the same checkpoint, RTX 3060, medians of 5, [run 52812370340](https://github.com/astorise/Magnetar/actions/runs/52812370340). The README has the table: with up to 7 guesses the Python class comes 43 % faster, the JSON 12 % slower, the story 8 % slower and four clients at once 19 % slower.
  - The first token of a client that arrives during the rewriting: 33 ms (30–149) without guesses, 165 ms (162–186) with up to 4, 171 ms (164–187) with up to 7.
  - Every answer is the one the server gives without guesses.
