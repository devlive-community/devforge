//! Builds the test debug adapter once per test run.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Path of `fixtures/fake-adapter` built for the host target.
pub(crate) fn fake_adapter() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target_dir = manifest_dir.join("../../../target/process-fixtures");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = Command::new(cargo)
            .args(["build", "--quiet", "--manifest-path"])
            .arg(manifest_dir.join("fixtures/fake-adapter/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("run cargo to build the test adapter");
        assert!(status.success(), "building the test adapter failed");
        let name = format!("fake-adapter{}", std::env::consts::EXE_SUFFIX);
        target_dir.join("debug").join(name)
    })
}
