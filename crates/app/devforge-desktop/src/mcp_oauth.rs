//! Signing in to MCP servers reached over HTTP that ask for it: OAuth 2.1 with PKCE, as the
//! protocol's authorization part has it. The server names who signs users in, DevForge
//! registers itself there, the user signs in in their browser, and what comes back arrives at
//! an address of this machine only. The tokens are kept in the system's credential store, never
//! in the settings, and are renewed when they run out.
//!
//! It is only ever started by the user, never by a server's answer.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_settings::{SecretKey, SecretStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::mcp::{Answered, Post};

/// How long the user has to sign in.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// A token is renewed when it has less than this left.
const EARLY: u64 = 30;
/// The most characters of one entry of the credential store: Windows takes no long ones.
const PIECE: usize = 1000;
/// The most of a browser's request read.
const REQUEST_LIMIT: usize = 16 * 1024;

type HttpSend = dyn Fn(&Post) -> Result<Answered> + Send + Sync;

/// What is kept of having signed in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Tokens {
    access: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh: Option<String>,
    /// In seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires: Option<u64>,
    client: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    resource: String,
    token_endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revocation_endpoint: Option<String>,
}

/// What the user set for a server instead of having it found out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OauthConfig {
    /// An application registered before, where none can register itself.
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// What the browser shows once it is over.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Told {
    #[serde(default)]
    pub done: String,
    #[serde(default)]
    pub failed: String,
}

/// Where users are signed in.
struct Authority {
    authorization: String,
    token: String,
    registration: Option<String>,
    revocation: Option<String>,
    issuer: String,
    resource: String,
    scopes: Vec<String>,
}

type Held = Arc<Mutex<Option<Option<Tokens>>>>;

/// The sign-ins of the MCP servers, by the servers' addresses.
pub struct SignIns {
    secrets: Arc<dyn SecretStore>,
    send: Arc<HttpSend>,
    /// What was read from the store. One lock for each server, held while its token is renewed:
    /// a renewal can be used only once.
    held: Mutex<HashMap<String, Held>>,
}

impl std::fmt::Debug for SignIns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIns").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// `reason` is for who looks into it: the text shown does without, as it has no translation.
fn unsupported(reason: impl Into<String>) -> Error {
    Error::new("mcp.sign-in-unsupported").with("reason", reason.into())
}

fn failed(reason: impl Into<String>) -> Error {
    Error::new("mcp.sign-in-failed").with("reason", reason.into())
}

/// `text` as part of an address or a form.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let code = text
            .get(at + 1..at + 3)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (byte, code) {
            (b'%', Some(code)) => {
                out.push(code);
                at += 2;
            }
            (b'+', _) => out.push(b' '),
            _ => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form(pairs: &[(&str, &str)]) -> String {
    let pairs: Vec<String> = pairs
        .iter()
        .map(|(name, value)| format!("{}={}", encoded(name), encoded(value)))
        .collect();
    pairs.join("&")
}

/// `https://host:port` and the path of an address, without what follows it.
fn parted(url: &str) -> Option<(&str, &str)> {
    let start = url.find("://")? + 3;
    let end = url
        .get(start..)?
        .find(['/', '?', '#'])
        .map_or(url.len(), |at| start + at);
    let (origin, rest) = url.split_at(end);
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    Some((origin, path.trim_end_matches('/')))
}

/// `url` when what is sent there cannot be read on the way: an encrypted one, or this machine.
fn safe(url: &str) -> Result<&str> {
    let lower = url.to_ascii_lowercase();
    let own = || {
        let host = devforge_plugin_manifest::url_host(url).unwrap_or_default();
        lower.starts_with("http://")
            && ["localhost", "127.0.0.1", "[::1]", "::1"].contains(&host.as_str())
    };
    if (lower.starts_with("https://") && parted(url).is_some()) || own() {
        return Ok(url);
    }
    Err(Error::new("mcp.sign-in-insecure").with("url", url))
}

/// Letters nobody can guess.
fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| failed(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The value of `name` in a `WWW-Authenticate` header.
fn challenged(header: &str, name: &str) -> Option<String> {
    let start = header.to_ascii_lowercase().find(&format!("{name}="))?;
    // Not the end of another name.
    let before = header.get(..start)?.chars().next_back();
    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let rest = header.get(start + name.len() + 1..)?;
    let value = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => rest.split([',', ' ']).next()?,
    };
    Some(value.to_string())
}

fn words(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(|one| one.as_str().map(str::to_string))
        .collect()
}

/// Whether `resource` is the server at `url`, or a part of its address that holds it.
fn covers(resource: &str, url: &str) -> bool {
    let (Some((origin, path)), Some((own, whole))) = (parted(resource), parted(url)) else {
        return false;
    };
    origin.eq_ignore_ascii_case(own)
        && (whole == path || whole.starts_with(&format!("{path}/")) || path.is_empty())
}

impl SignIns {
    pub fn new(secrets: Arc<dyn SecretStore>, send: Arc<HttpSend>) -> Self {
        Self {
            secrets,
            send,
            held: Mutex::new(HashMap::new()),
        }
    }

    fn key(url: &str, piece: usize) -> Result<SecretKey> {
        let hash = format!("{:x}", Sha256::digest(url.as_bytes()));
        let platform = PluginId::parse(crate::i18n::PLATFORM)?;
        SecretKey::new(&platform, &format!("mcp/{hash}/{piece}"))
    }

    /// The first piece begins with how many there are.
    fn read(&self, url: &str) -> Result<Option<Tokens>> {
        let Some(first) = self.secrets.get(&Self::key(url, 0)?)? else {
            return Ok(None);
        };
        let Some((count, mut text)) = first
            .split_once(':')
            .and_then(|(count, text)| Some((count.parse::<usize>().ok()?, text.to_string())))
        else {
            return Ok(None);
        };
        for piece in 1..count {
            let Some(more) = self.secrets.get(&Self::key(url, piece)?)? else {
                return Ok(None);
            };
            text.push_str(&more);
        }
        Ok(serde_json::from_str(&text).ok())
    }

    fn write(&self, url: &str, tokens: Option<&Tokens>) -> Result<()> {
        let old = self
            .secrets
            .get(&Self::key(url, 0)?)?
            .and_then(|first| first.split_once(':')?.0.parse::<usize>().ok())
            .unwrap_or(0);
        let mut pieces = Vec::new();
        if let Some(tokens) = tokens {
            let text = serde_json::to_string(tokens).map_err(|e| failed(e.to_string()))?;
            let letters: Vec<char> = text.chars().collect();
            pieces = letters
                .chunks(PIECE)
                .map(|piece| piece.iter().collect::<String>())
                .collect();
            let count = pieces.len();
            if let Some(first) = pieces.first_mut() {
                first.insert_str(0, &format!("{count}:"));
            }
        }
        // The first one last: until it is there, nothing is read.
        for (at, piece) in pieces.iter().enumerate().rev() {
            self.secrets.set(&Self::key(url, at)?, piece)?;
        }
        for at in pieces.len()..old {
            self.secrets.delete(&Self::key(url, at)?)?;
        }
        Ok(())
    }

    fn held(&self, url: &str) -> Held {
        Arc::clone(lock(&self.held).entry(url.to_string()).or_default())
    }

    /// What is kept for `url`; a store that cannot be read has nothing.
    fn kept<'a>(&self, url: &str, held: &'a mut Option<Option<Tokens>>) -> &'a mut Option<Tokens> {
        held.get_or_insert_with(|| {
            self.read(url).unwrap_or_else(|error| {
                tracing::warn!(%error, "the sign-in of an MCP server could not be read");
                None
            })
        })
    }

    pub fn signed_in(&self, url: &str) -> bool {
        let held = self.held(url);
        let mut held = lock(&held);
        self.kept(url, &mut held).is_some()
    }

    /// The token to send to `url`, if the user signed in there; one that ran out is renewed, as
    /// is `refused`, which the server did not take.
    pub fn token(&self, url: &str, refused: Option<&str>) -> Result<Option<String>> {
        let held = self.held(url);
        let mut held = lock(&held);
        let kept = self.kept(url, &mut held);
        let Some(tokens) = kept.clone() else {
            return Ok(None);
        };
        let over = tokens.expires.is_some_and(|at| at <= now() + EARLY);
        if !over && refused != Some(tokens.access.as_str()) {
            return Ok(Some(tokens.access));
        }
        let renewed = match &tokens.refresh {
            Some(refresh) => self.renew(&tokens, refresh)?,
            None => None,
        };
        // One that cannot be renewed is of no use: the user signs in again.
        self.write(url, renewed.as_ref())?;
        *kept = renewed;
        Ok(kept.as_ref().map(|tokens| tokens.access.clone()))
    }

    /// None when the authority no longer takes it.
    fn renew(&self, tokens: &Tokens, refresh: &str) -> Result<Option<Tokens>> {
        let mut pairs = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", &tokens.client),
            ("resource", &tokens.resource),
        ];
        if let Some(secret) = &tokens.secret {
            pairs.push(("client_secret", secret));
        }
        let answered = self.post_form(&tokens.token_endpoint, &pairs)?;
        if (400..500).contains(&answered.status) && answered.status != 429 {
            return Ok(None);
        }
        let answer = Self::answer(&answered)?;
        Self::taken(&answer, tokens.clone()).map(Some)
    }

    /// `before` with what a token endpoint answered.
    fn taken(answer: &Value, before: Tokens) -> Result<Tokens> {
        let access = answer["access_token"]
            .as_str()
            .ok_or_else(|| failed("the answer has no access token"))?;
        if let Some(kind) = answer["token_type"].as_str()
            && !kind.eq_ignore_ascii_case("bearer")
        {
            return Err(unsupported(format!("tokens of type {kind}")));
        }
        let refresh = answer["refresh_token"].as_str().map(str::to_string);
        Ok(Tokens {
            access: access.to_string(),
            refresh: refresh.or(before.refresh),
            expires: answer["expires_in"].as_u64().map(|left| now() + left),
            ..before
        })
    }

    fn ask(&self, url: &str, content: Option<(&str, String)>) -> Result<Answered> {
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        let body = content.map(|(kind, body)| {
            headers.push(("Content-Type".into(), kind.into()));
            body
        });
        (self.send)(&Post {
            url: safe(url)?.to_string(),
            headers,
            body,
            timeout: REQUEST_TIMEOUT,
        })
    }

    fn post_form(&self, url: &str, pairs: &[(&str, &str)]) -> Result<Answered> {
        let kind = "application/x-www-form-urlencoded";
        self.ask(url, Some((kind, form(pairs))))
    }

    /// The JSON of a good answer; of a bad one, only what the protocol has it say.
    fn answer(answered: &Answered) -> Result<Value> {
        let answer: Option<Value> = serde_json::from_str(&answered.body).ok();
        if !(200..300).contains(&answered.status) {
            let said = answer.as_ref().and_then(|answer| {
                let said = answer["error_description"].as_str();
                said.or(answer["error"].as_str())
            });
            let status = format!("HTTP {}", answered.status);
            let said: Option<String> = said.map(|said| said.chars().take(300).collect());
            return Err(failed(said.unwrap_or(status)));
        }
        answer.ok_or_else(|| failed("the answer is not JSON"))
    }

    /// The JSON at the first of `urls` that has any.
    fn first(&self, urls: &[String]) -> Result<Option<Value>> {
        for url in urls {
            let answered = self.ask(url, None)?;
            if (200..300).contains(&answered.status)
                && let Ok(found @ Value::Object(_)) = serde_json::from_str(&answered.body)
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Finds out who signs the users of the server at `url` in.
    fn authority(&self, url: &str) -> Result<Authority> {
        let (origin, path) = parted(url).ok_or_else(|| unsupported("the address is invalid"))?;
        // Asked without a token, it says where to look.
        let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "ping" }).to_string();
        let asked = self.ask(url, Some(("application/json", hello)))?;
        let challenge = asked
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("www-authenticate"))
            .map(|(_, value)| value.as_str())
            .unwrap_or_default();
        let known = format!("{origin}/.well-known/oauth-protected-resource");
        let places = match challenged(challenge, "resource_metadata") {
            Some(place) => vec![place],
            None => vec![format!("{known}{path}"), known],
        };
        let resource = self.first(&places)?.unwrap_or_default();
        let name = match resource["resource"].as_str() {
            Some(name) if !covers(name, url) => {
                return Err(Error::new("mcp.sign-in-mismatch").with("name", name));
            }
            Some(name) => name.to_string(),
            None => url.to_string(),
        };
        // Older servers sign their users in themselves.
        let issuer = words(&resource["authorization_servers"])
            .into_iter()
            .next()
            .unwrap_or_else(|| origin.to_string());
        let (at, below) = parted(&issuer).ok_or_else(|| unsupported("no authority is named"))?;
        let mut places = vec![
            format!("{at}/.well-known/oauth-authorization-server{below}"),
            format!("{at}/.well-known/openid-configuration{below}"),
        ];
        if !below.is_empty() {
            places.push(format!("{at}{below}/.well-known/openid-configuration"));
        }
        let found = self
            .first(&places)?
            .ok_or_else(|| unsupported("it does not say how to sign in"))?;
        let same = |one: &str| one.trim_end_matches('/') == issuer.trim_end_matches('/');
        if !found["issuer"].as_str().is_some_and(same) {
            return Err(Error::new("mcp.sign-in-mismatch").with("name", issuer));
        }
        if !words(&found["code_challenge_methods_supported"]).contains(&"S256".to_string()) {
            return Err(unsupported("the authority does not support PKCE"));
        }
        let endpoint = |name: &str| -> Result<Option<String>> {
            found[name]
                .as_str()
                .map(|url| safe(url).map(str::to_string))
                .transpose()
        };
        let needed = |name: &str| endpoint(name)?.ok_or_else(|| unsupported(format!("no {name}")));
        let mut scopes: Vec<String> = match challenged(challenge, "scope") {
            Some(scopes) => scopes.split_whitespace().map(str::to_string).collect(),
            None => words(&resource["scopes_supported"]),
        };
        // Without it some give nothing to renew a token with.
        let lasting = "offline_access".to_string();
        if !scopes.is_empty()
            && !scopes.contains(&lasting)
            && words(&found["scopes_supported"]).contains(&lasting)
        {
            scopes.push(lasting);
        }
        Ok(Authority {
            authorization: needed("authorization_endpoint")?,
            token: needed("token_endpoint")?,
            registration: endpoint("registration_endpoint")?,
            revocation: endpoint("revocation_endpoint")?,
            issuer,
            resource: name,
            scopes,
        })
    }

    /// DevForge's name at the authority, and its secret if it was given one.
    fn client(
        &self,
        authority: &Authority,
        config: &OauthConfig,
        back: &str,
    ) -> Result<(String, Option<String>)> {
        if let Some(id) = &config.client_id {
            return Ok((id.clone(), None));
        }
        let place = authority
            .registration
            .as_ref()
            .ok_or_else(|| Error::new("mcp.sign-in-client"))?;
        let asked = json!({
            "client_name": "DevForge",
            "redirect_uris": [back],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        });
        let answered = self.ask(place, Some(("application/json", asked.to_string())))?;
        let answer = Self::answer(&answered)?;
        let id = answer["client_id"]
            .as_str()
            .ok_or_else(|| failed("no client was registered"))?;
        let secret = answer["client_secret"].as_str().map(str::to_string);
        Ok((id.to_string(), secret))
    }

    /// Has the user sign in to the server at `url`: `open` opens their browser, which comes back to the port named, and this returns
    /// once they are done. Errors: `cancelled`, `mcp.sign-in-timeout`, `mcp.sign-in-refused`,
    /// `mcp.sign-in-unsupported`, `mcp.sign-in-insecure` (`url`), `mcp.sign-in-mismatch` (`name`),
    /// `mcp.sign-in-client`, `mcp.sign-in-failed`.
    pub fn sign_in(
        &self,
        url: &str,
        config: &OauthConfig,
        told: &Told,
        token: &CancellationToken,
        open: impl FnOnce(&str, u16) -> Result<()>,
    ) -> Result<()> {
        let authority = self.authority(url)?;
        token.check()?;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| failed(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| failed(e.to_string()))?
            .port();
        let back = format!("http://127.0.0.1:{port}/callback");
        let (client, secret) = self.client(&authority, config, &back)?;
        let (state, verifier) = (random()?, random()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let scopes = if config.scopes.is_empty() {
            authority.scopes.join(" ")
        } else {
            config.scopes.join(" ")
        };
        let mut pairs = vec![
            ("response_type", "code"),
            ("client_id", &client),
            ("redirect_uri", &back),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
            ("resource", &authority.resource),
        ];
        if !scopes.is_empty() {
            pairs.push(("scope", &scopes));
        }
        let joined = if authority.authorization.contains('?') {
            '&'
        } else {
            '?'
        };
        token.check()?;
        let page = format!("{}{joined}{}", authority.authorization, form(&pairs));
        open(&page, port)?;
        let code = come_back(&listener, &state, &authority.issuer, told, token)?;

        let mut pairs = vec![
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &back),
            ("client_id", &client),
            ("code_verifier", &verifier),
            ("resource", &authority.resource),
        ];
        if let Some(secret) = &secret {
            pairs.push(("client_secret", secret));
        }
        let answer = Self::answer(&self.post_form(&authority.token, &pairs)?)?;
        let tokens = Self::taken(
            &answer,
            Tokens {
                access: String::new(),
                refresh: None,
                expires: None,
                client: client.clone(),
                secret: secret.clone(),
                resource: authority.resource.clone(),
                token_endpoint: authority.token.clone(),
                revocation_endpoint: authority.revocation.clone(),
            },
        )?;
        let held = self.held(url);
        let mut held = lock(&held);
        self.write(url, Some(&tokens))?;
        *held = Some(Some(tokens));
        Ok(())
    }

    /// Forgets the sign-in to `url`, and tells the authority so where it can be told.
    pub fn sign_out(&self, url: &str) -> Result<()> {
        let held = self.held(url);
        let mut held = lock(&held);
        let tokens = self.kept(url, &mut held).take();
        self.write(url, None)?;
        if let Some(tokens) = tokens
            && let Some(place) = &tokens.revocation_endpoint
        {
            let last = tokens.refresh.as_ref().unwrap_or(&tokens.access);
            let mut pairs = vec![("token", last.as_str()), ("client_id", &tokens.client)];
            if let Some(secret) = &tokens.secret {
                pairs.push(("client_secret", secret));
            }
            // Signed out here either way.
            if let Err(error) = self.post_form(place, &pairs) {
                tracing::warn!(%error, "an MCP server's token was not revoked");
            }
        }
        Ok(())
    }
}

/// Waits for the browser to come back with a code, and thanks it. What does not know `state` is
/// not from the sign-in and is turned away.
fn come_back(
    listener: &TcpListener,
    state: &str,
    issuer: &str,
    told: &Told,
    token: &CancellationToken,
) -> Result<String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| failed(e.to_string()))?;
    let start = Instant::now();
    loop {
        token.check()?;
        if start.elapsed() > SIGN_IN_TIMEOUT {
            return Err(Error::new("mcp.sign-in-timeout"));
        }
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let Some(query) = asked(&mut stream) else {
            respond(&mut stream, "404 Not Found", "");
            continue;
        };
        let value = |name: &str| {
            query.split('&').find_map(|pair| {
                let (key, value) = pair.split_once('=')?;
                (key == name).then(|| decoded(value))
            })
        };
        if value("state").as_deref() != Some(state) {
            respond(&mut stream, "400 Bad Request", "");
            continue;
        }
        let same = |one: String| one.trim_end_matches('/') == issuer.trim_end_matches('/');
        let result = if !value("iss").is_none_or(same) {
            Err(failed("another authority answered"))
        } else if let Some(error) = value("error") {
            let reason = value("error_description").unwrap_or(error);
            let reason: String = reason.chars().take(300).collect();
            Err(Error::new("mcp.sign-in-refused").with("reason", reason))
        } else {
            value("code").ok_or_else(|| failed("no code came back"))
        };
        let text = if result.is_ok() {
            &told.done
        } else {
            &told.failed
        };
        respond(&mut stream, "200 OK", text);
        return result;
    }
}

/// The query of a request for `/callback`.
fn asked(stream: &mut TcpStream) -> Option<String> {
    // One accepted from a listener that does not wait may not wait either.
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut request = Vec::new();
    let mut part = [0u8; 2048];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut part).ok()?;
        if read == 0 || request.len() > REQUEST_LIMIT {
            return None;
        }
        request.extend_from_slice(part.get(..read)?);
    }
    let request = String::from_utf8_lossy(&request);
    let target = request.strip_prefix("GET ")?.split(' ').next()?;
    let (path, query) = target.split_once('?')?;
    (path == "/callback").then(|| query.to_string())
}

fn respond(stream: &mut TcpStream, status: &str, text: &str) {
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>DevForge</title>\
         <body style=\"font:16px system-ui;margin:20vh auto;max-width:32em;text-align:center\">\
         <p>{text}</p>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
}

#[cfg(test)]
#[path = "mcp_oauth_test.rs"]
mod tests;
