//! lua-language-server as its makers release it, for a computer that has none.

use std::path::{Path, PathBuf};

use devforge_fetched::Package;

pub const NAME: &str = "lua-language-server";
const VERSION: &str = "3.19.4";
/// The system, its architecture, what the release's file is called after its version, its size
/// and its SHA-256.
type File = (&'static str, &'static str, &'static str, u64, &'static str);
const FILES: &[File] = &[
    (
        "macos",
        "aarch64",
        "darwin-arm64.tar.gz",
        3_314_074,
        "989887857042ee424e0685f2c75cf0081e4e939a56ffcbac4b4a393988066993",
    ),
    (
        "macos",
        "x86_64",
        "darwin-x64.tar.gz",
        2_340_857,
        "3072a274b6b912a3b5c683d908f54d25be24b09df89a2f4eef39376766087bd4",
    ),
    (
        "linux",
        "aarch64",
        "linux-arm64.tar.gz",
        2_632_765,
        "daf2d6378fb77f33276918503e2bef365c68f5b53961e0a6a66ae22657340e6d",
    ),
    (
        "linux",
        "x86_64",
        "linux-x64.tar.gz",
        3_721_552,
        "a43117ea088ff99c5b312e57c2d491d5fe4d31c9014550778d95aee1e356a558",
    ),
    (
        "windows",
        "x86_64",
        "win32-x64.zip",
        4_504_607,
        "2e4c5e5bf7c0efc88af194c16e5defe2bda684ed9c26bdcdfeb8408ca889e95c",
    ),
];

fn entry() -> &'static str {
    if cfg!(windows) {
        "bin/lua-language-server.exe"
    } else {
        "bin/lua-language-server"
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
        license: Some("MIT".into()),
        why: "download.server".into(),
        setting: Some(crate::OWN_SERVER.into()),
        url: format!(
            "https://github.com/LuaLS/lua-language-server/releases/download/{VERSION}/{NAME}-{VERSION}-{file}"
        ),
        sha256: (*sha256).into(),
        size: Some(*size),
        entry: entry().into(),
    })
}

#[cfg(test)]
#[path = "server_test.rs"]
mod tests;
