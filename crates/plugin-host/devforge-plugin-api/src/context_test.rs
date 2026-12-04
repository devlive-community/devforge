use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use devforge_base::Result;
use devforge_core::{AppConfig, Application};
use devforge_ext::{ExtensionPointDescriptor, Topic};
use serde_json::{Value, json};

use crate::{NativeCatalog, NativePluginDescriptor, Plugin, PluginContext};

const GREETED: Topic<String> = Topic::new("test.greeted");
const POINT: &str = "org.devlive.devforge.platform.greeters";

struct Greeter {
    seen: Arc<Mutex<Vec<String>>>,
}

impl Plugin for Greeter {
    fn activate(&self, context: &PluginContext) -> Result<()> {
        context.register_command("greeter.hello", None, |_, args| {
            Ok(json!(format!(
                "hello {}",
                args["name"].as_str().unwrap_or("?")
            )))
        })?;
        let seen = Arc::clone(&self.seen);
        context.subscribe(&GREETED, move |name: &String| {
            seen.lock().expect("lock").push(name.clone())
        })?;
        context.register_extension(POINT, Some("default"), 7_u32)?;
        Ok(())
    }

    fn implementation(&self, name: &str) -> Option<Arc<dyn Any + Send + Sync>> {
        (name == "greeter-impl").then(|| Arc::new(42_u32) as Arc<dyn Any + Send + Sync>)
    }
}

const MANIFEST: &str = r#"
schema = 1
[plugin]
id = "org.devlive.devforge.greeter"
name = "plugin.greeter.name"
version = "1.0.0"
runtime = "native"
"#;

fn create() -> Box<dyn Plugin> {
    Box::new(Greeter {
        seen: Arc::new(Mutex::new(Vec::new())),
    })
}

#[test]
fn registrations_follow_the_plugin_scope() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = Application::start(AppConfig {
        data_dir: dir.path().to_path_buf(),
        version: "1.0.0".into(),
        max_parallel_tasks: 2,
    })
    .expect("start");
    app.extensions
        .declare(ExtensionPointDescriptor {
            id: POINT.into(),
            owner: devforge_base::PluginId::platform(),
            dynamic: true,
            declarative: false,
        })
        .expect("declare");

    let mut catalog = NativeCatalog::new();
    let manifest = Arc::clone(
        catalog
            .add(NativePluginDescriptor {
                manifest: MANIFEST,
                create,
            })
            .expect("add"),
    );
    let (_, descriptor) = catalog.find(manifest.id()).expect("find");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let plugin = Greeter {
        seen: Arc::clone(&seen),
    };
    let _also_constructible = (descriptor.create)();

    let context = PluginContext::new(
        Arc::clone(&manifest),
        Arc::clone(&app),
        dir.path().join("greeter"),
    );
    plugin.activate(&context).expect("activate");

    let keys: HashMap<String, Value> = HashMap::new();
    assert_eq!(
        app.commands
            .execute("greeter.hello", &keys, json!({ "name": "devforge" }))
            .expect("run"),
        json!("hello devforge")
    );
    context
        .publish(&GREETED, &"ada".to_string())
        .expect("publish");
    assert_eq!(*seen.lock().expect("lock"), ["ada"]);
    assert_eq!(*app.extensions.instances::<u32>(POINT)[0], 7);
    let implementation = plugin.implementation("greeter-impl").expect("impl");
    assert_eq!(implementation.downcast_ref::<u32>(), Some(&42));

    plugin.deactivate(&context).expect("deactivate");
    assert!(context.scope.dispose().is_clean());
    assert!(app.commands.info("greeter.hello").is_none());
    assert!(app.extensions.instances::<u32>(POINT).is_empty());
    app.bus
        .publish(&GREETED, &"bob".to_string())
        .expect("publish");
    assert_eq!(seen.lock().expect("lock").len(), 1);
    app.shutdown();
}

#[test]
fn catalog_accepts_only_native_manifests() {
    let mut catalog = NativeCatalog::new();
    let wasm = NativePluginDescriptor {
        manifest: "schema = 1\n[plugin]\nid = \"org.devlive.devforge.w\"\nname = \"plugin.w.name\"\nversion = \"1.0.0\"\nruntime = \"wasm\"\nentry = \"w.wasm\"\n",
        create,
    };
    assert_eq!(
        catalog.add(wasm).expect_err("wasm").code(),
        "plugin.native.wrong-runtime"
    );
    catalog
        .add(NativePluginDescriptor {
            manifest: MANIFEST,
            create,
        })
        .expect("first");
    assert_eq!(
        catalog
            .add(NativePluginDescriptor {
                manifest: MANIFEST,
                create
            })
            .expect_err("dup")
            .code(),
        "plugin.already-registered"
    );
    assert_eq!(catalog.manifests().count(), 1);
}
