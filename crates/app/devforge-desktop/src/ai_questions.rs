//! Questions an agent asks the user while it works: a few, each with choices, answered on one
//! card. The IDE's own agent asks with the tool `ask_user`; Claude Code and Codex have ways of
//! their own, which are told alike here.

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;
use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};

/// The tool's name.
pub const TOOL: &str = "ask_user";
/// The most questions at once, and choices of one.
const QUESTIONS: usize = 4;
const CHOICES: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    #[serde(default)]
    pub options: Vec<Choice>,
    /// Whether more than one may be chosen.
    #[serde(default)]
    pub multiple: bool,
    /// Whether the answer is not to be shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

#[derive(Deserialize)]
struct Input {
    questions: Vec<Question>,
}

/// The questions of a call of [`TOOL`]. Errors: `ai.tool-input-invalid` (`reason`).
pub fn questions(input: &Value) -> Result<Vec<Question>> {
    let invalid = |reason: String| Error::new("ai.tool-input-invalid").with("reason", reason);
    let Input { questions } =
        serde_json::from_value(input.clone()).map_err(|e| invalid(e.to_string()))?;
    if !(1..=QUESTIONS).contains(&questions.len()) {
        return Err(invalid(format!("1 to {QUESTIONS} questions")));
    }
    if questions.iter().any(|q| q.options.len() > CHOICES) {
        return Err(invalid(format!("at most {CHOICES} options")));
    }
    Ok(questions)
}

/// What the model is told of `answers`, one list for each question; an empty one was skipped.
/// The card reads it again (`answersOf` in frontend/app/src/ai/questions.ts).
pub fn told(input: &Value, answers: &[Vec<String>]) -> String {
    let asked = questions(input).unwrap_or_default();
    let list: Vec<Value> = asked
        .iter()
        .enumerate()
        .map(|(i, question)| {
            let given = answers.get(i).map(Vec::as_slice).unwrap_or_default();
            if given.is_empty() {
                json!({ "question": question.question, "skipped": true })
            } else {
                json!({ "question": question.question, "answers": given })
            }
        })
        .collect();
    Value::Array(list).to_string()
}

/// Asks the user. The run it is called in waits for the answers (`RunHost::decide`); run as a
/// tool, nobody is there to answer.
pub struct AskUser;

impl AgentTool for AskUser {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: TOOL.into(),
                description: "Ask the user, and wait for the answer, when what they want is open \
                    in a way that changes the result and neither the task nor the project tells. \
                    Ask everything at once, before you change anything, with 2 to 4 choices each, \
                    the one you would take first. The user can always write an answer of their \
                    own. Do not ask what you can find out, nor for leave to go on. A skipped \
                    question is yours to decide: say at the end what you assumed."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "questions": {
                        "type": "array",
                        "description": "1 to 4 questions.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "question": { "type": "string", "minLength": 1 },
                                "options": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "label": { "type": "string", "minLength": 1, "description": "A few words." },
                                            "description": { "type": "string", "description": "What choosing it means." }
                                        },
                                        "required": ["label"],
                                        "additionalProperties": false
                                    }
                                },
                                "multiple": { "type": "boolean", "description": "Whether several may be chosen." }
                            },
                            "required": ["question", "options"],
                            "additionalProperties": false
                        }
                    } },
                    "required": ["questions"],
                    "additionalProperties": false
                }),
            },
            risk: Risk::Read,
        }
    }

    fn run(&self, _cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer> {
        questions(input)?;
        Ok(ToolAnswer {
            text: told(input, &[]),
            ..ToolAnswer::default()
        })
    }
}

/// The name of Claude Code's tool that asks.
pub const CLAUDE: &str = "AskUserQuestion";

/// The questions of a call of Claude Code's tool.
pub fn of_claude(input: &Value) -> Vec<Question> {
    let all = input["questions"].as_array().into_iter().flatten();
    all.filter_map(|one| {
        Some(Question {
            question: one["question"].as_str()?.to_string(),
            options: choices(&one["options"]),
            multiple: one["multiSelect"] == true,
            secret: false,
        })
    })
    .collect()
}

/// What its call is given with `answers` in it: by question, several joined.
pub fn to_claude(input: &Value, answers: &[Vec<String>]) -> Value {
    let given: Map<String, Value> = of_claude(input)
        .into_iter()
        .zip(answers)
        .filter(|(_, given)| !given.is_empty())
        .map(|(question, given)| (question.question, given.join(", ").into()))
        .collect();
    let mut input = input.clone();
    input["answers"] = Value::Object(given);
    input
}

/// The questions of Codex's `item/tool/requestUserInput`.
pub fn of_codex(params: &Value) -> Vec<Question> {
    let all = params["questions"].as_array().into_iter().flatten();
    all.map(|one| Question {
        question: one["question"].as_str().unwrap_or_default().to_string(),
        options: choices(&one["options"]),
        multiple: false,
        secret: one["isSecret"] == true,
    })
    .collect()
}

/// The answer to it: by the question's id.
pub fn to_codex(params: &Value, answers: &[Vec<String>]) -> Value {
    let all = params["questions"].as_array().into_iter().flatten();
    let given: Map<String, Value> = all
        .zip(answers)
        .filter(|(_, given)| !given.is_empty())
        .filter_map(|(one, given)| Some((one["id"].as_str()?.into(), json!({ "answers": given }))))
        .collect();
    json!({ "answers": given })
}

fn choices(options: &Value) -> Vec<Choice> {
    let all = options.as_array().into_iter().flatten();
    all.filter_map(|one| {
        Some(Choice {
            label: one["label"].as_str()?.to_string(),
            description: one["description"]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(ToString::to_string),
        })
    })
    .collect()
}

#[cfg(test)]
#[path = "ai_questions_test.rs"]
mod tests;
