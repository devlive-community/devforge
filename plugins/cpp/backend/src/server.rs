//! clangd as its makers release it, for a computer that has none.

use std::path::{Path, PathBuf};

use devforge_fetched::Package;

pub const NAME: &str = "clangd";
const VERSION: &str = "23.1.0";
/// The system, its architecture, the release's file, its size and its SHA-256. That for Windows
/// runs on ARM too, as the system translates it.
type File = (&'static str, &'static str, &'static str, u64, &'static str);
const FILES: &[File] = &[
    (
        "macos",
        "aarch64",
        "mac",
        100_060_151,
        "1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253",
    ),
    (
        "macos",
        "x86_64",
        "mac",
        100_060_151,
        "1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253",
    ),
    (
        "linux",
        "x86_64",
        "linux",
        117_949_007,
        "e53b1a96196095faedb7642cf64964f7fb9ad4a0c1f00dd2c172a3d9dcbafdfd",
    ),
    (
        "windows",
        "x86_64",
        "windows",
        29_690_805,
        "23412a240756a162e7b98a282f36aa2a23a88db5ce16a0cbc4fef7253768c810",
    ),
    (
        "windows",
        "aarch64",
        "windows",
        29_690_805,
        "23412a240756a162e7b98a282f36aa2a23a88db5ce16a0cbc4fef7253768c810",
    ),
];

fn entry() -> &'static str {
    if cfg!(windows) {
        "bin/clangd.exe"
    } else {
        "bin/clangd"
    }
}

/// The one downloaded into `data`.
pub fn here(data: &Path) -> Option<PathBuf> {
    Package::here(data, NAME, entry())
}

/// Its release for the system called `os` and `arch` as Rust names them; none where there is none.
pub fn package(os: &str, arch: &str) -> Option<Package> {
    let (_, _, file, size, sha256) = FILES
        .iter()
        .find(|(for_os, for_arch, ..)| *for_os == os && *for_arch == arch)?;
    Some(Package {
        name: NAME.into(),
        version: VERSION.into(),
        license: Some("Apache-2.0 WITH LLVM-exception".into()),
        why: "download.server".into(),
        setting: Some(crate::OWN_SERVER.into()),
        url: format!(
            "https://github.com/clangd/clangd/releases/download/{VERSION}/clangd-{file}-{VERSION}.zip"
        ),
        sha256: (*sha256).into(),
        size: Some(*size),
        entry: entry().into(),
    })
}

#[cfg(test)]
#[path = "server_test.rs"]
mod tests;
