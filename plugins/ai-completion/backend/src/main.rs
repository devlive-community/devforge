//! The AI completion plugin's process. The IDE starts it when the editor first asks for a
//! suggestion.

use devforge_ai_completion_backend::CompletionPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(CompletionPlugin) {
        eprintln!("devforge-ai-completion: {error}");
        std::process::exit(1);
    }
}
