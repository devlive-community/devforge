//! The Gradle plugin's process. The IDE starts it when another plugin first asks it something,
//! such as the toolchains plugin looking for Gradle distributions.

use devforge_gradle_backend::GradlePlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(GradlePlugin::new()) {
        eprintln!("devforge-gradle: {error}");
        std::process::exit(1);
    }
}
