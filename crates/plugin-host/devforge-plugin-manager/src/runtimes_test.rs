use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::Result;
use devforge_ext::Scope;
use devforge_plugin_manifest::{Manifest, Runtime};

use super::RuntimeLoaders;
use crate::{Origin, PluginInstance, PluginLoader, PluginRecord, PluginState};

struct Named(&'static str);

impl PluginInstance for Named {
    fn activate(&self) -> Result<()> {
        Ok(())
    }

    fn handle_command(&self, _id: &str, _args: &serde_json::Value) -> Result<serde_json::Value> {
        Ok(self.0.into())
    }
}

struct Loader(&'static str);

impl PluginLoader for Loader {
    fn load(&self, _record: &PluginRecord, _scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        Ok(Arc::new(Named(self.0)))
    }
}

fn record(runtime: &str) -> PluginRecord {
    let entry = if runtime.is_empty() {
        String::new()
    } else {
        format!("runtime = \"{runtime}\"\nentry = \"x\"\n")
    };
    let manifest = Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.x\"\nname = \"plugin.x.name\"\nversion = \"1.0.0\"\n{entry}"
    ))
    .expect("manifest");
    PluginRecord {
        manifest: Arc::new(manifest),
        location: PathBuf::from("/plugins/x"),
        origin: Origin::User,
        reasons: BTreeSet::new(),
        state: PluginState::Resolved,
        pinned: false,
        problem: None,
    }
}

#[test]
fn dispatches_by_runtime() {
    let loaders = RuntimeLoaders::new()
        .with(Runtime::Wasm, Arc::new(Loader("wasm")))
        .with(Runtime::Process, Arc::new(Loader("process")));
    let scope = Scope::root("test");
    for runtime in ["wasm", "process"] {
        let instance = loaders.load(&record(runtime), &scope).expect("load");
        assert_eq!(
            instance
                .handle_command("which", &serde_json::Value::Null)
                .expect("call"),
            runtime
        );
    }
    let error = loaders.load(&record("native"), &scope).err().expect("none");
    assert_eq!(error.code(), "plugin.runtime.unavailable");
    let error = loaders.load(&record(""), &scope).err().expect("no code");
    assert_eq!(error.code(), "plugin.runtime.none");
}
