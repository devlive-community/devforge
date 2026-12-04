//! Builds the test plugin component once per test run.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Bytes of `fixtures/hello-plugin` built for `wasm32-wasip2`. Requires that target.
pub(crate) fn hello_plugin() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target_dir = manifest_dir.join("../../../target/wasm-fixtures");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = Command::new(cargo)
            .args([
                "build",
                "--quiet",
                "--release",
                "--target",
                "wasm32-wasip2",
                "--manifest-path",
            ])
            .arg(manifest_dir.join("fixtures/hello-plugin/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("run cargo to build the test plugin");
        assert!(
            status.success(),
            "building the test plugin failed (is the wasm32-wasip2 target installed?)"
        );
        let path: PathBuf = target_dir.join("wasm32-wasip2/release/hello_plugin.wasm");
        std::fs::read(&path).expect("read the test plugin")
    })
}
