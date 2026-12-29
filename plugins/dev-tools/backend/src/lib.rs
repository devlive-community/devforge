//! The Developer Tools plugin's code: classes made from JSON (see [`classes`]), a regular
//! expression tried on a text (see [`regex`]), conversions (see [`convert`]), cron expressions
//! (see [`cron`]) and JSON Web Tokens (see [`jwt`]). Nothing leaves this computer.

pub mod classes;
pub mod convert;
pub mod cron;
pub mod json;
pub mod jwt;
pub mod regex;
pub mod words;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin, UiCaller};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
struct ClassesArgs {
    json: String,
    name: String,
    target: classes::Target,
}

#[derive(Debug, Deserialize)]
struct ConvertArgs {
    how: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct CronArgs {
    text: String,
    dialect: cron::Dialect,
}

#[derive(Debug, Deserialize)]
struct JwtArgs {
    text: String,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// Answers the window's call `method`.
pub fn answer(method: &str, params: Value) -> Result<Value> {
    match method {
        "classes" => {
            let args: ClassesArgs = parse(params)?;
            let code = classes::write(&json::read(&args.json)?, &args.name, args.target)?;
            Ok(json!({ "text": code }))
        }
        "regex" => regex::tried(&parse(params)?),
        "convert" => {
            let args: ConvertArgs = parse(params)?;
            convert::convert(&args.how, &args.text, &jiff::tz::TimeZone::system())
        }
        "cron" => {
            let args: CronArgs = parse(params)?;
            cron::explained(&args.text, args.dialect, &jiff::ZonedDateTime::now())
        }
        "jwt" => {
            let args: JwtArgs = parse(params)?;
            jwt::opened(
                &args.text,
                &jiff::tz::TimeZone::system(),
                jiff::Timestamp::now(),
            )
        }
        _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
    }
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ToolsPlugin;

impl Plugin for ToolsPlugin {
    fn ui_request(&self, _: &Cx, _: &UiCaller, method: &str, params: Value) -> Result<Value> {
        answer(method, params)
    }
}
