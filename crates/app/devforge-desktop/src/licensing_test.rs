use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manager::{DisabledList, EntitlementProvider, LicenseInfo, edition_feature};
use devforge_plugin_manifest::Edition;
use serde_json::{Value, json};

use super::{LicenseActivation, LicenseView, Licensing, Step};
use crate::plugins::tests::fixture;
use crate::testing::FakeShell;

const PROFILER: &str = "org.example.profiler";

struct Granted(Edition);

impl EntitlementProvider for Granted {
    fn edition(&self) -> Edition {
        self.0
    }

    fn is_entitled(&self, feature: &str) -> bool {
        [Edition::Community, Edition::Ultimate]
            .into_iter()
            .filter(|edition| *edition <= self.0)
            .any(|edition| edition_feature(edition) == feature)
    }

    fn license(&self) -> LicenseInfo {
        LicenseInfo {
            edition: self.0,
            licensee: (self.0 == Edition::Ultimate).then(|| "Ada".to_string()),
            expires_ms: None,
        }
    }
}

/// Activates the key `good`; `deactivate` goes back to the Community edition.
struct Fake {
    edition: Mutex<Edition>,
}

impl LicenseActivation for Fake {
    fn entitlements(&self) -> Arc<dyn EntitlementProvider> {
        Arc::new(Granted(*self.edition.lock().expect("lock")))
    }

    fn steps(&self) -> Vec<Step> {
        vec![Step::Key, Step::Deactivate]
    }

    fn call(&self, method: &str, params: &Value) -> Result<Value> {
        match method {
            "key" if params["key"] == "good" => {
                *self.edition.lock().expect("lock") = Edition::Ultimate;
                Ok(Value::Null)
            }
            "key" => Err(Error::new("license.malformed")),
            _ => {
                *self.edition.lock().expect("lock") = Edition::Community;
                Ok(json!({}))
            }
        }
    }
}

fn running(f: &crate::plugins::tests::Fixture) -> bool {
    f.plugins
        .registry()
        .get(&PluginId::parse(PROFILER).expect("id"))
        .is_some_and(|record| record.state.contributes())
}

#[test]
fn the_license_decides_what_runs_and_pages_hear_when_it_changed() {
    let f = fixture("en-US");
    let dir = f.user.root().join(PROFILER);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("plugin.toml"),
        format!(
            "schema = 1\n[plugin]\nid = \"{PROFILER}\"\nname = \"Profiler\"\nversion = \"1.0.0\"\nedition = \"ultimate\"\n[compatibility]\nplatform = \"*\"\n"
        ),
    )
    .expect("manifest");
    let _ = f.load(&DisabledList::default());
    assert!(!running(&f), "the Community edition does not run it");

    let licensing = Licensing::new(Arc::clone(&f.plugins), Arc::new(FakeShell::default()));
    assert_eq!(
        licensing.view(),
        LicenseView {
            edition: Edition::Community,
            licensee: None,
            expires_ms: None,
            steps: Vec::new(),
        }
    );
    assert_eq!(
        licensing.call("key", &json!({})).expect_err("none").code(),
        "license.activation.unavailable"
    );

    let heard = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&heard);
    licensing.observe(move |view| told.lock().expect("lock").push(view.edition));
    licensing.set_activation(Arc::new(Fake {
        edition: Mutex::new(Edition::Community),
    }));
    assert_eq!(licensing.view().steps, [Step::Key, Step::Deactivate]);
    assert_eq!(
        licensing
            .call("trial", &json!({}))
            .expect_err("not offered")
            .code(),
        "license.method.unsupported"
    );
    assert_eq!(
        licensing
            .call("key", &json!({ "key": "bad" }))
            .expect_err("bad")
            .code(),
        "license.malformed"
    );
    assert!(!running(&f));

    licensing
        .call("key", &json!({ "key": "good" }))
        .expect("activate");
    assert!(running(&f), "activated, it runs");
    assert_eq!(licensing.view().licensee.as_deref(), Some("Ada"));
    licensing
        .call("deactivate", &json!({}))
        .expect("deactivate");
    assert!(!running(&f), "deactivated, it stops");
    assert_eq!(
        *heard.lock().expect("lock"),
        [Edition::Community, Edition::Ultimate, Edition::Community]
    );
}

#[test]
fn every_method_belongs_to_one_step() {
    assert_eq!(Step::of("signIn.poll"), Some(Step::Account));
    assert_eq!(Step::of("offline.response"), Some(Step::Offline));
    assert_eq!(Step::of("deactivate"), Some(Step::Deactivate));
    assert_eq!(Step::of("restore"), None);
}

#[test]
fn a_license_that_changed_by_itself_is_followed_on_refresh_once() {
    let f = fixture("en-US");
    let _ = f.load(&DisabledList::default());
    let licensing = Licensing::new(Arc::clone(&f.plugins), Arc::new(FakeShell::default()));
    licensing.refresh();
    let fake = Arc::new(Fake {
        edition: Mutex::new(Edition::Community),
    });
    let heard = Arc::new(Mutex::new(0));
    let told = Arc::clone(&heard);
    licensing.observe(move |_| *told.lock().expect("lock") += 1);
    licensing.set_activation(Arc::clone(&fake) as Arc<dyn LicenseActivation>);
    licensing.refresh();
    assert_eq!(*heard.lock().expect("lock"), 1, "nothing changed");
    // Renewed in the background.
    *fake.edition.lock().expect("lock") = Edition::Ultimate;
    licensing.refresh();
    licensing.refresh();
    assert_eq!(*heard.lock().expect("lock"), 2);
    assert_eq!(licensing.view().edition, Edition::Ultimate);
}
