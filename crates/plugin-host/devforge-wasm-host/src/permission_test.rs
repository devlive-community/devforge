use std::sync::{Arc, Mutex};

use devforge_base::{ParamValue, PluginId, Result};
use devforge_plugin_manifest::{Capabilities, FsScope, Permissions};
use devforge_vfs::VfsPath;
use serde_json::{Value, json};

use devforge_plugin_manifest::url_host;

use super::Guard;
use crate::bindings::wit;
use crate::fixture::hello_plugin;
use crate::{HostApi, Limits, WasmEngine, WasmPlugin};

/// A host with one project at `/work/demo`, a user `~/.m2` at `/home/me/.m2` and a mirror
/// setting; it records what reached it.
#[derive(Default)]
struct FakeHost {
    reached: Mutex<Vec<String>>,
}

impl FakeHost {
    fn reached(&self, what: String) {
        self.reached.lock().expect("lock").push(what);
    }
}

fn path(text: &str) -> VfsPath {
    VfsPath::parse(text).expect("path")
}

impl HostApi for FakeHost {
    fn fs_roots(&self, _plugin: &PluginId, scope: &FsScope) -> Vec<VfsPath> {
        match scope {
            FsScope::Project => vec![path("file:///work/demo")],
            FsScope::User(home) if home == "~/.m2" => vec![path("file:///home/me/.m2")],
            _ => Vec::new(),
        }
    }

    fn setting(&self, _plugin: &PluginId, key: &str) -> Option<Value> {
        (key == "maven.mirrors").then(|| json!(["https://Mirror.Example.org:8443/maven2", 3]))
    }

    fn read_file(&self, _plugin: &PluginId, path: &str) -> Result<Vec<u8>> {
        self.reached(format!("read {path}"));
        Ok(b"content".to_vec())
    }

    fn write_file(&self, _plugin: &PluginId, path: &str, _bytes: Vec<u8>) -> Result<()> {
        self.reached(format!("write {path}"));
        Ok(())
    }

    fn http(&self, _plugin: &PluginId, request: wit::HttpRequest) -> Result<wit::HttpResponse> {
        self.reached(format!("http {}", request.url));
        Ok(wit::HttpResponse {
            status: 200,
            headers: Vec::new(),
            body: Vec::new(),
        })
    }

    fn secret(&self, _plugin: &PluginId, name: &str) -> Result<Option<String>> {
        self.reached(format!("secret {name}"));
        Ok(Some("s3cr3t".into()))
    }
}

fn plugin_id() -> PluginId {
    PluginId::parse("org.devlive.devforge.hello").expect("id")
}

fn caps(toml: Permissions) -> Capabilities {
    Capabilities::from_permissions(&toml)
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn guard() -> Guard {
    Guard::new(caps(Permissions {
        fs: strings(&["project:r", "user:~/.m2:rw"]),
        process: strings(&["@toolchain:maven"]),
        network: strings(&["*.apache.org", "@settings:maven.mirrors"]),
        workspace: strings(&["model:read"]),
        ui: Vec::new(),
        secrets: Vec::new(),
        accounts: Vec::new(),
        ai: Vec::new(),
    }))
}

fn denied_target(result: Result<()>) -> String {
    let error = result.expect_err("denied");
    assert_eq!(error.code(), "plugin.permission.denied");
    error
        .params()
        .iter()
        .find(|(name, _)| *name == "target")
        .and_then(|(_, value)| match value {
            ParamValue::Text(text) => Some(text.clone()),
            _ => None,
        })
        .expect("target")
}

#[test]
fn extracts_url_hosts() {
    let host = |url| url_host(url);
    assert_eq!(
        host("https://Repo.Maven.Apache.org/x"),
        Some("repo.maven.apache.org".into())
    );
    assert_eq!(host("http://user:pw@a.com:80/p?q#f"), Some("a.com".into()));
    assert_eq!(host("http://a.com./"), Some("a.com".into()));
    assert_eq!(host("http://[::1]:8080/"), Some("[::1]".into()));
    assert_eq!(
        host("https://evil.com\\@good.com/"),
        Some("evil.com".into())
    );
    assert_eq!(host("https://good.com%2eevil.com/"), None);
    assert_eq!(host("ftp://a.com/"), None);
    assert_eq!(host("a.com"), None);
    assert_eq!(host("https:///x"), None);
}

#[test]
fn fs_access_follows_scopes_and_modes() {
    let api = FakeHost::default();
    let guard = guard();
    let id = plugin_id();
    let fs = |p: &str, access| guard.fs(&api, &id, p, access);
    use devforge_plugin_manifest::Access::{Read, ReadWrite};

    fs("file:///work/demo/pom.xml", Read).expect("project read");
    fs("file:///work/demo", Read).expect("project root");
    fs("file:///home/me/.m2/settings.xml", ReadWrite).expect("m2 write");
    fs("jar:///work/demo/lib/a.jar!/A.class", Read).expect("archive entry");

    denied_target(fs("file:///work/demo/pom.xml", ReadWrite));
    denied_target(fs("file:///work/demo-other/x", Read));
    denied_target(fs("file:///work/demo/../secret", Read));
    denied_target(fs("file:///etc/passwd", Read));
    denied_target(fs("jar:///home/me/.m2/a.jar!/A.class", ReadWrite));
    denied_target(fs("untitled:///Untitled-1", Read));
    assert_eq!(
        fs("not a path", Read).expect_err("invalid").code(),
        "vfs.path.invalid"
    );
}

#[test]
fn processes_hosts_and_the_rest() {
    let api = FakeHost::default();
    let guard = guard();
    let id = plugin_id();
    let command = |program: &str, cwd: Option<&str>| wit::ProcessCommand {
        program: program.into(),
        args: Vec::new(),
        cwd: cwd.map(Into::into),
        env: Vec::new(),
    };
    guard
        .process(
            &api,
            &id,
            &command("@toolchain:maven", Some("file:///work/demo")),
        )
        .expect("maven");
    assert_eq!(
        denied_target(guard.process(&api, &id, &command("/bin/sh", None))),
        "/bin/sh"
    );
    denied_target(guard.process(&api, &id, &command("@toolchain:maven", Some("file:///tmp"))));

    guard
        .http(&api, &id, "https://repo.maven.apache.org/maven2")
        .expect("wildcard");
    guard
        .http(&api, &id, "https://mirror.example.org/x")
        .expect("setting");
    assert_eq!(
        denied_target(guard.http(&api, &id, "https://apache.org/")),
        "apache.org"
    );
    denied_target(guard.http(&api, &id, "https://example.org/"));
    assert_eq!(
        guard
            .http(&api, &id, "file:///etc/passwd")
            .expect_err("bad url")
            .code(),
        "plugin.http.url-invalid"
    );

    denied_target(guard.set_setting(&id, "maven.mirrors"));
    guard
        .set_setting(&id, "maven.offline")
        .expect("other setting");

    guard.workspace(&id, false).expect("read model");
    denied_target(guard.workspace(&id, true));
    denied_target(guard.secrets(&id));
    denied_target(guard.notifications(&id));
}

fn instance(api: &Arc<FakeHost>, capabilities: Capabilities) -> WasmPlugin {
    let engine = WasmEngine::new().expect("engine");
    let component = engine.compile(hello_plugin()).expect("compile");
    engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::clone(api) as Arc<dyn HostApi>,
            Limits::default(),
            capabilities,
        )
        .expect("instantiate")
}

#[test]
fn a_plugin_reaches_only_what_it_was_granted() {
    let api = Arc::new(FakeHost::default());
    let plugin = instance(
        &api,
        caps(Permissions {
            fs: strings(&["project:r"]),
            network: strings(&["repo.maven.apache.org"]),
            ..Permissions::default()
        }),
    );
    let call = |command: &str, arg: &str| plugin.handle_command(command, &json!(arg));

    assert_eq!(
        call("hello.read", "file:///work/demo/pom.xml").expect("read"),
        json!("content")
    );
    let denied = call("hello.read", "file:///etc/passwd").expect_err("outside");
    assert_eq!(denied.code(), "plugin.permission.denied");
    assert_eq!(
        call("hello.write", "file:///work/demo/pom.xml")
            .expect_err("read only")
            .code(),
        "plugin.permission.denied"
    );
    assert_eq!(
        call("hello.fetch", "https://repo.maven.apache.org/x").expect("fetch"),
        json!(200)
    );
    assert_eq!(
        call("hello.fetch", "https://example.com/")
            .expect_err("host")
            .code(),
        "plugin.permission.denied"
    );
    assert_eq!(
        call("hello.secret", "").expect_err("secrets").code(),
        "plugin.permission.denied"
    );

    // Denials are ordinary errors: the instance stays usable.
    assert!(!plugin.is_poisoned());
    assert_eq!(
        *api.reached.lock().expect("lock"),
        [
            "read file:///work/demo/pom.xml",
            "http https://repo.maven.apache.org/x"
        ]
    );
}

#[test]
fn a_plugin_without_grants_reaches_nothing() {
    let api = Arc::new(FakeHost::default());
    let plugin = instance(&api, Capabilities::none());
    for (command, arg) in [
        ("hello.read", "file:///work/demo/pom.xml"),
        ("hello.fetch", "https://repo.maven.apache.org/"),
        ("hello.secret", ""),
    ] {
        assert_eq!(
            plugin
                .handle_command(command, &json!(arg))
                .expect_err(command)
                .code(),
            "plugin.permission.denied"
        );
    }
    assert!(api.reached.lock().expect("lock").is_empty());

    let granted = instance(
        &api,
        caps(Permissions {
            secrets: strings(&["own"]),
            ..Permissions::default()
        }),
    );
    assert_eq!(
        granted
            .handle_command("hello.secret", &Value::Null)
            .expect("secret"),
        json!("s3cr3t")
    );
}
