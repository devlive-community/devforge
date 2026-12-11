//! The terminal plugin's process. The IDE starts it when the panel first asks for a terminal
//! and stops it when the plugin is turned off; its shells end with it.

use devforge_terminal_backend::TerminalPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(TerminalPlugin::new()) {
        eprintln!("devforge-terminal: {error}");
        std::process::exit(1);
    }
}
