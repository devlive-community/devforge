//! The .editorconfig plugin's process. The IDE starts it when a file is opened that such rules
//! may be about.

use devforge_editorconfig_backend::EditorconfigPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(EditorconfigPlugin) {
        eprintln!("devforge-editorconfig: {error}");
        std::process::exit(1);
    }
}
