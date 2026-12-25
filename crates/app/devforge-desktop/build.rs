fn main() {
    // The shipped plugins are assembled there by `cargo xtask bundle-plugins` (run before
    // `tauri dev` and `tauri build`); bundling needs the folder even when they are not.
    let plugins =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/bundled-plugins");
    if let Err(error) = std::fs::create_dir_all(&plugins) {
        println!(
            "cargo::warning=cannot create {}: {error}",
            plugins.display()
        );
    }
    #[cfg(feature = "shell")]
    tauri_build::build();
}
