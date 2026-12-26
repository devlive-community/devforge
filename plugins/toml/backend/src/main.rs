//! The TOML plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_toml_backend::TomlPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(TomlPlugin::default()) {
        eprintln!("devforge-toml: {error}");
        std::process::exit(1);
    }
}
