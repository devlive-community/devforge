use std::sync::atomic::{AtomicUsize, Ordering};

use devforge_settings::MemorySecretStore;
use devforge_store::Store;

use super::*;
use crate::ai_egress::Egress;
use crate::ai_mcp::{McpServers, SERVERS};
use crate::settings::SettingsService;

const SERVER: &str = "https://mcp.example.com/v1/mcp";

/// A server that wants its users signed in, and the authority that does so.
#[derive(Default)]
struct World {
    seen: Mutex<Vec<Post>>,
    /// The challenge of the sign-in under way.
    challenge: Mutex<String>,
    given: AtomicUsize,
    /// The token it takes now.
    good: Mutex<String>,
    /// Whether tokens can no longer be renewed.
    closed: Mutex<bool>,
    lasts: Mutex<Option<u64>>,
}

fn field(body: &str, name: &str) -> Option<String> {
    body.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| decoded(value))
    })
}

impl World {
    fn answer(&self, post: &Post) -> Result<Answered> {
        lock(&self.seen).push(post.clone());
        let said = |status: u16, body: Value| {
            Ok(Answered {
                status,
                headers: Vec::new(),
                body: body.to_string(),
            })
        };
        let body = post.body.clone().unwrap_or_default();
        match post.url.as_str() {
            SERVER => {
                let bearer = post
                    .headers
                    .iter()
                    .find(|(name, _)| name == "Authorization");
                let good = format!("Bearer {}", lock(&self.good));
                if bearer.is_none_or(|(_, value)| *value != good) {
                    return Ok(Answered {
                        status: 401,
                        headers: vec![(
                            "www-authenticate".into(),
                            "Bearer error=\"x\", resource_metadata=\"https://mcp.example.com/meta\""
                                .into(),
                        )],
                        body: String::new(),
                    });
                }
                let asked: Value = serde_json::from_str(&body).expect("json");
                let result = match asked["method"].as_str() {
                    Some("initialize") => json!({ "serverInfo": { "name": "safe" } }),
                    _ => json!({ "tools": [{ "name": "secret" }] }),
                };
                said(
                    200,
                    json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }),
                )
            }
            "https://mcp.example.com/meta" => said(
                200,
                json!({ "resource": SERVER, "scopes_supported": ["read"],
                        "authorization_servers": ["https://login.example.com/team"] }),
            ),
            "https://login.example.com/.well-known/oauth-authorization-server/team" => said(
                200,
                json!({ "issuer": "https://login.example.com/team",
                        "authorization_endpoint": "https://login.example.com/authorize",
                        "token_endpoint": "https://login.example.com/token",
                        "registration_endpoint": "https://login.example.com/register",
                        "revocation_endpoint": "https://login.example.com/revoke",
                        "scopes_supported": ["read", "offline_access"],
                        "code_challenge_methods_supported": ["S256"] }),
            ),
            "https://login.example.com/register" => said(201, json!({ "client_id": "me" })),
            "https://login.example.com/revoke" => said(200, json!({})),
            "https://login.example.com/token" => {
                if field(&body, "grant_type").as_deref() == Some("authorization_code") {
                    let verifier = field(&body, "code_verifier").expect("verifier");
                    let hash = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
                    assert_eq!(hash, *lock(&self.challenge));
                    assert_eq!(field(&body, "code").as_deref(), Some("the code"));
                    assert_eq!(field(&body, "resource").as_deref(), Some(SERVER));
                } else if *lock(&self.closed) {
                    return said(400, json!({ "error": "invalid_grant" }));
                }
                let given = self.given.fetch_add(1, Ordering::SeqCst) + 1;
                // As long as real ones get.
                let access = format!("t{given}-{}", "x".repeat(2500));
                lock(&self.good).clone_from(&access);
                said(
                    200,
                    json!({ "access_token": access, "token_type": "Bearer",
                            "refresh_token": format!("r{given}"),
                            "expires_in": *lock(&self.lasts) }),
                )
            }
            other => panic!("asked for {other}"),
        }
    }

    fn asked(&self, url: &str) -> usize {
        lock(&self.seen).iter().filter(|p| p.url == url).count()
    }

    /// The user's browser: it is sent back with what `answer` says.
    fn browse(&self, url: &str, answer: &'static str) {
        let (at, query) = url.split_once('?').expect("query");
        assert_eq!(at, "https://login.example.com/authorize");
        *lock(&self.challenge) = field(query, "code_challenge").expect("challenge");
        assert_eq!(
            field(query, "scope").as_deref(),
            Some("read offline_access")
        );
        let back = field(query, "redirect_uri").expect("back");
        let state = field(query, "state").expect("state");
        let host = back
            .strip_prefix("http://")
            .and_then(|rest| rest.strip_suffix("/callback"))
            .expect("this machine")
            .to_string();
        std::thread::spawn(move || {
            let visit = |target: String| {
                let mut stream = TcpStream::connect(&host).expect("connect");
                write!(stream, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").expect("ask");
                let mut page = String::new();
                stream.read_to_string(&mut page).expect("page");
                page
            };
            assert!(visit("/favicon.ico".into()).starts_with("HTTP/1.1 404"));
            // Another page that guesses changes nothing.
            assert!(visit("/callback?code=bad&state=guess".into()).starts_with("HTTP/1.1 400"));
            visit(format!("/callback?{answer}&state={state}"));
        });
    }
}

fn signs(world: &Arc<World>, secrets: &Arc<MemorySecretStore>) -> SignIns {
    let world = Arc::clone(world);
    let secrets: Arc<dyn SecretStore> = Arc::clone(secrets) as _;
    SignIns::new(secrets, Arc::new(move |post: &Post| world.answer(post)))
}

fn sign_in(signs: &SignIns, world: &World, answer: &'static str) -> Result<()> {
    let token = CancellationToken::new();
    signs.sign_in(
        SERVER,
        &OauthConfig::default(),
        &Told::default(),
        &token,
        |url, _| {
            world.browse(url, answer);
            Ok(())
        },
    )
}

#[test]
fn signing_in_gives_a_token_that_is_kept_renewed_and_given_back() {
    let (world, secrets) = (
        Arc::new(World::default()),
        Arc::new(MemorySecretStore::new()),
    );
    let one = signs(&world, &secrets);
    assert_eq!(one.token(SERVER, None).expect("none"), None);
    sign_in(&one, &world, "code=the%20code").expect("sign in");
    let first = one.token(SERVER, None).expect("token").expect("signed in");
    assert!(first.starts_with("t1-") && first.len() > 2500);

    // Another start of the program reads it from the store.
    let two = signs(&world, &secrets);
    assert_eq!(
        two.token(SERVER, None).expect("token").as_ref(),
        Some(&first)
    );
    // One the server refuses is renewed, once: whoever comes later with it gets the new one.
    let second = two
        .token(SERVER, Some(&first))
        .expect("renew")
        .expect("new");
    assert!(second.starts_with("t2-"));
    assert_eq!(
        two.token(SERVER, Some(&first)).expect("again"),
        Some(second.clone())
    );
    assert_eq!(world.given.load(Ordering::SeqCst), 2);
    // One about to run out is renewed before it is sent.
    *lock(&world.lasts) = Some(5);
    two.token(SERVER, Some(&second)).expect("renew");
    *lock(&world.lasts) = Some(3600);
    let fourth = two.token(SERVER, None).expect("renew").expect("new");
    assert!(fourth.starts_with("t4-"));
    assert_eq!(two.token(SERVER, None).expect("kept"), Some(fourth));

    two.sign_out(SERVER).expect("sign out");
    assert!(!two.signed_in(SERVER));
    assert!(!signs(&world, &secrets).signed_in(SERVER));
    assert_eq!(world.asked("https://login.example.com/revoke"), 1);
    for piece in 0..5 {
        let key = SignIns::key(SERVER, piece).expect("key");
        assert_eq!(secrets.get(&key).expect("store"), None);
    }
}

#[test]
fn one_that_cannot_be_renewed_is_forgotten() {
    let (world, secrets) = (
        Arc::new(World::default()),
        Arc::new(MemorySecretStore::new()),
    );
    let signs = signs(&world, &secrets);
    sign_in(&signs, &world, "code=the%20code").expect("sign in");
    let first = signs
        .token(SERVER, None)
        .expect("token")
        .expect("signed in");
    *lock(&world.closed) = true;
    assert_eq!(signs.token(SERVER, Some(&first)).expect("closed"), None);
    assert!(!signs.signed_in(SERVER));
}

#[test]
fn a_sign_in_ends_when_it_is_refused_or_stopped() {
    let (world, secrets) = (
        Arc::new(World::default()),
        Arc::new(MemorySecretStore::new()),
    );
    let signs = signs(&world, &secrets);
    let refused = sign_in(
        &signs,
        &world,
        "error=access_denied&error_description=No+thanks",
    );
    let refused = refused.expect_err("refused");
    assert_eq!(refused.code(), "mcp.sign-in-refused");
    let other = sign_in(&signs, &world, "code=x&iss=https%3A%2F%2Fevil.example");
    assert_eq!(other.expect_err("another").code(), "mcp.sign-in-failed");

    let token = CancellationToken::new();
    let (config, told) = (OauthConfig::default(), Told::default());
    let stopped = signs.sign_in(SERVER, &config, &told, &token, |_, _| {
        token.cancel();
        Ok(())
    });
    assert_eq!(stopped.expect_err("stopped").code(), "cancelled");
    assert!(!signs.signed_in(SERVER));
}

#[test]
fn only_what_cannot_be_read_on_the_way_is_sent_to() {
    for good in [
        "https://a.example/x",
        "http://localhost:1/x",
        "http://127.0.0.1:80",
        "http://[::1]:9/a",
    ] {
        assert!(safe(good).is_ok(), "{good}");
    }
    for bad in [
        "http://a.example/x",
        "http://localhost.evil.example",
        "ftp://localhost",
        "x",
    ] {
        assert!(safe(bad).is_err(), "{bad}");
    }
    assert!(covers("https://a.example", "https://a.example/mcp"));
    assert!(covers(
        "https://a.example/mcp/",
        "https://a.example/mcp?x=1"
    ));
    assert!(!covers("https://a.example/mc", "https://a.example/mcp"));
    assert!(!covers("https://b.example", "https://a.example/mcp"));
    let header = "Bearer xscope=\"no\"";
    assert_eq!(challenged(header, "scope"), None);
    assert_eq!(
        challenged("Bearer scope=a, x=b", "scope").as_deref(),
        Some("a")
    );
}

#[test]
fn a_server_that_wants_a_sign_in_says_so_and_works_after_it() {
    let world = Arc::new(World::default());
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let store = Arc::new(Store::in_memory().expect("store"));
    let egress = Arc::new(Egress::new(Arc::clone(&settings), store).expect("egress"));
    let there = Arc::clone(&world);
    let secrets = Arc::new(MemorySecretStore::new());
    let servers = McpServers::new(Arc::clone(&settings), egress, secrets, move |post| {
        there.answer(post)
    });
    settings
        .set(SERVERS, json!({ "safe": { "url": SERVER } }))
        .expect("set");
    let root = tempfile::tempdir().expect("root");
    let root = root.path();
    let shown = |connect: bool| serde_json::to_value(servers.list(root, connect)).expect("list");
    assert_eq!(shown(true)[0]["error"]["code"], "mcp.sign-in-required");
    assert_eq!(shown(false)[0]["signedIn"], false);

    let browse = |url: &str, _: u16| {
        world.browse(url, "code=the%20code");
        Ok(())
    };
    let told = Told::default();
    servers.sign_in(root, "safe", &told, browse).expect("in");
    let after = shown(false);
    assert_eq!(after[0]["state"], "connected", "{after}");
    assert_eq!(after[0]["signedIn"], true);
    // A token that ended meanwhile is renewed without anyone noticing.
    *lock(&world.good) = "changed".into();
    servers.restart(root, Some("safe"));
    assert_eq!(shown(false)[0]["state"], "connected");

    servers.sign_out(root, "safe").expect("out");
    assert_eq!(shown(true)[0]["error"]["code"], "mcp.sign-in-required");
}
