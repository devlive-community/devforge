//! The Git plugin's process. The IDE starts it when the commit tool window first asks for the
//! project's changes and stops it when the plugin is turned off.

use devforge_git_backend::GitPlugin;

fn main() {
    // Run by git to answer for an account (see the SDK's askpass).
    devforge_process_sdk::askpass::answer_if_asked();
    if let Err(error) = devforge_process_sdk::serve(GitPlugin::new()) {
        eprintln!("devforge-git: {error}");
        std::process::exit(1);
    }
}
