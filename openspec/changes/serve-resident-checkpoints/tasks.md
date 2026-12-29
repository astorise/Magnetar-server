## 1. Resident checkpoints
- [x] 1.1 Load a Hugging Face checkpoint of `--model-dir` on the optimized CPU Provider, once for concurrent requests, and keep it until it is unloaded. Test: `a_loaded_checkpoint_answers_without_its_files` deletes the files after the load; `concurrent_requests_load_the_checkpoint_once_and_all_answer`.
- [x] 1.2 Refuse with a `4xx` what is malformed, incomplete, of an unsupported architecture or does not run, and list none of it as loaded. Test: `what_a_checkpoint_cannot_do_is_refused`.
- [x] 1.3 Refuse to unload a model in use, and give its memory back once unloaded. Test: `a_client_that_leaves_stops_its_generation` for the refusal; memory measured on a real checkpoint (design.md, "Measured").

## 2. Requests
- [x] 2.1 Stream each token as it is produced, and stop the generation when the client leaves, streaming or not. Test: `a_stream_sends_the_text_in_pieces`, `a_client_that_leaves_stops_its_generation`, `a_client_that_stops_reading_does_not_block_the_model`.
- [x] 2.2 Follow `max_tokens`, `temperature`, `top_p`, `seed` and `stop`, refuse invalid values with a `400` before a stream starts, and report the Runtime's token counts and finish reason. Test: `sampling_and_stop_options_are_followed`, `a_generation_ends_at_an_end_token_of_the_checkpoint`, unit tests of `StopFilter`. The effect of `top_p` alone has no test here.
- [x] 2.3 Apply the checkpoint's chat template, and refuse chat messages without one. Test: `a_checkpoint_without_a_chat_template_only_completes`.
- [x] 2.4 Bind the output of a checkpoint to an output constraint. Test: `a_constraint_binds_a_checkpoint`.

## 3. Evidence on a real model
- [x] 3.1 Serve a real checkpoint: load, chat, second request without a load, stream, client that leaves, unload (design.md, "Measured").

## 4. Follow-up
- [x] 4.1 Pin a Magnetar commit whose text deltas hold back an incomplete character, and test a character that spans several tokens. Pinned: `35452b18` (Magnetar `main` at PR #793). Test: `a_character_of_several_tokens_is_sent_whole`, which receives `�` with the previous pin.
