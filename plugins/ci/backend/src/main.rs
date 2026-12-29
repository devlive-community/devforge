//! The CI plugin's process. The IDE starts it when a YAML file is first opened.

use devforge_ci_backend::CiPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(CiPlugin) {
        eprintln!("devforge-ci: {error}");
        std::process::exit(1);
    }
}
