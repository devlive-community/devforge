//! The Claude plugin's process. The IDE starts it when an AI feature first asks.

use devforge_ai_anthropic_backend::AnthropicPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(AnthropicPlugin::default()) {
        eprintln!("devforge-ai-anthropic: {error}");
        std::process::exit(1);
    }
}
