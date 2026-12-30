//! The Vue plugin's process.

use devforge_vue_backend::VuePlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(VuePlugin::new()) {
        eprintln!("devforge-vue: {error}");
        std::process::exit(1);
    }
}
