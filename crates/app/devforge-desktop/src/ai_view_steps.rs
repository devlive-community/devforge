//! What the agent does in a page it looks at: clicks, fields it fills in and keys, as a user's
//! hands would do them, so that the page's own handlers run.

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

/// Answers with an object of the functions the steps ask.
const PAGE: &str = include_str!("ai_view_page.js");

/// One thing done in the page.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    pub action: Action,
    /// What it is done to: its name for users, or `css=` and a selector.
    #[serde(default)]
    pub target: String,
    /// What is filled in, the option chosen, the key pressed, where it is dragged to or the
    /// project's file that is uploaded.
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Click,
    Fill,
    Select,
    Press,
    Drag,
    Upload,
}

/// The schema of a step, for the model.
pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["click", "fill", "select", "press", "drag", "upload"] },
            "target": { "type": "string" },
            "text": { "type": "string" }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

/// The expression that calls `function` of the page's with `arguments`.
pub fn asking(function: &str, arguments: &[&str]) -> String {
    let arguments = arguments
        .iter()
        // Valid in JSON, line ends in older scripts.
        .map(|text| json!(text).to_string().replace('\u{2028}', "\\u2028"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{}.{function}({arguments})", PAGE.trim_end())
}

impl Step {
    /// Errors: `ai.tool-input-invalid` (`reason`).
    pub fn check(&self) -> Result<()> {
        let wrong = |reason: &str| Err(Error::new("ai.tool-input-invalid").with("reason", reason));
        match self.action {
            Action::Press if key(&self.text).is_none() => wrong(
                "press takes text: Enter, Tab, Escape, Backspace, Delete, Space, ArrowUp, \
                 ArrowDown, ArrowLeft, ArrowRight, Home, End, PageUp or PageDown",
            ),
            Action::Press => Ok(()),
            _ if self.target.trim().is_empty() => wrong("the step needs a target"),
            Action::Drag if self.text.trim().is_empty() => {
                wrong("drag takes text: what to drop it on, named as a target")
            }
            Action::Upload if self.text.trim().is_empty() => {
                wrong("upload takes text: the path of a file in the project")
            }
            _ => Ok(()),
        }
    }

    /// The step in words, for the model.
    pub fn told(&self) -> String {
        match self.action {
            Action::Click => format!("click {:?}", self.target),
            Action::Fill => format!("fill {:?}", self.target),
            Action::Select => format!("select {:?} in {:?}", self.text, self.target),
            Action::Press => format!("press {}", self.text),
            Action::Drag => format!("drag {:?} onto {:?}", self.target, self.text),
            Action::Upload => format!("upload {} to {:?}", self.text, self.target),
        }
    }
}

/// Why the page could not do a step, in words for the model; none when it did. Whether it is
/// worth trying again as the page goes on.
pub fn problem(answer: &Value) -> Option<(String, bool)> {
    let text = |key: &str| answer[key].as_str().unwrap_or_default();
    let said = match answer["problem"].as_str()? {
        "missing" => ("nothing on the page has that name".to_string(), true),
        "several" => (
            format!(
                "{} elements have that name; name one with css= and a selector",
                answer["count"]
            ),
            true,
        ),
        "disabled" => ("it is disabled".into(), true),
        "covered" => (format!("{:?} lies over it", text("by")), true),
        "not-text" => ("it takes no text".into(), false),
        "not-select" => (
            "it is no select element: click it and then the option".into(),
            false,
        ),
        "value" => (
            match answer["options"].as_array() {
                Some(options) => format!("it has no such option, only {}", json!(options)),
                None => "it does not take that value".into(),
            },
            false,
        ),
        other => (other.to_string(), false),
    };
    Some(said)
}

/// The fields of the browser's key event for `name`: its `key`, `code`, number and the text it
/// types.
pub fn key(name: &str) -> Option<(&'static str, &'static str, u32, &'static str)> {
    Some(match name {
        "Enter" => ("Enter", "Enter", 13, "\r"),
        "Tab" => ("Tab", "Tab", 9, ""),
        "Escape" => ("Escape", "Escape", 27, ""),
        "Backspace" => ("Backspace", "Backspace", 8, ""),
        "Delete" => ("Delete", "Delete", 46, ""),
        "Space" => (" ", "Space", 32, " "),
        "ArrowUp" => ("ArrowUp", "ArrowUp", 38, ""),
        "ArrowDown" => ("ArrowDown", "ArrowDown", 40, ""),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37, ""),
        "ArrowRight" => ("ArrowRight", "ArrowRight", 39, ""),
        "Home" => ("Home", "Home", 36, ""),
        "End" => ("End", "End", 35, ""),
        "PageUp" => ("PageUp", "PageUp", 33, ""),
        "PageDown" => ("PageDown", "PageDown", 34, ""),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "ai_view_steps_test.rs"]
mod tests;
