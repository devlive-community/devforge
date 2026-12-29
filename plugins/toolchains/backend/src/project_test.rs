use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

use devforge_base::{Error, Result};
use devforge_store::Store;
use serde_json::{Value, json};

use super::{Outcome, PROJECT_FILE, Provider, Providers, check, kinds, offer, requirements};
use crate::model::{Arch, Toolchain, ToolchainKind, ToolchainSource, Version};
use crate::registry::Registry;

fn jdk() -> ToolchainKind {
    ToolchainKind::new("jdk").expect("kind")
}

/// A JDK provider that reads `answer` from every project and detects `found` when asked.
#[derive(Default)]
struct Fake {
    answer: Value,
    /// The files its providers are for.
    files: Vec<String>,
    packages: Vec<Value>,
    /// What `detect` records, and where.
    found: RefCell<Vec<Toolchain>>,
    registry: Option<std::sync::Arc<Registry>>,
    detections: RefCell<usize>,
    queries: RefCell<Vec<Value>>,
}

impl Providers for Fake {
    fn list(&self) -> Result<Vec<Provider>> {
        Ok(vec![
            Provider {
                plugin: "org.example.broken".into(),
                id: None,
                kind: jdk(),
                files: self.files.clone(),
            },
            Provider {
                plugin: "org.example.jvm".into(),
                id: Some("jdk".into()),
                kind: jdk(),
                files: self.files.clone(),
            },
        ])
    }

    fn requirements(&self, provider: &Provider, _project: &Path) -> Result<Value> {
        if provider.plugin == "org.example.broken" {
            return Err(Error::new("process.rpc.method-not-found"));
        }
        Ok(self.answer.clone())
    }

    fn detect(&self, _kind: &ToolchainKind) -> Result<()> {
        *self.detections.borrow_mut() += 1;
        if let Some(registry) = &self.registry {
            for toolchain in self.found.borrow_mut().drain(..) {
                registry.add(toolchain)?;
            }
        }
        Ok(())
    }

    fn list_remote(&self, _kind: &ToolchainKind, query: &Value) -> Result<Vec<Value>> {
        self.queries.borrow_mut().push(query.clone());
        let vendors = query.get("vendors").and_then(Value::as_array);
        Ok(self
            .packages
            .iter()
            .filter(|p| vendors.is_none_or(|v| v.contains(&p["vendor"])))
            .cloned()
            .collect())
    }
}

fn toolchain(vendor: &str, version: &str, home: &Path) -> Toolchain {
    std::fs::create_dir_all(home).expect("home");
    Toolchain::new(
        jdk(),
        Some(vendor.into()),
        Version::parse(version).expect("version"),
        Arch::host(),
        home.to_path_buf(),
        ToolchainSource::Detected { how: "test".into() },
    )
}

fn answer(version: &str, preferred: Option<&str>) -> Value {
    json!({ "requirements": [
        {
            "kind": "jdk",
            "version": version,
            "preferredVendor": preferred,
            "recommended": version.trim_start_matches(">="),
            "source": { "file": ".java-version", "detail": version },
        },
        { "kind": "jdk", "version": "8", "source": { "file": "pom.xml" } },
    ] })
}

fn registry() -> std::sync::Arc<Registry> {
    std::sync::Arc::new(Registry::new(Store::in_memory().expect("store")).expect("registry"))
}

#[test]
fn the_team_file_wins_over_the_providers() {
    let project = tempfile::tempdir().expect("temp");
    let fake = Fake {
        answer: answer("21", None),
        ..Fake::default()
    };
    let found = requirements(&fake, project.path()).expect("requirements");
    assert_eq!(found.len(), 1, "one requirement per kind, the strongest");
    assert_eq!(found[0].requirement.version.to_string(), "21");
    assert_eq!(
        found[0].source.as_ref().map(|s| s.file.as_str()),
        Some(".java-version")
    );

    std::fs::create_dir(project.path().join(".devforge")).expect("dir");
    std::fs::write(
        project.path().join(PROJECT_FILE),
        "[jdk]\nversion = \"17\"\nvendor = \"zulu\"\n",
    )
    .expect("file");
    let found = requirements(&fake, project.path()).expect("requirements");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].requirement.version.to_string(), "17");
    assert_eq!(found[0].requirement.vendor.as_deref(), Some("zulu"));
    assert_eq!(found[0].download_version().as_deref(), Some("17"));

    std::fs::write(
        project.path().join(PROJECT_FILE),
        "[jdk]\nversion = \"x\"\n",
    )
    .expect("file");
    assert!(requirements(&fake, project.path()).is_err());
}

#[test]
fn an_installed_toolchain_is_given_and_kept() {
    let homes = tempfile::tempdir().expect("temp");
    let project = tempfile::tempdir().expect("temp");
    let registry = registry();
    registry
        .add(toolchain("zulu", "21.0.5", &homes.path().join("zulu-21")))
        .expect("add");
    let temurin = registry
        .add(toolchain(
            "temurin",
            "21.0.2",
            &homes.path().join("temurin-21"),
        ))
        .expect("add")
        .id;
    registry
        .add(toolchain(
            "temurin",
            "17.0.9",
            &homes.path().join("temurin-17"),
        ))
        .expect("add");
    let fake = Fake {
        answer: answer("21", Some("temurin")),
        ..Fake::default()
    };
    let mut detected = BTreeSet::new();
    let outcomes = check(&registry, &fake, project.path(), &mut detected).expect("check");
    let Outcome::Bound { toolchain, .. } = &outcomes[0] else {
        panic!("expected a binding, got {outcomes:?}");
    };
    assert_eq!(toolchain.id, temurin, "the preferred vendor first");
    assert_eq!(
        *fake.detections.borrow(),
        0,
        "something installed: no detection"
    );

    let outcomes = check(&registry, &fake, project.path(), &mut detected).expect("check");
    assert!(matches!(outcomes[0], Outcome::Kept { .. }));

    // A requirement the bound toolchain no longer meets gets another.
    let fake = Fake {
        answer: answer(">=17", None),
        ..Fake::default()
    };
    let outcomes = check(&registry, &fake, project.path(), &mut detected).expect("check");
    assert!(
        matches!(outcomes[0], Outcome::Kept { .. }),
        "21 still meets >=17"
    );
    let fake = Fake {
        answer: answer("17", None),
        ..Fake::default()
    };
    let outcomes = check(&registry, &fake, project.path(), &mut detected).expect("check");
    let Outcome::Bound { toolchain, .. } = &outcomes[0] else {
        panic!("expected a new binding, got {outcomes:?}");
    };
    assert_eq!(toolchain.version.to_string(), "17.0.9");
}

#[test]
fn nothing_installed_is_detected_once_then_offered_for_download() {
    let homes = tempfile::tempdir().expect("temp");
    let project = tempfile::tempdir().expect("temp");
    let registry = registry();
    let fake = Fake {
        answer: answer("21", Some("zulu")),
        packages: vec![
            json!({ "id": "t21", "vendor": "temurin", "vendorName": "Eclipse Temurin", "version": "21.0.9", "size": 200, "provider": { "plugin": "org.example.jvm", "id": "jdk" } }),
        ],
        found: RefCell::new(vec![toolchain(
            "temurin",
            "17.0.9",
            &homes.path().join("t17"),
        )]),
        registry: Some(std::sync::Arc::clone(&registry)),
        ..Fake::default()
    };
    let mut detected = BTreeSet::new();
    let outcomes = check(&registry, &fake, project.path(), &mut detected).expect("check");
    let Outcome::Missing { offer, .. } = &outcomes[0] else {
        panic!("expected nothing installed, got {outcomes:?}");
    };
    let offer = offer.as_ref().expect("an offer");
    assert_eq!(offer.package, "t21");
    assert_eq!(offer.name, "Eclipse Temurin 21.0.9");
    assert_eq!(offer.size, Some(200));
    assert_eq!(
        *fake.queries.borrow(),
        [
            json!({ "version": "21", "vendors": ["zulu"] }),
            json!({ "version": "21" })
        ],
        "the preferred vendor first, then any"
    );
    assert_eq!(*fake.detections.borrow(), 1);
    assert_eq!(
        registry.list(None).expect("list").len(),
        1,
        "what detection found is kept"
    );

    check(&registry, &fake, project.path(), &mut detected).expect("check");
    assert_eq!(
        *fake.detections.borrow(),
        1,
        "a kind is detected once per run"
    );
}

#[test]
fn a_required_vendor_is_offered_only() {
    let fake = Fake {
        packages: vec![
            json!({ "id": "t21", "vendor": "temurin", "version": "21.0.9", "provider": {} }),
        ],
        ..Fake::default()
    };
    let requirement =
        serde_json::from_value(json!({ "kind": "jdk", "version": "21", "vendor": "zulu" }))
            .expect("requirement");
    assert_eq!(offer(&fake, &requirement), None);
    assert_eq!(
        *fake.queries.borrow(),
        [json!({ "version": "21", "vendors": ["zulu"] })]
    );
}

#[test]
fn only_providers_of_what_a_project_has_are_asked() {
    let project = tempfile::tempdir().expect("temp");
    let fake = Fake {
        answer: answer("21", None),
        files: vec!["*.java".into()],
        ..Fake::default()
    };
    let asked = || {
        requirements(&fake, project.path())
            .expect("requirements")
            .len()
    };
    let concerned = || kinds(&fake, project.path()).expect("kinds");
    std::fs::write(project.path().join("main.py"), "").expect("write");
    assert_eq!((asked(), concerned()), (0, vec![]));
    std::fs::write(project.path().join("Main.java"), "").expect("write");
    assert_eq!((asked(), concerned()), (1, vec![jdk()]));
}
