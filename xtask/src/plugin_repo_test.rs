use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use devforge_plugin_repository::{LocalTransport, RepositoryClient};
use serde_json::Value;

use super::{Request, init, keygen, keys_in, publish};

const NOW: u64 = 1_800_000_000_000;
const COMMIT: &str = "0123456789012345678901234567890123456789";

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    fs::write(path, text).expect("file");
}

fn git(repository: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("git");
    assert!(done.status.success(), "{done:?}");
}

struct Site {
    root: tempfile::TempDir,
}

impl Site {
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// The plugin's sources and what was assembled of them on two computers.
    fn plugin(&self, version: &str, edition: &str, note: &str) {
        let manifest = format!(
            "schema = 1\n# {note}\n[plugin]\nid = \"org.example.notes\"\nname = \"plugin.notes.name\"\nversion = \"{version}\"\nedition = \"{edition}\"\nruntime = \"process\"\nentry = \"bin/{{target}}/notes{{exe}}\"\n"
        );
        write(&self.path("code/plugins/notes/plugin.toml"), &manifest);
        for (computer, triple) in [
            ("mac", "aarch64-apple-darwin"),
            ("linux", "x86_64-unknown-linux-gnu"),
        ] {
            let plugin = self.path(computer).join("org.example.notes");
            write(&plugin.join("plugin.toml"), &manifest);
            write(
                &plugin.join("locales/en.json"),
                r#"{"plugin.notes.name":"Notes","plugin.notes.description":"Keeps notes"}"#,
            );
            write(&plugin.join(format!("bin/{triple}/notes")), triple);
        }
        git(&self.path("code"), &["add", "."]);
        git(&self.path("code"), &["commit", "-q", "-m", "Change"]);
    }

    fn publish(&self, generation: u64) -> Result<Value, String> {
        let request = Request {
            from: vec![self.path("mac"), self.path("linux")],
            sources: vec![self.path("code")],
            texts: vec![self.path("chinese")],
            catalog: self.path("catalog.json"),
            commit: COMMIT.to_string(),
            generation,
            days: 90,
        };
        let mut keys = keys_in(&self.path("keys"))?;
        // It is not there when plugins are published.
        keys.root.clear();
        publish(&self.path("repository"), keys, &request, NOW + generation)?;
        let text = fs::read(self.path("catalog.json")).expect("catalog");
        Ok(serde_json::from_slice(&text).expect("json"))
    }

    fn client(&self) -> RepositoryClient {
        let dir = self.path("repository");
        let root = fs::read(dir.join("1.root.json")).expect("root");
        let mut client =
            RepositoryClient::new(&root, Arc::new(LocalTransport::new(dir)), None, || {
                NOW + 100
            })
            .expect("client");
        client.update().expect("update");
        client
    }
}

fn site() -> Site {
    let site = Site {
        root: tempfile::tempdir().expect("temp"),
    };
    fs::create_dir_all(site.path("code")).expect("code");
    git(&site.path("code"), &["init", "-q"]);
    keygen(&site.path("keys")).expect("keys");
    assert!(
        keygen(&site.path("keys")).is_err(),
        "keys are never replaced"
    );
    init(
        &site.path("repository"),
        keys_in(&site.path("keys")).expect("keys"),
        NOW,
    )
    .expect("init");
    write(
        &site.path("chinese/plugin.toml"),
        "schema = 1\n[plugin]\nid = \"org.example.chinese\"\nkind = \"language-pack\"\nname = \"n\"\nversion = \"1.0.0\"\n[language-pack]\nlocale = \"zh-CN\"\nnative-name = \"中文\"\ntargets = [{ plugin = \"org.example.notes\", version = \">=1.0.0\", file = \"notes.json\" }]\n",
    );
    write(
        &site.path("chinese/notes.json"),
        r#"{"plugin.notes.name":"笔记"}"#,
    );
    site
}

#[test]
fn a_package_runs_on_every_computer_and_the_service_learns_where_it_is() {
    let site = site();
    site.plugin("1.0.0", "ultimate", "first");
    let catalog = site.publish(1).expect("publish");
    let row = &catalog["plugins"][0];
    assert_eq!(
        (catalog["app"].as_str(), catalog["schemaVersion"].as_u64()),
        (Some("devforge"), Some(2))
    );
    let place = row["sources"]["ultimate"].as_str().expect("place");
    assert!(
        place.starts_with("targets/org.example.notes/1.0.0-"),
        "{place}"
    );
    assert_eq!(row["status"], "active");
    let added = fs::read_to_string(site.path("repository/added.txt")).expect("added");
    assert_eq!(added, format!("{place}\n"));

    let client = site.client();
    let offer = client.offers().remove(0);
    assert_eq!(offer.text("zh-CN", "name"), Some("笔记"));
    assert_eq!(offer.text("zh-CN", "description"), Some("Keeps notes"));
    let bytes = client.fetch_package(&offer.path).expect("package");
    assert_eq!(row["size"], bytes.len());
    let package = devforge_plugin_manager::PackageBuilder::read(
        std::io::Cursor::new(bytes),
        &devforge_plugin_manager::PackageLimits::default(),
    )
    .expect("read");
    for triple in ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"] {
        assert_eq!(
            package.get(&format!("bin/{triple}/notes")),
            Some(triple.as_bytes())
        );
    }
}

#[test]
fn a_published_version_stays_and_changed_sources_need_a_new_one() {
    let site = site();
    site.plugin("1.0.0", "community", "first");
    let first = site.publish(1).expect("publish");
    let again = site.publish(2).expect("nothing new");
    assert_eq!(first["plugins"], again["plugins"]);
    let added = fs::read_to_string(site.path("repository/added.txt")).expect("added");
    assert_eq!(added, "");

    site.plugin("1.0.0", "community", "changed");
    let error = site.publish(3).expect_err("same version");
    assert!(
        error.contains("raise their version: org.example.notes 1.0.0"),
        "{error}"
    );
    site.plugin("1.1.0", "community", "changed");
    let next = site.publish(3).expect("new version");
    assert_eq!(next["plugins"].as_array().map(Vec::len), Some(2));
    assert_eq!(site.client().offers().len(), 2);
}

#[test]
fn publishing_needs_to_know_what_from() {
    let parse = |args: &str| {
        Request::parse(
            &args
                .split_whitespace()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
    };
    let whole = format!("--catalog c.json --commit {COMMIT} --generation 7");
    assert_eq!(parse(&whole).expect("whole").days, 90);
    for wrong in [
        "--catalog c.json --generation 7".to_string(),
        "--catalog c.json --commit abc --generation 7".to_string(),
        format!("{whole} --days 400"),
        format!("{whole} --from"),
        format!("{whole} --fast 1"),
    ] {
        assert!(parse(&wrong).is_err(), "{wrong}");
    }
}
