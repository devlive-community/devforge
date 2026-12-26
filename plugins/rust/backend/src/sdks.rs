//! The toolchains of Rust on this computer: those of rustup, and others with a `cargo`.

use std::path::{Path, PathBuf};

use devforge_native::chosen::within;
use devforge_native::programs::{Variable, home};
use devforge_native::sdk::{self, Place, Sdk};

/// The kind of toolchain they are.
pub const KIND: &str = "rust";

/// Where rustup keeps its toolchains.
fn kept(variable: &Variable<'_>) -> Option<PathBuf> {
    let own = variable("RUSTUP_HOME").map(PathBuf::from);
    Some(
        own.or_else(|| Some(home(variable)?.join(".rustup")))?
            .join("toolchains"),
    )
}

/// Every `rustc` of this computer.
pub fn all(variable: &Variable<'_>) -> Vec<(&'static str, PathBuf)> {
    let mut places: Vec<Place> = kept(variable)
        .map(|kept| sdk::beside("rustup", &kept, "bin"))
        .unwrap_or_default();
    places.extend(sdk::on_path());
    if !cfg!(windows) {
        places.push(Place {
            how: "Homebrew",
            folder: "/opt/homebrew/opt/rust/bin".into(),
        });
    }
    sdk::programs_in(&["rustc"], &places)
}

/// What the `rustc` at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let said = sdk::ask(program, &["-vV"])?;
    let of = |key: &str| said.lines().find_map(|line| line.strip_prefix(key));
    let root = PathBuf::from(sdk::ask(program, &["--print", "sysroot"])?);
    let own = |name: &str| {
        let folders = [root.join("bin")]
            .into_iter()
            .chain(program.parent().map(Path::to_path_buf));
        within(&[name], folders).into_iter().next()
    };
    let mut programs = vec![("rustc", own("rustc")?), ("cargo", own("cargo")?)];
    // Not one that rustup would only pass on.
    let server = within(&["rust-analyzer"], [root.join("bin")]);
    programs.extend(server.into_iter().map(|server| ("rust-analyzer", server)));
    Some(Sdk {
        vendor: None,
        version: sdk::version(of("release:")?)?,
        arch: of("host:")?.trim().split('-').next()?.to_string(),
        home: root,
        programs,
    })
}

/// How rustup calls the toolchain in `home`, if it is one of its own.
pub fn name(home: &Path, variable: &Variable<'_>) -> Option<String> {
    let kept = kept(variable)?;
    (home.parent()? == kept)
        .then(|| Some(home.file_name()?.to_string_lossy().into_owned()))
        .flatten()
}
