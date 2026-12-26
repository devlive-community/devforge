//! The Project Scripts plugin's process.

use devforge_scripts_backend::ScriptsPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(ScriptsPlugin) {
        eprintln!("devforge-scripts: {error}");
        std::process::exit(1);
    }
}
