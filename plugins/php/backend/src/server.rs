//! phpactor as its makers release it, for a computer without a PHP language server: one file, the
//! same for every system, that the project's PHP runs.

use std::path::{Path, PathBuf};

use devforge_fetched::Package;

pub const NAME: &str = "phpactor";
const FILE: &str = "phpactor.phar";
const VERSION: &str = "2026.11.22.0";
/// The oldest PHP that runs it.
pub const PHP: (u32, u32) = (8, 1);

/// The one downloaded into `data`.
pub fn here(data: &Path) -> Option<PathBuf> {
    Package::here(data, NAME, FILE)
}

pub fn package() -> Package {
    Package {
        name: NAME.into(),
        version: VERSION.into(),
        license: Some("MIT".into()),
        why: "download.server".into(),
        setting: Some(crate::OWN_SERVER.into()),
        url: format!("https://github.com/phpactor/phpactor/releases/download/{VERSION}/{FILE}"),
        sha256: "1ae84e18348754a94ad28b14d3ec341aded0d2c082be61e155bc33fc42690659".into(),
        size: Some(4_816_289),
        entry: FILE.into(),
    }
}
