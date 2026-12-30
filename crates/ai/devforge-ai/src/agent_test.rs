use std::collections::VecDeque;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use super::*;
use crate::model::{Options, Request, Response};

fn tool(name: &str, risk: Risk) -> ToolSpec {
    ToolSpec {
        def: ToolDef {
            name: name.into(),
            description: String::new(),
            input_schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }),
        },
        risk,
    }
}

fn answer(content: Vec<Block>, stop: StopReason) -> Response {
    Response {
        message: Message {
            role: Role::Assistant,
            content,
        },
        stop,
        usage: Usage {
            input: 100,
            output: 10,
            ..Usage::default()
        },
        model: "m".into(),
        dropped_tool_use: false,
        fell_back_from: None,
    }
}

fn calls(uses: &[(&str, &str, Value)]) -> Response {
    answer(
        uses.iter()
            .map(|(id, name, input)| Block::ToolUse {
                id: (*id).into(),
                name: (*name).into(),
                input: input.clone(),
            })
            .collect(),
        StopReason::ToolUse,
    )
}

fn done(text: &str) -> Response {
    answer(vec![Block::text(text)], StopReason::EndTurn)
}

#[derive(Default)]
struct Script {
    answers: VecDeque<Result<Response>>,
    mode: Option<AgentMode>,
    user: VecDeque<Result<Answer>>,
    ran: Vec<String>,
    steps: Vec<Step>,
    sent: Vec<Request>,
    summaries: VecDeque<Result<Response>>,
    summarized: Vec<Request>,
    /// The tools the model is told only the names of start with this.
    later: Option<&'static str>,
    /// What the user says, by the turn it is there from.
    said: VecDeque<(usize, &'static str)>,
    /// The call during which the user stops the run.
    stopped_by: Option<&'static str>,
    /// The size to summarize from the host tells, and the turn it does so from.
    room: Option<(usize, u64)>,
    stopped: bool,
    /// The path whose calls fail.
    failing: Option<&'static str>,
    /// What a look at calls of a tool says.
    looks: Vec<(&'static str, Check)>,
    /// How many calls ran at the same time, each time.
    together: Vec<usize>,
}

impl Host for Script {
    fn on_demand(&self, name: &str) -> bool {
        self.later.is_some_and(|start| name.starts_with(start))
    }
    fn compact_at(&self) -> Option<u64> {
        let (from, size) = self.room?;
        (self.sent.len() >= from).then_some(size)
    }

    fn send(&mut self, request: &Request) -> Result<Response> {
        self.sent.push(request.clone());
        self.answers.pop_front().unwrap_or_else(|| Ok(done("end")))
    }

    fn summarize(&mut self, request: &Request) -> Result<Response> {
        self.summarized.push(request.clone());
        self.summaries
            .pop_front()
            .unwrap_or_else(|| Ok(done("summary")))
    }

    fn decide(&mut self, call: &Call) -> Decision {
        builtin_decision(self.mode.unwrap_or(AgentMode::Edit), call.risk).unwrap_or(Decision::Ask)
    }

    fn check(&mut self, call: &Call) -> Check {
        let found = self.looks.iter().find(|(name, _)| *name == call.name);
        found.map_or(Check::Pass, |(_, check)| check.clone())
    }

    fn ask(&mut self, _call: &Call) -> Result<Answer> {
        self.user.pop_front().unwrap_or(Ok(Answer::Approve))
    }

    fn run(&mut self, call: &Call) -> Outcome {
        self.ran.push(call.name.clone());
        if self.stopped_by == Some(call.id.as_str()) {
            self.stopped = true;
            return Outcome::error("Error: cancelled");
        }
        if self.failing.is_some_and(|path| call.input["path"] == path) {
            return Outcome::error("Error: no");
        }
        Outcome::ok(format!("ran {}", call.name))
    }

    fn run_together(&mut self, calls: &[Call]) -> Vec<Outcome> {
        self.together.push(calls.len());
        calls
            .iter()
            .map(|call| {
                if self.cancelled() {
                    Outcome::error(STOPPED)
                } else {
                    self.run(call)
                }
            })
            .collect()
    }

    fn added(&mut self, _ending: bool) -> Vec<Block> {
        let turn = self.sent.len();
        match self.said.pop_front() {
            Some((from, text)) if from <= turn => vec![Block::text(text)],
            Some(later) => {
                self.said.push_front(later);
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    fn note(&mut self, step: &Step) {
        self.steps.push(step.clone());
    }

    fn cancelled(&self) -> bool {
        self.stopped
    }
}

fn task() -> Request {
    Request {
        system: Vec::new(),
        messages: vec![Message {
            role: Role::User,
            content: vec![Block::text("do it")],
        }],
        tools: Vec::new(),
        max_tokens: 1000,
        options: Options::default(),
    }
}

const BUDGET: Budget = Budget {
    turns: 10,
    tokens: 1_000_000,
    compact_at: None,
};

fn results(message: &Message) -> Vec<(String, bool)> {
    message
        .content
        .iter()
        .filter_map(|block| match block {
            Block::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

#[test]
fn modes_decide_by_risk() {
    assert_eq!(
        builtin_decision(AgentMode::Ask, Risk::Read),
        Some(Decision::Allow)
    );
    assert_eq!(
        builtin_decision(AgentMode::Plan, Risk::Edit),
        Some(Decision::Deny)
    );
    assert_eq!(
        builtin_decision(AgentMode::Edit, Risk::Execute),
        Some(Decision::Ask)
    );
    assert_eq!(builtin_decision(AgentMode::Auto, Risk::Edit), None);
    let tools = [tool("read", Risk::Read), tool("write", Risk::Edit)];
    let names = |mode| {
        offered(mode, &tools)
            .into_iter()
            .map(|t| t.def.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(AgentMode::Plan), ["read"]);
    assert_eq!(names(AgentMode::Edit), ["read", "write"]);
    assert_eq!(names(AgentMode::Auto), ["read", "write"]);
}

#[test]
fn calls_run_as_decided_and_results_go_back() {
    let tools = [tool("read", Risk::Read), tool("write", Risk::Edit)];
    let mut host = Script {
        answers: VecDeque::from([
            Ok(calls(&[
                ("1", "read", json!({ "path": "a" })),
                ("2", "write", json!({ "path": "a" })),
            ])),
            Ok(done("finished")),
        ]),
        user: VecDeque::from([Ok(Answer::Deny {
            reason: Some(" not that file ".into()),
        })]),
        ..Script::default()
    };
    let run = run(&mut host, task(), &tools, BUDGET);
    assert_eq!(run.finish, Finish::Done);
    assert_eq!(run.turns, 2);
    assert_eq!(run.usage.input, 200);
    assert_eq!(host.ran, ["read"]);
    assert_eq!(host.sent[0].tools.len(), 2);
    assert_eq!(run.messages.len(), 4);
    assert_eq!(
        results(&run.messages[2]),
        [
            ("ran read".to_string(), false),
            (
                "The user declined this call: not that file".to_string(),
                true
            ),
        ]
    );
    assert!(matches!(
        host.steps[2],
        Step::Call {
            decision: Decision::Ask,
            ..
        }
    ));
}

#[test]
fn bad_calls_come_back_as_errors_without_asking() {
    let tools = [tool("write", Risk::Edit)];
    let mut host = Script {
        answers: VecDeque::from([Ok(calls(&[
            ("1", "nope", json!({})),
            ("2", "write", json!({ "file": "a" })),
        ]))]),
        mode: Some(AgentMode::Plan),
        ..Script::default()
    };
    let run = run(&mut host, task(), &tools, BUDGET);
    let found = results(&run.messages[2]);
    assert!(found[0].0.contains("no tool named \"nope\""));
    assert!(found[1].0.contains("missing \"path\""), "{found:?}");
    assert!(host.ran.is_empty());
    assert!(!host.steps.iter().any(|s| matches!(s, Step::Call { .. })));
}

#[test]
fn plan_mode_refuses_changes() {
    let tools = [tool("write", Risk::Edit)];
    let mut host = Script {
        answers: VecDeque::from([Ok(calls(&[("1", "write", json!({ "path": "a" }))]))]),
        mode: Some(AgentMode::Plan),
        ..Script::default()
    };
    let run = run(&mut host, task(), &tools, BUDGET);
    assert_eq!(results(&run.messages[2]), [(DENIED.to_string(), true)]);
    assert!(host.ran.is_empty());
}

#[test]
fn stopping_while_asked_ends_the_run_with_every_call_answered() {
    let tools = [tool("write", Risk::Edit)];
    let mut host = Script {
        answers: VecDeque::from([Ok(calls(&[
            ("1", "write", json!({ "path": "a" })),
            ("2", "write", json!({ "path": "b" })),
        ]))]),
        user: VecDeque::from([Err(Error::cancelled())]),
        ..Script::default()
    };
    let run = run(&mut host, task(), &tools, BUDGET);
    assert_eq!(run.finish, Finish::Stopped);
    assert_eq!(
        results(run.messages.last().expect("results")),
        [(STOPPED.to_string(), true), (STOPPED.to_string(), true)]
    );
}

#[test]
fn a_call_stopped_while_it_ran_says_so() {
    let tools = [tool("read", Risk::Read)];
    let mut host = Script {
        answers: VecDeque::from([Ok(calls(&[
            ("1", "read", json!({ "path": "a" })),
            ("2", "read", json!({ "path": "b" })),
        ]))]),
        stopped_by: Some("1"),
        ..Script::default()
    };
    let run = run(&mut host, task(), &tools, BUDGET);
    assert_eq!(run.finish, Finish::Stopped);
    assert_eq!(
        results(run.messages.last().expect("results")),
        [
            (format!("{INTERRUPTED} Error: cancelled"), true),
            (STOPPED.to_string(), true)
        ]
    );
}

#[test]
fn the_budget_asks_the_model_to_finish_then_ends() {
    let tools = [tool("read", Risk::Read)];
    let read = || Ok(calls(&[("1", "read", json!({ "path": "a" }))]));
    let mut host = Script {
        answers: VecDeque::from([read(), read(), read()]),
        ..Script::default()
    };
    let run = run(
        &mut host,
        task(),
        &tools,
        Budget {
            turns: 2,
            tokens: 1_000_000,
            compact_at: None,
        },
    );
    assert_eq!(run.finish, Finish::Budget);
    assert_eq!(run.turns, 2);
    assert!(host.steps.contains(&Step::WrapUp));
    let wrap = &run.messages[2];
    assert!(matches!(wrap.content.last(), Some(Block::Text { text }) if text == WRAP_UP));
    assert_eq!(
        results(&run.messages[4]),
        [(OUT_OF_BUDGET.to_string(), true)]
    );
}

#[test]
fn failures_and_refusals_end_the_run() {
    let mut host = Script {
        answers: VecDeque::from([Err(Error::new("ai.rate-limited"))]),
        ..Script::default()
    };
    let failed = run(&mut host, task(), &[], BUDGET);
    assert_eq!(failed.finish, Finish::Failed);
    assert_eq!(
        failed.error.map(|e| e.code().to_string()).as_deref(),
        Some("ai.rate-limited")
    );
    let mut host = Script {
        answers: VecDeque::from([Ok(answer(vec![Block::text("no")], StopReason::Refusal))]),
        ..Script::default()
    };
    assert_eq!(run(&mut host, task(), &[], BUDGET).finish, Finish::Refused);
}

fn reads(turns: usize) -> VecDeque<Result<Response>> {
    (0..turns)
        .map(|i| {
            let id = format!("r{i}");
            Ok(calls(&[(id.as_str(), "read_file", json!({ "path": "a" }))]))
        })
        .chain([Ok(done("end"))])
        .collect()
}

/// A budget whose summaries are due once an answer took its 110 tokens.
const SMALL: Budget = Budget {
    compact_at: Some(110),
    ..BUDGET
};

#[test]
fn a_long_conversation_goes_on_from_a_summary() {
    let mut host = Script {
        answers: reads(1),
        ..Script::default()
    };
    let run = run(&mut host, task(), &[tool("read_file", Risk::Read)], SMALL);
    assert_eq!(run.finish, Finish::Done);
    // Asked for with the conversation as it was, and the wish for a summary at its end.
    assert_eq!(host.summarized.len(), 1);
    let asked = &host.summarized[0];
    assert_eq!(asked.messages[..2], run.earlier[..2]);
    assert_eq!(asked.messages[2].content.len(), 2);
    assert_eq!(asked.tools, host.sent[0].tools);
    // What was replaced is kept apart, calls with their results.
    assert_eq!(run.earlier.len(), 3);
    assert_eq!(results(&run.earlier[2]).len(), 1);
    // The run went on from the summary and the task in the user's words, in one block.
    let went_on = &host.sent[1].messages;
    assert_eq!(went_on.len(), 1);
    assert_eq!(went_on[0].content.len(), 1);
    let text = went_on[0].text();
    assert!(text.starts_with(compact::SUMMARY_START), "{text}");
    assert!(
        text.contains("summary") && text.ends_with("do it"),
        "{text}"
    );
    assert_eq!(run.messages.len(), 2);
    assert!(host.steps.contains(&Step::Compacting));
    assert!(host.steps.contains(&Step::Compacted { ok: true }));
    // Two answers and the summary.
    assert_eq!(run.usage.input, 300);
    assert_eq!(run.turns, 2);
}

#[test]
fn the_size_to_summarize_from_may_change_while_it_runs() {
    let summaries = |room| {
        let mut host = Script {
            answers: reads(1),
            room,
            ..Script::default()
        };
        run(&mut host, task(), &[tool("read_file", Risk::Read)], SMALL);
        host.summarized.len()
    };
    assert_eq!(summaries(None), 1);
    assert_eq!(summaries(Some((1, 1_000_000))), 0);
}

#[test]
fn a_failed_summary_leaves_the_conversation() {
    let cut = answer(vec![Block::text("half")], StopReason::MaxTokens);
    let mut host = Script {
        answers: reads(4),
        summaries: VecDeque::from([Err(Error::new("ai.overloaded")), Ok(cut)]),
        ..Script::default()
    };
    let run = run(&mut host, task(), &[tool("read_file", Risk::Read)], SMALL);
    assert_eq!(run.finish, Finish::Done);
    assert_eq!(host.summarized.len(), 2, "it is not tried for ever");
    assert!(run.earlier.is_empty());
    assert_eq!(run.messages.len(), 10);
}

#[test]
fn stopping_during_a_summary_stops_the_run() {
    let mut host = Script {
        answers: reads(1),
        summaries: VecDeque::from([Err(Error::cancelled())]),
        ..Script::default()
    };
    let run = run(&mut host, task(), &[tool("read_file", Risk::Read)], SMALL);
    assert_eq!(run.finish, Finish::Stopped);
    assert_eq!(run.messages.len(), 3);
}

#[test]
fn a_task_too_long_for_summaries_is_summarized_once() {
    let mut request = task();
    request.messages[0].content = vec![Block::text("word ".repeat(200))];
    let mut host = Script {
        answers: reads(4),
        ..Script::default()
    };
    run(&mut host, request, &[tool("read_file", Risk::Read)], SMALL);
    assert_eq!(host.summarized.len(), 1);
}

#[test]
fn a_session_gone_on_with_is_measured_before_its_first_request() {
    let mut request = task();
    request.messages = vec![
        Message::user("word ".repeat(400)),
        done("yes").message,
        Message::user("next"),
    ];
    let mut host = Script::default();
    let run = run(&mut host, request, &[], SMALL);
    assert_eq!(host.summarized.len(), 1);
    assert!(host.sent[0].messages[0].text().ends_with("next"));
    assert_eq!(run.earlier.len(), 3);
}

#[test]
fn the_limit_leaves_room_for_the_answer() {
    assert_eq!(compact::limit(128_000, 16_000), 96_000);
    assert_eq!(compact::limit(32_000, 16_000), 16_000);
    assert_eq!(compact::limit(1_000_000, 16_000), 200_000);
    assert_eq!(compact::limit_of(1_000_000, 16_000), 750_000);
}

#[test]
fn what_the_user_says_goes_along_with_the_results_or_makes_it_go_on() {
    let mut host = Script {
        answers: VecDeque::from([
            Ok(calls(&[("1", "read", json!({ "path": "a" }))])),
            Ok(done("finished")),
            Ok(done("that too")),
        ]),
        said: VecDeque::from([(1, "and the tests"), (2, "one more")]),
        ..Script::default()
    };
    let run = run(&mut host, task(), &[tool("read", Risk::Read)], BUDGET);
    assert_eq!(run.finish, Finish::Done);
    assert_eq!(host.sent.len(), 3);
    let with_results = host.sent[1].messages.last().expect("results");
    assert_eq!(results(with_results).len(), 1);
    assert!(with_results.text().contains("and the tests"));
    let after_the_end = host.sent[2].messages.last().expect("words");
    assert_eq!(after_the_end.text(), "one more");
}

#[test]
fn a_run_out_of_budget_leaves_what_was_said() {
    let mut host = Script {
        answers: VecDeque::from([Ok(done("finished"))]),
        said: VecDeque::from([(1, "one more")]),
        ..Script::default()
    };
    let budget = Budget { turns: 2, ..BUDGET };
    let run = run(&mut host, task(), &[], budget);
    assert_eq!(run.finish, Finish::Done);
    assert_eq!(host.said.len(), 1);
}

#[test]
fn reads_next_to_each_other_run_together_and_answer_in_order() {
    let tools = [tool("read", Risk::Read), tool("write", Risk::Edit)];
    let of = |path: &str| json!({ "path": path });
    let mut host = Script {
        answers: VecDeque::from([Ok(calls(&[
            ("1", "read", of("a")),
            ("2", "read", of("bad")),
            ("3", "write", of("c")),
            ("4", "read", of("d")),
        ]))]),
        failing: Some("bad"),
        ..Script::default()
    };
    run(&mut host, task(), &tools, BUDGET);
    assert_eq!(host.together, [2], "a read alone runs as before");
    assert_eq!(host.ran, ["read", "read", "write", "read"]);
    let errors: Vec<bool> = results(host.sent[1].messages.last().expect("results"))
        .into_iter()
        .map(|(_, error)| error)
        .collect();
    assert_eq!(errors, [false, true, false, false]);
}

#[test]
fn a_call_that_keeps_failing_is_not_run_again_and_ends_the_task() {
    let tools = [tool("write", Risk::Edit)];
    let again = |id: usize| {
        let id = id.to_string();
        Ok(calls(&[(id.as_str(), "write", json!({ "path": "bad" }))]))
    };
    let mut host = Script {
        answers: (0..9).map(again).collect(),
        failing: Some("bad"),
        ..Script::default()
    };
    run(&mut host, task(), &tools, BUDGET);
    assert_eq!(host.ran.len(), SAME_FAILURES as usize);
    let last = |request: &Request| results(request.messages.last().expect("results"));
    assert_eq!(last(&host.sent[1])[0].0, "Error: no");
    assert!(
        last(&host.sent[2])[0]
            .0
            .contains("failed like this 2 times")
    );
    assert!(last(&host.sent[4])[0].0.starts_with("Not run"));
    let told = format!("{:?}", host.sent[STUCK as usize].messages.last());
    assert!(told.contains("You keep making a call"), "{told}");
}

#[test]
fn properties_given_as_null_count_as_left_out() {
    let schema = json!({ "required": ["path"] });
    let input = json!({ "path": null, "line": null, "deep": 1 });
    assert_eq!(given(&schema, &input), json!({ "path": null, "deep": 1 }));
}

#[test]
fn a_look_at_a_call_only_makes_it_stricter() {
    let tools = [
        tool("read", Risk::Read),
        tool("edit", Risk::Edit),
        tool("shell", Risk::Execute),
    ];
    let path = json!({ "path": "a" });
    let mut host = Script {
        answers: VecDeque::from([Ok(calls(&[
            ("1", "read", path.clone()),
            ("2", "edit", path.clone()),
            ("3", "shell", path),
        ]))]),
        looks: vec![
            ("read", Check::Ask),
            ("edit", Check::Block("not that file".into())),
        ],
        user: VecDeque::from([Ok(Answer::Deny { reason: None }), Ok(Answer::Approve)]),
        ..Script::default()
    };
    let run = run(&mut host, task(), &tools, BUDGET);
    assert_eq!(host.ran, ["shell"]);
    let told = results(&run.messages[2]);
    assert!(told[0].1 && told[1].1 && !told[2].1, "{told:?}");
    assert_eq!(told[1].0, "not that file");
    let decided: Vec<Decision> = host
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Call { decision, .. } => Some(*decision),
            _ => None,
        })
        .collect();
    assert_eq!(decided, [Decision::Ask, Decision::Deny, Decision::Ask]);
}

#[test]
fn a_tool_known_by_name_is_looked_up_and_called_as_itself() {
    let mut host = Script {
        answers: VecDeque::from([
            Ok(calls(&[(
                "1",
                "find_tools",
                json!({ "query": "shop__buy" }),
            )])),
            Ok(calls(&[(
                "2",
                "use_tool",
                json!({ "name": "shop__buy", "input": { "path": "tea" } }),
            )])),
            Ok(calls(&[(
                "3",
                "use_tool",
                json!({ "name": "shop__buy", "input": {} }),
            )])),
            Ok(done("ok")),
        ]),
        mode: Some(AgentMode::Edit),
        user: VecDeque::from([Ok(Answer::Approve)]),
        later: Some("shop__"),
        ..Script::default()
    };
    let tools = [
        tool("read_file", Risk::Read),
        tool("shop__buy", Risk::Execute),
    ];
    let run = run(&mut host, task(), &tools, BUDGET);
    assert_eq!(run.finish, Finish::Done);
    let names =
        |at: usize| -> Vec<String> { host.sent[at].tools.iter().map(|t| t.name.clone()).collect() };
    assert_eq!(names(0), ["read_file", "find_tools", "use_tool"]);
    assert_eq!(
        names(0),
        names(2),
        "the tools of the requests stay the same"
    );
    // It is decided on, asked about and run as the tool it is.
    let called: Vec<(&str, Decision)> = host
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Call { call, decision } => Some((call.name.as_str(), *decision)),
            _ => None,
        })
        .collect();
    assert_eq!(
        called,
        [
            ("find_tools", Decision::Allow),
            ("shop__buy", Decision::Ask)
        ]
    );
    assert_eq!(host.ran.len(), 1);
    // The third left out what its schema asks for.
    let last = format!("{:?}", run.messages);
    assert!(last.contains("does not fit the tool's schema"), "{last}");
}
