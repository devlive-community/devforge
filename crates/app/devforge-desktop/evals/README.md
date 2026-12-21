# Agent evaluation cases

Each folder is a case of `cargo xtask ai-eval`: `case.toml` (the task and what the project must
look like afterwards), `project/` (the sample project, copied for each run) and `replay.json`
(the model's recorded turns). See `src/ai_eval.rs` for the formats.
