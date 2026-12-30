//! The OpenAI-compatible plugin's code: models of services speaking the OpenAI chat completions
//! protocol (`aiProvider`), and their keys on the Accounts page (`account`).
//!
//! Each provider is a service at an address: OpenAI, DeepSeek, Qwen, Kimi and GLM at theirs,
//! local models and a custom endpoint at the addresses the settings give. The provider's code
//! answers `stream` (sending `ai/delta` notes, stopped by the event `ai/cancel`), `models`
//! (`GET <base>/models`) and `fim` (`POST …/completions` with a suffix, where the service has
//! it). Keys are kept per host as the secret `key:<host>`; local models need none.
//!
//! Everything goes through the IDE's network (see [`Net`]), so proxies and granted hosts apply.

pub mod wire;

use std::collections::HashSet;
use std::sync::Mutex;

use devforge_ai::{Delta, FimRequest, Request};
use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin, SendRequest, Sent, StreamEnd, StreamPart, StreamRequest};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::wire::{Dialect, Reader};

/// The settings giving the addresses of local models and of the custom endpoint.
pub const LOCAL_URL: &str = "ai-openai-compatible.localUrl";
pub const CUSTOM_URL: &str = "ai-openai-compatible.customUrl";
pub const CUSTOM_FIM: &str = "ai-openai-compatible.customFim";
pub const EMBEDDINGS_URL: &str = "ai-openai-compatible.embeddingsUrl";
pub const STEPFUN_BILLING: &str = "ai-openai-compatible.stepfunBilling";
/// Where the Step Plan is used: what it includes does not count at the usual address.
const STEP_PLAN: &str = "https://api.stepfun.com/step_plan/v1";
/// The secret listing the hosts with a key.
const HOSTS: &str = "hosts";
/// The longest one answer may take, in milliseconds.
const ANSWER_LIMIT_MS: u64 = 60 * 60 * 1000;

/// A service the plugin knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub id: &'static str,
    /// The address before `/chat/completions`; empty when a setting gives it.
    pub base: &'static str,
    /// Where it fills in the middle, if it does.
    pub fim: Option<&'static str>,
    /// Whether it answers without a key.
    pub keyless: bool,
    pub dialect: Dialect,
    /// Where a key is made.
    pub key_page: Option<&'static str>,
}

pub const SERVICES: [Service; 9] = [
    Service {
        id: "openai",
        base: "https://api.openai.com/v1",
        fim: None,
        keyless: false,
        dialect: Dialect { openai: true },
        key_page: Some("https://platform.openai.com/api-keys"),
    },
    Service {
        id: "deepseek",
        base: "https://api.deepseek.com/v1",
        fim: Some("https://api.deepseek.com/beta/completions"),
        keyless: false,
        dialect: Dialect { openai: false },
        key_page: Some("https://platform.deepseek.com/api_keys"),
    },
    Service {
        id: "qwen",
        base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        fim: None,
        keyless: false,
        dialect: Dialect { openai: false },
        key_page: None,
    },
    Service {
        id: "moonshot",
        base: "https://api.moonshot.cn/v1",
        fim: None,
        keyless: false,
        dialect: Dialect { openai: false },
        key_page: None,
    },
    Service {
        id: "zhipu",
        base: "https://open.bigmodel.cn/api/paas/v4",
        fim: None,
        keyless: false,
        dialect: Dialect { openai: false },
        key_page: None,
    },
    Service {
        id: "stepfun",
        base: "https://api.stepfun.com/v1",
        fim: None,
        keyless: false,
        dialect: Dialect { openai: false },
        key_page: Some("https://platform.stepfun.com/interface-key"),
    },
    Service {
        id: "local",
        base: "",
        fim: Some(""),
        keyless: true,
        dialect: Dialect { openai: false },
        key_page: None,
    },
    Service {
        id: "custom",
        base: "",
        fim: None,
        keyless: true,
        dialect: Dialect { openai: false },
        key_page: None,
    },
    Service {
        id: "embeddings",
        base: "",
        fim: None,
        keyless: true,
        dialect: Dialect { openai: false },
        key_page: None,
    },
];

/// The lowercase host of an `http(s)` URL.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?,
        None => host.split(':').next()?,
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The IDE's network and what the plugin keeps, or stand-ins in tests.
pub trait Env {
    fn stream(
        &self,
        request: &StreamRequest,
        each: &mut dyn FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd>;
    fn http(&self, request: &SendRequest) -> Result<Sent>;
    fn setting(&self, key: &str) -> Option<Value>;
    fn secret(&self, name: &str) -> Result<Option<String>>;
    fn set_secret(&self, name: &str, value: &str) -> Result<()>;
    fn delete_secret(&self, name: &str) -> Result<()>;
    fn note(&self, method: &str, params: Value);
    /// Whether the call this runs in was cancelled.
    fn cancelled(&self) -> bool;
}

impl Env for Cx {
    fn stream(
        &self,
        request: &StreamRequest,
        each: &mut dyn FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd> {
        self.host().stream(request, each)
    }

    fn http(&self, request: &SendRequest) -> Result<Sent> {
        self.host().http(request)
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.host().setting(key).ok().flatten()
    }

    fn secret(&self, name: &str) -> Result<Option<String>> {
        self.host().secret(name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        self.host().set_secret(name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<()> {
        self.host().delete_secret(name)
    }

    fn note(&self, method: &str, params: Value) {
        let _ = self.host().notify(method, params);
    }

    fn cancelled(&self) -> bool {
        Cx::cancelled(self)
    }
}

/// Where a service is reached, as configured now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub service: Service,
    pub base: String,
    pub fim: Option<String>,
    pub key: Option<String>,
}

fn text_setting(env: &dyn Env, key: &str) -> Option<String> {
    env.setting(key)
        .and_then(|v| {
            v.as_str()
                .map(|s| s.trim().trim_end_matches('/').to_string())
        })
        .filter(|s| !s.is_empty())
}

fn secret_name(host: &str) -> String {
    format!("key:{host}")
}

/// The address of `service`, as configured; none when it is not.
fn base_of(env: &dyn Env, service: &Service) -> Option<String> {
    match service.id {
        "local" => text_setting(env, LOCAL_URL),
        "custom" => text_setting(env, CUSTOM_URL),
        "embeddings" => text_setting(env, EMBEDDINGS_URL),
        "stepfun" if text_setting(env, STEPFUN_BILLING).as_deref() == Some("plan") => {
            Some(STEP_PLAN.to_string())
        }
        _ => Some(service.base.to_string()),
    }
}

/// The endpoint of the provider `id` (the provider's id as the plugin names it). Errors:
/// `ai.provider-unknown`, `ai.not-configured` without an address, `ai.signed-out` without the
/// key the service needs.
pub fn endpoint(env: &dyn Env, id: &str) -> Result<Endpoint> {
    let service = SERVICES
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| Error::new("ai.provider-unknown").with("provider", id))?;
    let base =
        base_of(env, &service).ok_or_else(|| Error::new("ai.not-configured").with("role", id))?;
    let fim = match (service.id, service.fim) {
        ("custom", _) => env
            .setting(CUSTOM_FIM)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            .then(|| format!("{base}/completions")),
        (_, Some("")) => Some(format!("{base}/completions")),
        (_, fim) => fim.map(str::to_string),
    };
    let host = host_of(&base).unwrap_or_default();
    let key = env.secret(&secret_name(&host))?;
    if key.is_none() && !service.keyless {
        return Err(Error::new("ai.signed-out").with("provider", host));
    }
    Ok(Endpoint {
        service,
        base,
        fim,
        key,
    })
}

fn headers(endpoint: &Endpoint) -> Vec<(String, String)> {
    let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
    if let Some(key) = &endpoint.key {
        headers.push(("authorization".into(), format!("Bearer {key}")));
    }
    headers
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// What the core sends to stream an answer.
#[derive(Debug, Deserialize)]
pub struct StreamArgs {
    pub stream: String,
    pub model: String,
    pub request: Request,
}

/// What the core sends to fill in the middle.
#[derive(Debug, Deserialize)]
pub struct FimArgs {
    pub model: String,
    pub request: FimRequest,
}

/// What the core sends to turn texts into vectors.
#[derive(Debug, Deserialize)]
pub struct EmbedArgs {
    pub model: String,
    pub texts: Vec<String>,
}

/// Streams the answer at `endpoint` to `args`, handing `emit` the deltas of each chunk, until it
/// ends, fails or `stopped` says so.
pub fn answer(
    env: &dyn Env,
    endpoint: &Endpoint,
    args: &StreamArgs,
    stopped: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(Vec<Delta>),
) -> Result<Value> {
    let body = wire::body(&args.model, &args.request, endpoint.service.dialect);
    let request = StreamRequest {
        method: "POST".into(),
        url: format!("{}/chat/completions", endpoint.base),
        headers: headers(endpoint),
        body: Some(body.to_string()),
        sse: true,
        timeout_ms: Some(ANSWER_LIMIT_MS),
        on_behalf_of: None,
    };
    let mut reader = Reader::default();
    let mut refused: Option<(u16, Option<String>, String)> = None;
    let mut failed: Option<Error> = None;
    env.stream(&request, &mut |part| {
        if stopped() {
            return false;
        }
        match part {
            StreamPart::Head {
                status, headers, ..
            } => {
                if !(200..300).contains(&status) {
                    let wait = header(&headers, "retry-after").map(str::to_string);
                    refused = Some((status, wait, String::new()));
                }
                true
            }
            StreamPart::Data(text) => {
                if let Some((_, _, body)) = refused.as_mut() {
                    body.push_str(&text);
                }
                true
            }
            StreamPart::Event { data, .. } => {
                if data.trim() == "[DONE]" {
                    return true;
                }
                let chunk = match serde_json::from_str::<Value>(&data) {
                    Ok(chunk) => chunk,
                    Err(_) => return true,
                };
                match reader.chunk(&chunk) {
                    Ok(deltas) => {
                        if !deltas.is_empty() {
                            emit(deltas);
                        }
                        true
                    }
                    Err(error) => {
                        failed = Some(error);
                        false
                    }
                }
            }
        }
    })?;
    if stopped() {
        return Err(Error::cancelled());
    }
    if let Some((status, wait, body)) = refused {
        return Err(wire::status_error(status, &body, wait.as_deref()));
    }
    if let Some(error) = failed {
        return Err(error);
    }
    let end = reader.finish();
    if !end.is_empty() {
        emit(end);
    }
    Ok(json!({}))
}

fn send(
    env: &dyn Env,
    endpoint: &Endpoint,
    method: &str,
    url: String,
    body: Option<Value>,
) -> Result<Value> {
    let sent = env.http(&SendRequest {
        method: method.into(),
        url,
        headers: headers(endpoint),
        body: body.map(|b| b.to_string()),
        max_bytes: Some(8 << 20),
        ..Default::default()
    })?;
    if !(200..300).contains(&sent.status) {
        return Err(wire::status_error(
            sent.status,
            &sent.body,
            header(&sent.headers, "retry-after"),
        ));
    }
    serde_json::from_str(&sent.body)
        .map_err(|e| Error::new("ai.stream-invalid").with("reason", e.to_string()))
}

/// The models the endpoint lists.
pub fn models(env: &dyn Env, endpoint: &Endpoint) -> Result<Value> {
    let answer = send(
        env,
        endpoint,
        "GET",
        format!("{}/models", endpoint.base),
        None,
    )?;
    serde_json::to_value(wire::models(&answer, endpoint.fim.is_some()))
        .map_err(|e| Error::new("ai.stream-invalid").with("reason", e.to_string()))
}

/// The vectors the endpoint makes of the texts of `args`.
pub fn embed(env: &dyn Env, endpoint: &Endpoint, args: &EmbedArgs) -> Result<Value> {
    let answer = send(
        env,
        endpoint,
        "POST",
        format!("{}/embeddings", endpoint.base),
        Some(json!({ "model": args.model, "input": args.texts, "encoding_format": "float" })),
    )?;
    wire::embeddings(&answer)
}

/// What the endpoint fills in for `args`. Errors: `ai.fim-unsupported` where it has no
/// fill-in-the-middle.
pub fn fim(env: &dyn Env, endpoint: &Endpoint, args: &FimArgs) -> Result<Value> {
    let url = endpoint.fim.clone().ok_or_else(|| {
        Error::new("ai.fim-unsupported")
            .with("provider", endpoint.service.id)
            .with("model", args.model.as_str())
    })?;
    let answer = send(
        env,
        endpoint,
        "POST",
        url,
        Some(wire::fim_body(&args.model, &args.request)),
    )?;
    Ok(json!({ "text": wire::fim_text(&answer)? }))
}

fn hosts(env: &dyn Env) -> Result<Vec<String>> {
    Ok(env
        .secret(HOSTS)?
        .and_then(|list| serde_json::from_str(&list).ok())
        .unwrap_or_default())
}

fn set_hosts(env: &dyn Env, hosts: &[String]) -> Result<()> {
    env.set_secret(HOSTS, &json!(hosts).to_string())
}

fn account(host: &str, key: &str) -> Value {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    json!({ "id": host, "host": host, "login": format!("…{tail}") })
}

/// The service whose address is on `host`, if one is.
fn service_on(env: &dyn Env, host: &str) -> Option<Endpoint> {
    SERVICES.iter().find_map(|service| {
        let base = base_of(env, service)?;
        (host_of(&base).as_deref() == Some(host)).then(|| Endpoint {
            service: service.clone(),
            base,
            fim: None,
            key: None,
        })
    })
}

/// The methods of the accounts code.
pub fn accounts(env: &dyn Env, method: &str, args: &Value) -> Result<Value> {
    let host = || {
        args["host"]
            .as_str()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .ok_or_else(|| Error::new("accounts.host-required"))
    };
    match method {
        "accounts" => {
            let service = args["service"].as_str().unwrap_or_default();
            let mut list = Vec::new();
            for host in hosts(env)? {
                let on = service_on(env, &host).map(|e| e.service.id);
                let mine = match on {
                    Some(id) => id == service,
                    None => service == "custom",
                };
                if let (true, Some(key)) = (mine, env.secret(&secret_name(&host))?) {
                    list.push(account(&host, &key));
                }
            }
            Ok(Value::Array(list))
        }
        "signInMethods" => {
            let page = host()
                .ok()
                .and_then(|h| service_on(env, &h))
                .and_then(|e| e.service.key_page);
            Ok(json!({ "device": false, "tokenPage": page }))
        }
        "tokenSignIn" => {
            let host = host()?;
            let key = args["token"].as_str().map(str::trim).unwrap_or_default();
            if key.is_empty() {
                return Err(Error::new("ai.unauthorized").with("reason", "no key"));
            }
            let mut endpoint = service_on(env, &host).unwrap_or_else(|| Endpoint {
                service: SERVICES
                    .iter()
                    .find(|s| s.id == "custom")
                    .cloned()
                    .unwrap_or_else(|| SERVICES[SERVICES.len() - 1].clone()),
                base: format!("https://{host}/v1"),
                fim: None,
                key: None,
            });
            endpoint.key = Some(key.to_string());
            match send(
                env,
                &endpoint,
                "GET",
                format!("{}/models", endpoint.base),
                None,
            ) {
                Ok(_) => {}
                // Taken, though the list is not where it was looked for.
                Err(error) if error.code() == "ai.request-invalid" => {}
                Err(error) => return Err(error),
            }
            env.set_secret(&secret_name(&host), key)?;
            let mut known = hosts(env)?;
            if !known.contains(&host) {
                known.push(host.clone());
                set_hosts(env, &known)?;
            }
            Ok(account(&host, key))
        }
        "signOut" => {
            let host = args["id"].as_str().unwrap_or_default().to_string();
            env.delete_secret(&secret_name(&host))?;
            let known: Vec<String> = hosts(env)?.into_iter().filter(|h| *h != host).collect();
            set_hosts(env, &known)?;
            Ok(Value::Null)
        }
        "credential" => Ok(Value::Null),
        _ => Err(Error::new("plugin.extension.unsupported")
            .with("implementation", "accounts")
            .with("method", method)),
    }
}

#[derive(Debug, Default)]
pub struct CompatiblePlugin {
    /// The streams the IDE asked to stop.
    stopped: Mutex<HashSet<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl CompatiblePlugin {
    /// The provider methods, for the provider `id`.
    pub fn provider(&self, env: &dyn Env, method: &str, args: Value) -> Result<Value> {
        let invalid =
            |e: serde_json::Error| Error::new("ai.request-invalid").with("reason", e.to_string());
        let id = args["provider"].as_str().unwrap_or_default().to_string();
        match method {
            "stream" => {
                let args: StreamArgs = serde_json::from_value(args).map_err(invalid)?;
                let endpoint = endpoint(env, &id)?;
                let name = args.stream.clone();
                let stopped = || env.cancelled() || lock(&self.stopped).contains(&name);
                let outcome = answer(env, &endpoint, &args, &stopped, &mut |deltas| {
                    env.note("ai/delta", json!({ "stream": name, "deltas": deltas }));
                });
                lock(&self.stopped).remove(&name);
                outcome
            }
            "models" => models(env, &endpoint(env, &id)?),
            "embed" => {
                let args: EmbedArgs = serde_json::from_value(args).map_err(invalid)?;
                embed(env, &endpoint(env, &id)?, &args)
            }
            "fim" => {
                let args: FimArgs = serde_json::from_value(args).map_err(invalid)?;
                fim(env, &endpoint(env, &id)?, &args)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", "provider")
                .with("method", method)),
        }
    }
}

impl Plugin for CompatiblePlugin {
    fn event(&self, _cx: &Cx, topic: &str, event: Value) {
        if topic == "ai/cancel"
            && let Some(stream) = event["stream"].as_str()
        {
            lock(&self.stopped).insert(stream.to_string());
        }
    }

    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match implementation {
            "provider" => self.provider(cx, method, args),
            "accounts" => accounts(cx, method, &args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
