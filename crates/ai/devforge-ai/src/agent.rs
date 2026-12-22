//! The agent loop: the model answers, the tools it calls run as the mode allows, their results
//! go back, until it ends its turn, is stopped or reaches its budget.
//!
//! Every tool has a risk. The built-in modes decide from it alone: `ask` and `plan` offer read
//! tools only, `edit` runs read tools and asks the user before anything else. `auto` has no
//! built-in answer: an approval policy contributed by a plugin decides. Inputs are checked
//! against the tool's schema before anything is decided, so a model's slip comes back to it as
//! an error to correct rather than as a question to the user.

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Block, Message, Request, Response, Role, StopReason, ToolDef, Usage};
use crate::policy::AgentMode;
use crate::schema;

/// What running a tool can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    /// Reads the project; changes nothing.
    Read,
    /// Changes files, through a change set that can be undone.
    Edit,
    /// Runs something: a command, a build, the tests.
    Execute,
    /// Reaches the network.
    Network,
}

/// A tool the model may call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSpec {
    #[serde(flatten)]
    pub def: ToolDef,
    pub risk: Risk,
}

/// What becomes of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}

/// The user's answer to a call they were asked about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "answer")]
pub enum Answer {
    Approve,
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

/// The built-in decision of `mode` for a call of `risk`; none for `auto`, which a policy
/// plugin decides.
pub fn builtin_decision(mode: AgentMode, risk: Risk) -> Option<Decision> {
    match mode {
        AgentMode::Ask | AgentMode::Plan => Some(if risk == Risk::Read {
            Decision::Allow
        } else {
            Decision::Deny
        }),
        AgentMode::Edit => Some(if risk == Risk::Read {
            Decision::Allow
        } else {
            Decision::Ask
        }),
        AgentMode::Auto => None,
    }
}

/// Whether `mode` offers tools of `risk` to the model at all.
pub fn offers(mode: AgentMode, risk: Risk) -> bool {
    builtin_decision(mode, risk) != Some(Decision::Deny)
}

/// A call of a tool, as decided on and run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
    pub risk: Risk,
}

/// What a tool answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub content: String,
    #[serde(default)]
    pub is_error: bool,
}

impl Outcome {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
        }
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
        }
    }
}

/// What the loop reports as it goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Step {
    /// A call was decided on; with `ask`, the user is asked next.
    Call { call: Call, decision: Decision },
    /// What the user answered.
    Answered { id: String, answer: Answer },
    /// A call's result, run or refused.
    Result { id: String, outcome: Outcome },
    /// The budget is nearly spent: the model is asked to finish.
    WrapUp,
}

/// Why a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Finish {
    /// The model ended its turn.
    Done,
    /// The user stopped it.
    Stopped,
    /// The model declined.
    Refused,
    /// The answer was cut off at its token limit.
    Truncated,
    /// The budget ran out with the model still calling tools.
    Budget,
    /// A request failed.
    Failed,
}

/// The most a run may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Requests to the model.
    pub turns: u32,
    /// Input and output tokens over all requests.
    pub tokens: u64,
}

/// What the loop needs: the model, the decisions, the user and the tools.
pub trait Host {
    /// Sends `request` to the model; streams it to wherever the run is shown.
    fn send(&mut self, request: &Request) -> Result<Response>;
    /// What becomes of `call` in the run's mode.
    fn decide(&mut self, call: &Call) -> Decision;
    /// Asks the user about `call`; waits for the answer. A cancelled error stops the run.
    fn ask(&mut self, call: &Call) -> Result<Answer>;
    /// Runs `call`.
    fn run(&mut self, call: &Call) -> Outcome;
    /// Reports a step.
    fn note(&mut self, step: &Step);
    /// Whether the user stopped the run.
    fn cancelled(&self) -> bool;
}

/// A finished run: the conversation as it stands, ready to go on from.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub messages: Vec<Message>,
    pub usage: Usage,
    pub turns: u32,
    pub finish: Finish,
    /// What failed, with [`Finish::Failed`].
    pub error: Option<Error>,
}

/// Told to the model when the budget is nearly spent.
pub const WRAP_UP: &str = "The budget of this task is nearly spent. Do not call more tools: \
finish now by saying what you did, what is left and anything the user should check.";

const DENIED: &str = "This call is not allowed in the current mode.";
// The agent view tells calls that never ran or were stopped from failed ones by how these start
// (`notRun` and `interrupted` in frontend/app/src/ai/agentModel.ts).
const STOPPED: &str = "Not run: the user stopped the task.";
const INTERRUPTED: &str = "Stopped by the user while it ran.";
const OUT_OF_BUDGET: &str = "Not run: the budget of the task is spent.";

fn add_usage(total: &mut Usage, more: &Usage) {
    total.input += more.input;
    total.output += more.output;
    total.cache_read += more.cache_read;
    total.cache_write += more.cache_write;
}

fn spent(usage: &Usage) -> u64 {
    usage.input + usage.output + usage.cache_read + usage.cache_write
}

/// Which of `tools` `mode` offers.
pub fn offered(mode: AgentMode, tools: &[ToolSpec]) -> Vec<ToolSpec> {
    tools
        .iter()
        .filter(|tool| offers(mode, tool.risk))
        .cloned()
        .collect()
}

enum Handled {
    Outcome(Outcome),
    Stop,
}

fn handle<H: Host>(
    host: &mut H,
    tools: &[ToolSpec],
    id: &str,
    name: &str,
    input: &Value,
) -> Handled {
    let Some(spec) = tools.iter().find(|tool| tool.def.name == name) else {
        return Handled::Outcome(Outcome::error(format!(
            "There is no tool named \"{name}\"."
        )));
    };
    let problems = schema::problems(&spec.def.input_schema, input);
    if !problems.is_empty() {
        return Handled::Outcome(Outcome::error(format!(
            "The input does not fit the tool's schema: {}.",
            problems.join("; ")
        )));
    }
    let call = Call {
        id: id.to_string(),
        name: name.to_string(),
        input: input.clone(),
        risk: spec.risk,
    };
    let decision = host.decide(&call);
    host.note(&Step::Call {
        call: call.clone(),
        decision,
    });
    match decision {
        Decision::Deny => Handled::Outcome(Outcome::error(DENIED)),
        Decision::Allow => Handled::Outcome(host.run(&call)),
        Decision::Ask => match host.ask(&call) {
            Ok(answer) => {
                host.note(&Step::Answered {
                    id: call.id.clone(),
                    answer: answer.clone(),
                });
                match answer {
                    Answer::Approve => Handled::Outcome(host.run(&call)),
                    Answer::Deny { reason } => Handled::Outcome(Outcome::error(match reason {
                        Some(reason) if !reason.trim().is_empty() => {
                            format!("The user declined this call: {}", reason.trim())
                        }
                        _ => "The user declined this call.".to_string(),
                    })),
                }
            }
            Err(_) => Handled::Stop,
        },
    }
}

/// Runs `request` (its messages ending with the user's task) with `tools` until the model is
/// done, the user stops it or `budget` is spent.
pub fn run<H: Host>(host: &mut H, mut request: Request, tools: &[ToolSpec], budget: Budget) -> Run {
    request.tools = tools.iter().map(|tool| tool.def.clone()).collect();
    let mut usage = Usage::default();
    let mut turns = 0;
    let mut wrapping = false;
    let finish = |request: Request, usage, turns, finish, error| Run {
        messages: request.messages,
        usage,
        turns,
        finish,
        error,
    };
    loop {
        if host.cancelled() {
            return finish(request, usage, turns, Finish::Stopped, None);
        }
        let response = match host.send(&request) {
            Ok(response) => response,
            Err(error) if error.is_cancelled() => {
                return finish(request, usage, turns, Finish::Stopped, None);
            }
            Err(error) => return finish(request, usage, turns, Finish::Failed, Some(error)),
        };
        turns += 1;
        add_usage(&mut usage, &response.usage);
        let calls: Vec<(String, String, Value)> = response
            .message
            .tool_uses()
            .map(|(id, name, input)| (id.to_string(), name.to_string(), input.clone()))
            .collect();
        if !response.message.content.is_empty() {
            request.messages.push(response.message.clone());
        }
        let ended = match response.stop {
            StopReason::ToolUse => None,
            StopReason::PauseTurn => continue,
            StopReason::Refusal => Some(Finish::Refused),
            StopReason::MaxTokens if calls.is_empty() => Some(Finish::Truncated),
            StopReason::MaxTokens => None,
            StopReason::EndTurn | StopReason::StopSequence | StopReason::Other => {
                Some(Finish::Done)
            }
        };
        if calls.is_empty() {
            return finish(request, usage, turns, ended.unwrap_or(Finish::Done), None);
        }
        // Every call gets a result, so the conversation can go on later.
        let mut results = Vec::new();
        let mut stopped = false;
        for (id, name, input) in &calls {
            let outcome = if stopped || host.cancelled() {
                stopped = true;
                Outcome::error(STOPPED)
            } else if wrapping {
                Outcome::error(OUT_OF_BUDGET)
            } else {
                match handle(host, tools, id, name, input) {
                    Handled::Outcome(outcome) if outcome.is_error && host.cancelled() => {
                        Outcome::error(format!("{INTERRUPTED} {}", outcome.content))
                    }
                    Handled::Outcome(outcome) => outcome,
                    Handled::Stop => {
                        stopped = true;
                        Outcome::error(STOPPED)
                    }
                }
            };
            host.note(&Step::Result {
                id: id.clone(),
                outcome: outcome.clone(),
            });
            results.push(Block::ToolResult {
                tool_use_id: id.clone(),
                content: outcome.content,
                is_error: outcome.is_error,
            });
        }
        let out_of_budget = wrapping;
        let near_end = turns + 1 >= budget.turns || spent(&usage) >= budget.tokens;
        if near_end && !wrapping && !stopped {
            wrapping = true;
            host.note(&Step::WrapUp);
            results.push(Block::text(WRAP_UP));
        }
        request.messages.push(Message {
            role: Role::User,
            content: results,
        });
        if stopped {
            return finish(request, usage, turns, Finish::Stopped, None);
        }
        if out_of_budget || turns >= budget.turns {
            return finish(request, usage, turns, Finish::Budget, None);
        }
        if let Some(ended) = ended {
            return finish(request, usage, turns, ended, None);
        }
    }
}

#[cfg(test)]
#[path = "agent_test.rs"]
mod tests;
