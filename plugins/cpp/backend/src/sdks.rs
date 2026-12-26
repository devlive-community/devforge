//! The compilers of C and C++ on this computer: Clang and GCC.

use std::path::{Path, PathBuf};

use devforge_native::chosen::within;
use devforge_native::programs::{Variable, llvm_folders, of_xcode};
use devforge_native::sdk::{self, Place, Sdk};

/// The kind of toolchain they are.
pub const KIND: &str = "cpp";

/// The compilers for C, and those for C++ of the same installation.
const COMPILERS: &[(&str, &str)] = &[("clang", "clang++"), ("gcc", "g++")];
/// Versions installed beside each other.
const VERSIONED: std::ops::RangeInclusive<u32> = 7..=30;

/// The names of the compilers for C.
fn names() -> Vec<String> {
    let plain = COMPILERS.iter().map(|(c, _)| (*c).to_string());
    let versioned = VERSIONED
        .rev()
        .flat_map(|n| COMPILERS.iter().map(move |(c, _)| format!("{c}-{n}")));
    plain.chain(versioned).collect()
}

/// Every compiler for C of this computer.
pub fn all(variable: &Variable<'_>) -> Vec<(&'static str, PathBuf)> {
    let mut places = sdk::on_path();
    places.extend(llvm_folders().into_iter().map(|folder| Place {
        how: "LLVM",
        folder,
    }));
    if cfg!(target_os = "macos") {
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let kept = sdk::beside("Homebrew", Path::new(parent), "bin");
            places.extend(kept.into_iter().filter(|place| {
                let formula = place.folder.parent().and_then(Path::file_name);
                let formula = formula.unwrap_or_default().to_string_lossy();
                formula.starts_with("llvm@") || formula.starts_with("gcc")
            }));
        }
    }
    if let Some(root) = variable("MSYS2_ROOT").filter(|_| cfg!(windows)) {
        for inner in ["ucrt64/bin", "mingw64/bin", "clang64/bin"] {
            places.push(Place {
                how: "MSYS2",
                folder: Path::new(&root).join(inner),
            });
        }
    }
    let names = names();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut found = sdk::programs_in(&names, &places);
    found.extend(of_xcode("clang").map(|program| ("Xcode", program)));
    found
}

/// The compiler for C in the folder `dir` the user chose.
pub fn within_folder(dir: &Path) -> Option<PathBuf> {
    let names = names();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let folders = ["bin", "usr/bin", ""].map(|inner| dir.join(inner));
    within(&names, folders).into_iter().next()
}

/// The compiler for C++ beside that for C at `program`.
fn plus(program: &Path) -> Option<PathBuf> {
    let name = program.file_name()?.to_string_lossy().into_owned();
    let (c, plus) = COMPILERS.iter().find(|(c, _)| name.starts_with(c))?;
    let other = program.with_file_name(name.replacen(c, plus, 1));
    other.is_file().then_some(other)
}

/// Who made the compiler that says `about` itself. Only the first line: those after it name the
/// system it builds for, `arm64-apple-darwin` with LLVM's, too.
fn vendor(about: &str) -> &'static str {
    let first = about.lines().next().unwrap_or_default().to_lowercase();
    if first.contains("apple") {
        "apple"
    } else if first.contains("clang") {
        "llvm"
    } else {
        "gcc"
    }
}

/// What the compiler for C at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let vendor = vendor(&sdk::ask(program, &["--version"])?);
    let version = if vendor == "gcc" {
        sdk::ask(program, &["-dumpfullversion"])
    } else {
        sdk::ask(program, &["-dumpversion"])
    };
    let machine = sdk::ask(program, &["-dumpmachine"])?;
    let real = std::fs::canonicalize(program).ok()?;
    let mut home = real.parent()?.parent()?.to_path_buf();
    if sdk::shared(&home) {
        // The folder of its own headers says which it is.
        let include = PathBuf::from(sdk::ask(program, &["-print-file-name=include"])?);
        home = std::fs::canonicalize(include).ok()?.parent()?.to_path_buf();
    }
    let mut programs = vec![("cc", program.to_path_buf()), ("cxx", plus(program)?)];
    let server = within(&["clangd"], program.parent().map(Path::to_path_buf));
    programs.extend(server.into_iter().map(|server| ("clangd", server)));
    Some(Sdk {
        vendor: Some(vendor.into()),
        version: sdk::version(&version?)?,
        arch: machine.split('-').next()?.to_string(),
        home,
        programs,
    })
}

#[cfg(test)]
#[path = "sdks_test.rs"]
mod tests;
