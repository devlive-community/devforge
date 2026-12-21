//! The OpenAI-compatible plugin's process. The IDE starts it when an AI feature first asks.

use devforge_ai_openai_compatible_backend::CompatiblePlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(CompatiblePlugin::default()) {
        eprintln!("devforge-ai-openai-compatible: {error}");
        std::process::exit(1);
    }
}
