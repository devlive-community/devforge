//! The Git plugin's process. The IDE starts it when the commit tool window first asks for the
//! project's changes and stops it when the plugin is turned off.

use devforge_git_backend::GitPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(GitPlugin::new()) {
        eprintln!("devforge-git: {error}");
        std::process::exit(1);
    }
}
