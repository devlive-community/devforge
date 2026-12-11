//! The Java debugger plugin's process. The IDE starts it when a Java program is first debugged.

use devforge_java_debug_backend::DebugPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(DebugPlugin) {
        eprintln!("devforge-java-debug: {error}");
        std::process::exit(1);
    }
}
