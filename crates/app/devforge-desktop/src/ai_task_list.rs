//! The list of steps an agent keeps of a longer task. The window shows the last one it gave
//! (`tasksOf` in frontend/app/src/ai/agentModel.ts reads it from the call).

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;
use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};

/// The tool's name.
pub const TOOL: &str = "update_tasks";

/// The most steps a list has.
const STEPS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Status {
    Pending,
    Active,
    Done,
}

#[derive(Deserialize)]
struct Step {
    title: String,
    status: Status,
}

#[derive(Deserialize)]
struct Input {
    tasks: Vec<Step>,
}

/// Shows the user the steps of the task.
pub struct UpdateTasks;

impl AgentTool for UpdateTasks {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: TOOL.into(),
                description: "Keep the list of steps the user sees while you work. Use it for \
                    a task of three steps or more: give the whole list each time, one step \
                    active, and call it again as soon as a step is done or the plan changes. \
                    Not for small tasks."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "tasks": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string", "minLength": 1 },
                                "status": { "type": "string", "enum": ["pending", "active", "done"] }
                            },
                            "required": ["title", "status"],
                            "additionalProperties": false
                        }
                    } },
                    "required": ["tasks"],
                    "additionalProperties": false
                }),
            },
            risk: Risk::Read,
        }
    }

    fn run(&self, _cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let invalid = |reason: String| Error::new("ai.tool-input-invalid").with("reason", reason);
        let Input { tasks } =
            serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
        if tasks.len() > STEPS {
            return Err(invalid(format!("at most {STEPS} steps")));
        }
        let left: Vec<&str> = tasks
            .iter()
            .filter(|step| step.status != Status::Done)
            .map(|step| step.title.as_str())
            .collect();
        Ok(ToolAnswer {
            text: if left.is_empty() {
                "All steps are done.".into()
            } else {
                format!("Left: {}", left.join("; "))
            },
            files: Vec::new(),
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

#[cfg(test)]
#[path = "ai_task_list_test.rs"]
mod tests;
