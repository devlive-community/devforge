//! The JSON plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_json_backend::JsonPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(JsonPlugin::default()) {
        eprintln!("devforge-json: {error}");
        std::process::exit(1);
    }
}
