use std::collections::BTreeMap;
use std::io::Write;
use std::sync::Mutex;

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_plugin_manifest::{ResourceDecl, ResourceKind};
use sha2::{Digest, Sha256};

use super::{Fetcher, ResourceStore, resource_key};
use crate::package::hex;

/// Serves fixed bodies by URL and records every request.
#[derive(Default)]
struct Served {
    bodies: BTreeMap<String, Vec<u8>>,
    requests: Mutex<Vec<String>>,
}

impl Served {
    fn with(mut self, url: &str, body: &[u8]) -> Self {
        self.bodies.insert(url.to_string(), body.to_vec());
        self
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().expect("lock").clone()
    }
}

impl Fetcher for Served {
    fn fetch(&self, url: &str, out: &mut dyn Write, cancel: &CancellationToken) -> Result<()> {
        self.requests.lock().expect("lock").push(url.to_string());
        cancel.check()?;
        let body = self
            .bodies
            .get(url)
            .ok_or_else(|| Error::new("test.http.not-found"))?;
        out.write_all(body)
            .map_err(|e| Error::new("test.http.write").with("reason", e.to_string()))
    }
}

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn decl(kind: ResourceKind, url: &str, body: &[u8]) -> ResourceDecl {
    ResourceDecl {
        id: "jdtls".to_string(),
        version: "1.40.0".to_string(),
        kind,
        platform: "any".to_string(),
        url: url.to_string(),
        mirrors: Vec::new(),
        sha256: hex(&Sha256::digest(body)),
        size: body.len() as u64,
        license: None,
        requires: Vec::new(),
    }
}

fn no_settings(_key: &str) -> Vec<String> {
    Vec::new()
}

fn new_store() -> (tempfile::TempDir, ResourceStore) {
    let dir = tempfile::tempdir().expect("temp");
    let store = ResourceStore::open(dir.path().join("resources")).expect("open");
    (dir, store)
}

fn entries(store: &ResourceStore) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(store.root())
        .map(|listing| {
            listing
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

const URL: &str = "https://cdn.devlive.org/jdtls/server.jar";

#[test]
fn downloads_once_and_shares_between_plugins() {
    let (_dir, store) = new_store();
    let body = b"jar bytes";
    let served = Served::default().with(URL, body);
    let resource = decl(ResourceKind::Jar, URL, body);
    let cancel = CancellationToken::new();

    let path = store
        .ensure(&plugin("java"), &resource, &no_settings, &served, &cancel)
        .expect("ensure");
    assert_eq!(
        path,
        store
            .root()
            .join(resource_key(&resource))
            .join("server.jar")
    );
    assert_eq!(std::fs::read(&path).expect("read"), body);
    store
        .ensure(&plugin("kotlin"), &resource, &no_settings, &served, &cancel)
        .expect("again");
    assert_eq!(served.requests(), [URL]);
    assert_eq!(
        store.references()[&resource_key(&resource)],
        [plugin("java"), plugin("kotlin")].into_iter().collect()
    );
    assert_eq!(
        entries(&store),
        [resource_key(&resource), "references.txt".to_string()]
    );
}

#[test]
fn falls_back_to_mirrors_and_reports_when_all_fail() {
    let (_dir, store) = new_store();
    let body = b"payload";
    let mut resource = decl(ResourceKind::File, URL, body);
    resource.mirrors = vec![
        "@settings:resources.mirrors".to_string(),
        "https://upstream.example.org/server.jar".to_string(),
    ];
    let settings = |key: &str| {
        assert_eq!(key, "resources.mirrors");
        vec![
            "http://insecure.example.org/server.jar".to_string(),
            "https://mirror.example.org/server.jar".to_string(),
        ]
    };
    // The CDN serves a tampered file; the mirror from the settings has the right one.
    let served = Served::default()
        .with(URL, b"tampere")
        .with("https://mirror.example.org/server.jar", body);
    let cancel = CancellationToken::new();
    store
        .ensure(&plugin("java"), &resource, &settings, &served, &cancel)
        .expect("mirror");
    assert_eq!(
        served.requests(),
        [URL, "https://mirror.example.org/server.jar"]
    );

    let (_dir, store) = new_store();
    let error = store
        .ensure(
            &plugin("java"),
            &resource,
            &settings,
            &Served::default(),
            &cancel,
        )
        .expect_err("unavailable");
    assert_eq!(error.code(), "plugin.resource.unavailable");
    assert_eq!(
        error.param("attempts").map(ToString::to_string),
        Some("3".into())
    );
    assert!(entries(&store).is_empty(), "{:?}", entries(&store));
}

#[test]
fn rejects_wrong_sizes_and_stops_when_cancelled() {
    let (_dir, store) = new_store();
    let resource = decl(ResourceKind::File, URL, b"short");
    let served = Served::default().with(URL, b"much longer than declared");
    let cancel = CancellationToken::new();
    let error = store
        .ensure(&plugin("java"), &resource, &no_settings, &served, &cancel)
        .expect_err("too large");
    assert_eq!(
        error.cause().map(Error::code),
        Some("plugin.resource.size-mismatch")
    );
    assert!(entries(&store).is_empty());

    cancel.cancel();
    let served = Served::default().with(URL, b"short");
    let error = store
        .ensure(&plugin("java"), &resource, &no_settings, &served, &cancel)
        .expect_err("cancelled");
    assert!(error.is_cancelled());
    assert!(!store.is_present(&resource));
}

fn zip_archive(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body, mode) in files {
        let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
        writer.start_file(*name, options).expect("start");
        writer.write_all(body).expect("write");
    }
    writer.finish().expect("finish").into_inner()
}

fn tar_gz(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for (name, body, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(*mode);
        header.set_entry_type(tar::EntryType::Regular);
        // Written by hand so paths the builder would refuse can be tested.
        let bytes = name.as_bytes();
        header.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
        header.set_cksum();
        builder.append(&header, *body).expect("append");
    }
    builder.into_inner().expect("tar").finish().expect("gzip")
}

#[test]
fn unpacks_zip_and_tar_gz_archives() {
    let cancel = CancellationToken::new();
    for (url, body) in [
        (
            "https://cdn.devlive.org/jdtls.zip",
            zip_archive(&[
                ("bin/jdtls", b"#!/bin/sh\n", 0o755),
                ("lib/core.jar", b"core", 0o644),
            ]),
        ),
        (
            "https://cdn.devlive.org/jdtls.tar.gz",
            tar_gz(&[
                ("./bin/jdtls", b"#!/bin/sh\n", 0o755),
                ("lib/core.jar", b"core", 0o644),
            ]),
        ),
    ] {
        let (_dir, store) = new_store();
        let resource = decl(ResourceKind::Archive, url, &body);
        let served = Served::default().with(url, &body);
        let dir = store
            .ensure(&plugin("java"), &resource, &no_settings, &served, &cancel)
            .expect(url);
        assert_eq!(
            std::fs::read(dir.join("lib/core.jar")).expect("core"),
            b"core"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |name: &str| {
                std::fs::metadata(dir.join(name))
                    .expect("meta")
                    .permissions()
                    .mode()
                    & 0o111
            };
            assert_ne!(mode("bin/jdtls"), 0, "{url}");
            assert_eq!(mode("lib/core.jar"), 0, "{url}");
        }
    }
}

#[test]
fn refuses_archive_entries_that_escape() {
    let (_dir, store) = new_store();
    let url = "https://cdn.devlive.org/evil.tgz";
    let body = tar_gz(&[("../evil", b"x", 0o644)]);
    let resource = decl(ResourceKind::Archive, url, &body);
    let served = Served::default().with(url, &body);
    let error = store
        .ensure(
            &plugin("java"),
            &resource,
            &no_settings,
            &served,
            &CancellationToken::new(),
        )
        .expect_err("escape");
    assert_eq!(error.code(), "plugin.package.path-invalid");
    assert!(entries(&store).is_empty(), "{:?}", entries(&store));
    assert!(!store.root().parent().expect("parent").join("evil").exists());
}

#[test]
fn releases_references_and_collects_unused_resources() {
    let (dir, store) = new_store();
    let cancel = CancellationToken::new();
    let jar = decl(ResourceKind::Jar, URL, b"jar");
    let mut other = decl(ResourceKind::File, "https://cdn.devlive.org/dap", b"dap");
    other.id = "dap".to_string();
    let served = Served::default()
        .with(URL, b"jar")
        .with("https://cdn.devlive.org/dap", b"dap");
    for resource in [&jar, &other] {
        store
            .ensure(&plugin("java"), resource, &no_settings, &served, &cancel)
            .expect("ensure");
    }
    store
        .ensure(&plugin("kotlin"), &jar, &no_settings, &served, &cancel)
        .expect("ensure");

    store.release_plugin(&plugin("java")).expect("release");
    // References survive a restart.
    let store = ResourceStore::open(dir.path().join("resources")).expect("reopen");
    assert_eq!(store.references().len(), 1);
    std::fs::create_dir_all(store.root().join(".tmp-1-1")).expect("leftover");
    assert_eq!(store.collect_garbage().expect("gc"), [resource_key(&other)]);
    assert!(store.is_present(&jar));

    store.release(&plugin("kotlin"), &jar).expect("release");
    assert_eq!(store.collect_garbage().expect("gc"), [resource_key(&jar)]);
    assert_eq!(entries(&store), ["references.txt"]);
}
