//! The JavaScript plugin's process. The IDE starts it when a file of its is first opened or a
//! script is run.

use devforge_javascript_backend::JavaScriptPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(JavaScriptPlugin::new()) {
        eprintln!("devforge-javascript: {error}");
        std::process::exit(1);
    }
}
