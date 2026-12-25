//! The Properties plugin's process. The IDE starts it when a file the plugin reads is first
//! opened.

use devforge_properties_backend::PropertiesPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(PropertiesPlugin::default()) {
        eprintln!("devforge-properties: {error}");
        std::process::exit(1);
    }
}
