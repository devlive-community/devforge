//! The toolchains plugin's process. The IDE starts it when the plugin's UI first asks for
//! toolchains and stops it when the plugin is turned off.

use devforge_toolchains_backend::ToolchainsPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(ToolchainsPlugin::new()) {
        eprintln!("devforge-toolchains: {error}");
        std::process::exit(1);
    }
}
