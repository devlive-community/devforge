//! The Developer Tools plugin's process. The IDE starts it when its window first asks something.

use devforge_dev_tools_backend::ToolsPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(ToolsPlugin) {
        eprintln!("devforge-dev-tools: {error}");
        std::process::exit(1);
    }
}
