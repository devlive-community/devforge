//! Builds the sample plugins once per test run.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn build(sample: &str, args: &[&str]) {
    let root = root();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--quiet", "--release"])
        .args(args)
        .arg("--manifest-path")
        .arg(root.join("plugins/samples").join(sample).join("Cargo.toml"))
        .arg("--target-dir")
        .arg(root.join("target/plugin-samples"))
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("run cargo to build a sample plugin");
    assert!(status.success(), "building {sample} failed");
}

/// A sample plugin: its directory and its built entry.
pub(crate) struct Sample {
    pub dir: PathBuf,
    pub entry: &'static str,
    pub binary: PathBuf,
    pub executable: bool,
}

pub(crate) fn counter_wasm() -> &'static Sample {
    static SAMPLE: OnceLock<Sample> = OnceLock::new();
    SAMPLE.get_or_init(|| {
        build("counter-wasm", &["--target", "wasm32-wasip2"]);
        Sample {
            dir: root().join("plugins/samples/counter-wasm"),
            entry: "plugin.wasm",
            binary: root().join("target/plugin-samples/wasm32-wasip2/release/counter_wasm.wasm"),
            executable: false,
        }
    })
}

pub(crate) fn counter_process() -> &'static Sample {
    static SAMPLE: OnceLock<Sample> = OnceLock::new();
    SAMPLE.get_or_init(|| {
        build("counter-process", &[]);
        let name = format!("counter-process{}", std::env::consts::EXE_SUFFIX);
        Sample {
            dir: root().join("plugins/samples/counter-process"),
            entry: "bin/counter-process",
            binary: root().join("target/plugin-samples/release").join(name),
            executable: true,
        }
    })
}
