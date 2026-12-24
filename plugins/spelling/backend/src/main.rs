//! The Spelling plugin's process. The IDE starts it when a file it checks is first opened.

use devforge_spelling_backend::SpellingPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(SpellingPlugin) {
        eprintln!("devforge-spelling: {error}");
        std::process::exit(1);
    }
}
