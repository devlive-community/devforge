//! The Kotlin compilers: those on this computer and the releases to download. A project with a
//! build tool brings its own; one is for a file that is run by itself.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use devforge_fetched::releases::{compare, text};
use devforge_fetched::{Release, Releases, Sum};
use devforge_native::chosen::within;
use devforge_native::programs::{Variable, home};
use devforge_native::sdk::{Place, Sdk, beside, on_path, programs_in, version};

pub const KIND: &str = "kotlin";
pub const KOTLINC: &str = "kotlinc";
/// Every version there is.
const LIST: &str =
    "https://repo1.maven.org/maven2/org/jetbrains/kotlin/kotlin-compiler/maven-metadata.xml"; // df-allow: forbidden-words the makers' own group
const FROM: &str = "https://github.com/JetBrains/kotlin/releases/download"; // df-allow: forbidden-words the makers' own repository
/// The oldest one offered.
const OLDEST: &str = "1.9.0";

pub static KOTLIN: LazyLock<Releases> = LazyLock::new(|| {
    Releases::new(("kotlinlang.org", "Kotlin"), 2, |host| {
        Ok(listed(&text(host, LIST)?))
    })
});

fn listed(metadata: &str) -> Vec<Release> {
    let versions = metadata.split("<version>").skip(1);
    let versions = versions.filter_map(|rest| Some(rest.split_once("</version>")?.0.trim()));
    versions
        .filter(|version| compare(version, OLDEST).is_ge())
        .map(|version| {
            let url = format!("{FROM}/v{version}/kotlin-compiler-{version}.zip");
            Release {
                version: version.into(),
                sum: Sum::At(format!("{url}.sha256")),
                url,
                size: None,
                lts: false,
            }
        })
        .collect()
}

/// Every `kotlinc` of this computer.
pub fn all(variable: &Variable<'_>) -> Vec<(&'static str, PathBuf)> {
    let mut places = on_path();
    places.extend(variable("KOTLIN_HOME").map(|home| Place {
        how: "KOTLIN_HOME",
        folder: Path::new(&home).join("bin"),
    }));
    if cfg!(windows) {
        places.extend(variable("SCOOP").map(|scoop| Place {
            how: "scoop",
            folder: Path::new(&scoop).join("apps/kotlin/current/bin"),
        }));
    } else {
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            places.push(Place {
                how: "Homebrew",
                folder: Path::new(parent).join("kotlin/libexec/bin"),
            });
        }
        places.push(Place {
            how: "snap",
            folder: "/snap/kotlin/current/bin".into(),
        });
    }
    if let Some(home) = home(variable) {
        places.extend(beside(
            "sdkman",
            &home.join(".sdkman/candidates/kotlin"),
            "bin",
        ));
    }
    programs_in(&[KOTLINC], &places)
}

/// What the `kotlinc` at `program` is, from the file beside its folder: it would start a JVM to
/// say so itself.
pub fn describe(program: &Path) -> Option<Sdk> {
    let program = std::fs::canonicalize(program).ok()?;
    let folder = program.parent()?;
    // Homebrew's own `kotlinc` starts the one in `libexec`.
    let homes = [
        folder.parent()?.to_path_buf(),
        folder.parent()?.join("libexec"),
    ];
    let home = homes
        .into_iter()
        .find(|home| home.join("build.txt").is_file())?;
    let said = std::fs::read_to_string(home.join("build.txt")).ok()?;
    let own = said.trim().split("-release").next()?;
    Some(Sdk {
        vendor: None,
        version: version(own)?,
        arch: String::new(),
        programs: within(&[KOTLINC], [home.join("bin")])
            .into_iter()
            .map(|path| (KOTLINC, path))
            .collect(),
        home,
    })
}

#[cfg(test)]
#[path = "sdks_test.rs"]
mod tests;
