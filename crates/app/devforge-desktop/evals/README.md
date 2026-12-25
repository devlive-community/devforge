# Agent evaluation cases

Each folder is a case of `cargo xtask ai-eval`: `case.toml` (the task and what the project must
look like afterwards), `project/` (the sample project, copied for each run) and `replay.json`
(the model's recorded turns). See `src/ai_eval.rs` for the formats.

To see how a real model does, build the plugins once (`cargo xtask bundle-plugins`) and run
`cargo xtask ai-eval --live <provider> <model>`, with the key in `DEVFORGE_EVAL_KEY`; a model on
this computer (`local`) needs none. This costs what the model costs, up to about `--budget`
tokens. Commands are offered to it only in cases that name them; they run confined to
the case's copy, without the network, and where that cannot be done these cases are skipped. The recordings land in `target/ai-eval/`; to keep one,
copy it over the case's `replay.json` and add a `sees` to the turns that follow a tool.
