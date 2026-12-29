//! What the agents tell of themselves besides their work, each in its own way: the models one
//! can choose, and what a session took. And how a task with pictures is put to them.

use devforge_ai::Picture;
use serde::Serialize;
use serde_json::{Value, json};

use crate::ai_installed::Speaks;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The models an agent offers; none when it tells of none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Models {
    pub current: Option<String>,
    pub list: Vec<Model>,
    /// The agent's id of its option for the model, where that is one of its options.
    #[serde(skip)]
    pub option: Option<String>,
}

fn models(all: &Value, id: &str, name: &str) -> Vec<Model> {
    let all = all.as_array().into_iter().flatten();
    all.filter_map(|one| {
        let id = one[id].as_str()?;
        Some(Model {
            id: id.to_string(),
            name: one[name].as_str().unwrap_or(id).to_string(),
            description: one["description"]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(ToString::to_string),
        })
    })
    .collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(ToString::to_string)
}

/// Those in Claude Code's answer to `initialize`; the first is what it uses by itself.
pub fn models_of_claude(answer: &Value) -> Models {
    let list = models(&answer["models"], "value", "displayName");
    Models {
        current: list.first().map(|model| model.id.clone()),
        list,
        option: None,
    }
}

/// Those in Codex's answer to `model/list`; `used` is the thread's.
pub fn models_of_codex(answer: &Value, used: &Value) -> Models {
    let shown: Vec<Value> = answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["hidden"] != true)
        .cloned()
        .collect();
    let default = shown.iter().find(|model| model["isDefault"] == true);
    Models {
        current: text(used).or_else(|| default.and_then(|model| text(&model["model"]))),
        list: models(&json!(shown), "model", "displayName"),
        option: None,
    }
}

/// Those of a session of the Agent Client Protocol: one of its options, or a list of its own.
pub fn models_of_acp(made: &Value) -> Models {
    let mut options = made["configOptions"].as_array().into_iter().flatten();
    if let Some(option) = options.find(|option| option["category"] == "model") {
        // They can come in groups.
        let all = option["options"].as_array().into_iter().flatten();
        let flat: Vec<Value> = all
            .flat_map(|one| match one["options"].as_array() {
                Some(group) => group.clone(),
                None => vec![one.clone()],
            })
            .collect();
        return Models {
            current: text(&option["currentValue"]),
            list: models(&json!(flat), "value", "name"),
            option: text(&option["id"]),
        };
    }
    let told = &made["models"];
    Models {
        current: text(&told["currentModelId"]),
        list: models(&told["availableModels"], "modelId", "name"),
        option: None,
    }
}

/// What a session took so far, as far as its agent tells.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Spent {
    /// Tokens sent, those read from a cache included, and those written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    /// Tokens of the context that are taken, and all there are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// What Claude Code tells at the end of a turn: sums of the whole session, by model.
pub fn spent_of_claude(result: &Value) -> Option<Spent> {
    let used = result["modelUsage"].as_object()?;
    let sum = |keys: &[&str]| -> u64 {
        let all = used.values();
        all.flat_map(|one| keys.iter().filter_map(|key| one[*key].as_u64()))
            .sum()
    };
    let cost = result["total_cost_usd"].as_f64();
    Some(Spent {
        input: Some(sum(&[
            "inputTokens",
            "cacheReadInputTokens",
            "cacheCreationInputTokens",
        ])),
        output: Some(sum(&["outputTokens"])),
        currency: cost.map(|_| "USD".to_string()),
        cost,
        ..Spent::default()
    })
}

/// What Codex tells in `thread/tokenUsage/updated`.
pub fn spent_of_codex(params: &Value) -> Option<Spent> {
    let usage = &params["tokenUsage"];
    Some(Spent {
        input: Some(usage["total"]["inputTokens"].as_u64()?),
        output: usage["total"]["outputTokens"].as_u64(),
        // The last request had all of the context in it.
        used: usage["last"]["totalTokens"].as_u64(),
        size: usage["modelContextWindow"].as_u64(),
        ..Spent::default()
    })
}

/// What an update of the Agent Client Protocol tells, if it is of that.
pub fn spent_of_acp(update: &Value) -> Option<Spent> {
    (update["sessionUpdate"] == "usage_update").then(|| Spent {
        used: update["used"].as_u64(),
        size: update["size"].as_u64(),
        cost: update["cost"]["amount"].as_f64(),
        currency: text(&update["cost"]["currency"]),
        ..Spent::default()
    })
}

/// The task `text` with `images`, as the agent takes it.
pub fn content(speaks: Speaks, words: &str, images: &[Picture]) -> Value {
    let pictures = images.iter().map(|picture| match speaks {
        Speaks::Claude => json!({ "type": "image", "source": {
            "type": "base64", "media_type": picture.media_type, "data": picture.data
        } }),
        Speaks::Codex => json!({
            "type": "image",
            "url": format!("data:{};base64,{}", picture.media_type, picture.data),
        }),
        Speaks::Acp => json!({
            "type": "image", "mimeType": picture.media_type, "data": picture.data
        }),
    });
    pictures
        .chain([json!({ "type": "text", "text": words })])
        .collect()
}

#[cfg(test)]
#[path = "ai_acp_told_test.rs"]
mod tests;
