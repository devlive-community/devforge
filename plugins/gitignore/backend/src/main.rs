//! The .gitignore plugin's process. The IDE starts it when a `.gitignore` is first opened.

use devforge_gitignore_backend::GitignorePlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(GitignorePlugin) {
        eprintln!("devforge-gitignore: {error}");
        std::process::exit(1);
    }
}
