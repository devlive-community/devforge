//! The Jupyter plugin's process.

use devforge_jupyter_backend::JupyterPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(JupyterPlugin::default()) {
        eprintln!("devforge-jupyter: {error}");
        std::process::exit(1);
    }
}
