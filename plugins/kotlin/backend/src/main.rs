//! The Kotlin plugin's process. The IDE starts it when a Kotlin file is first opened or run.

use devforge_kotlin_backend::KotlinPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(KotlinPlugin::new()) {
        eprintln!("devforge-kotlin: {error}");
        std::process::exit(1);
    }
}
