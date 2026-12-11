//! The JVM Bridge plugin's process. The IDE starts it when another plugin first asks it
//! something.

use devforge_jvm_bridge_backend::JvmBridgePlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(JvmBridgePlugin::new()) {
        eprintln!("devforge-jvm-bridge: {error}");
        std::process::exit(1);
    }
}
