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

use crate::compact;
use crate::model::{Block, Message, Picture, Request, Response, Role, StopReason, ToolDef, Usage};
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Picture>,
}

impl Outcome {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            pictures: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_pictures(mut self, pictures: Vec<Picture>) -> Self {
        self.pictures = pictures;
        self
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            pictures: Vec::new(),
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
    /// What the user said while the run went on went along to the model.
    Said { text: String },
    /// The budget is nearly spent: the model is asked to finish.
    WrapUp,
    /// The conversation became long: the model is asked for a summary to go on from.
    Compacting,
    /// The summary took the conversation's place, or with `ok` false it stays as it is.
    Compacted { ok: bool },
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
    /// The size from which the conversation is replaced by a summary; none never does.
    pub compact_at: Option<u64>,
}

/// What the loop needs: the model, the decisions, the user and the tools.
pub trait Host {
    /// Sends `request` to the model; streams it to wherever the run is shown.
    fn send(&mut self, request: &Request) -> Result<Response>;
    /// Sends `request` for a summary of the conversation, which is not shown as an answer.
    fn summarize(&mut self, request: &Request) -> Result<Response>;
    /// What becomes of `call` in the run's mode.
    fn decide(&mut self, call: &Call) -> Decision;
    /// Asks the user about `call`; waits for the answer. A cancelled error stops the run.
    fn ask(&mut self, call: &Call) -> Result<Answer>;
    /// Runs `call`.
    fn run(&mut self, call: &Call) -> Outcome;
    /// What there is to tell the model besides the calls' results: what the user said since the
    /// last time and, unless the run is `ending`, what else the host has. At its end only the
    /// user's words make the run go on.
    fn added(&mut self, ending: bool) -> Vec<Block> {
        let _ = ending;
        Vec::new()
    }
    /// Reports a step.
    fn note(&mut self, step: &Step);
    /// Whether the user stopped the run.
    fn cancelled(&self) -> bool;
}

/// A finished run: the conversation as it stands, ready to go on from.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub messages: Vec<Message>,
    /// The messages summaries took the place of, oldest first.
    pub earlier: Vec<Message>,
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

/// Summaries that may fail before a run goes on without any.
const SUMMARY_TRIES: u32 = 2;

/// The conversation's size, and summaries in its place.
struct Compactor {
    limit: Option<u64>,
    /// The user's task, kept word for word.
    task: String,
    /// What the last request and its answer took, and the messages that covers.
    known: Option<(u64, usize)>,
    failed: u32,
    earlier: Vec<Message>,
}

impl Compactor {
    fn new(request: &Request, limit: Option<u64>) -> Self {
        Self {
            limit,
            task: compact::task_of(request),
            known: None,
            failed: 0,
            earlier: Vec::new(),
        }
    }

    fn due(&self, request: &Request) -> bool {
        let Some(limit) = self.limit.filter(|_| self.failed < SUMMARY_TRIES) else {
            return false;
        };
        // An answer the provider paused goes on first.
        if request.messages.len() < 3 || request.messages.last().map(|m| m.role) != Some(Role::User)
        {
            return false;
        }
        let size = match self.known {
            Some((tokens, covered)) => tokens + compact::tokens_of(&request.messages[covered..]),
            None => compact::size_of(request),
        };
        size >= limit
    }

    /// Puts a summary in place of `request`'s messages; what goes wrong leaves them as they
    /// are. Errors: only a cancelled one.
    fn compact<H: Host>(
        &mut self,
        host: &mut H,
        request: &mut Request,
        usage: &mut Usage,
    ) -> Result<()> {
        host.note(&Step::Compacting);
        let summary = match host.summarize(&compact::ask(request)) {
            Ok(response) => {
                usage.add(&response.usage);
                compact::summary(&response, &self.task)
            }
            Err(error) if error.is_cancelled() => {
                host.note(&Step::Compacted { ok: false });
                return Err(error);
            }
            Err(_) => None,
        };
        host.note(&Step::Compacted {
            ok: summary.is_some(),
        });
        match summary {
            Some(summary) => {
                self.earlier.append(&mut request.messages);
                request.messages.push(summary);
                self.known = None;
                // With a task this long, summaries cannot make enough room.
                if self
                    .limit
                    .is_some_and(|l| compact::size_of(request) >= l / 4 * 3)
                {
                    self.limit = None;
                }
            }
            None => self.failed += 1,
        }
        Ok(())
    }
}

/// Runs `request` (its messages ending with the user's task) with `tools` until the model is
/// done, the user stops it or `budget` is spent.
pub fn run<H: Host>(host: &mut H, mut request: Request, tools: &[ToolSpec], budget: Budget) -> Run {
    request.tools = tools.iter().map(|tool| tool.def.clone()).collect();
    let mut usage = Usage::default();
    let mut turns = 0;
    let mut wrapping = false;
    let mut compactor = Compactor::new(&request, budget.compact_at);
    let finish = |request: Request, compactor: Compactor, usage, turns, finish, error| Run {
        messages: request.messages,
        earlier: compactor.earlier,
        usage,
        turns,
        finish,
        error,
    };
    loop {
        if host.cancelled() {
            return finish(request, compactor, usage, turns, Finish::Stopped, None);
        }
        // The last request must keep what it was told about the budget.
        if !wrapping
            && compactor.due(&request)
            && compactor.compact(host, &mut request, &mut usage).is_err()
        {
            return finish(request, compactor, usage, turns, Finish::Stopped, None);
        }
        let response = match host.send(&request) {
            Ok(response) => response,
            Err(error) if error.is_cancelled() => {
                return finish(request, compactor, usage, turns, Finish::Stopped, None);
            }
            Err(error) => {
                return finish(
                    request,
                    compactor,
                    usage,
                    turns,
                    Finish::Failed,
                    Some(error),
                );
            }
        };
        turns += 1;
        usage.add(&response.usage);
        let calls: Vec<(String, String, Value)> = response
            .message
            .tool_uses()
            .map(|(id, name, input)| (id.to_string(), name.to_string(), input.clone()))
            .collect();
        if !response.message.content.is_empty() {
            request.messages.push(response.message.clone());
        }
        let taken = spent(&response.usage);
        compactor.known = (taken > 0).then_some((taken, request.messages.len()));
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
            let room = turns + 1 < budget.turns && spent(&usage) < budget.tokens;
            if ended == Some(Finish::Done) && !wrapping && room && !host.cancelled() {
                let added = host.added(true);
                if !added.is_empty() {
                    match request.messages.last_mut() {
                        Some(last) if last.role == Role::User => last.content.extend(added),
                        _ => request.messages.push(Message {
                            role: Role::User,
                            content: added,
                        }),
                    }
                    continue;
                }
            }
            return finish(
                request,
                compactor,
                usage,
                turns,
                ended.unwrap_or(Finish::Done),
                None,
            );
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
                pictures: outcome.pictures,
            });
        }
        if !stopped && !wrapping {
            results.extend(host.added(false));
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
            return finish(request, compactor, usage, turns, Finish::Stopped, None);
        }
        if out_of_budget || turns >= budget.turns {
            return finish(request, compactor, usage, turns, Finish::Budget, None);
        }
        if let Some(ended) = ended {
            return finish(request, compactor, usage, turns, ended, None);
        }
    }
}

#[cfg(test)]
#[path = "agent_test.rs"]
mod tests;
