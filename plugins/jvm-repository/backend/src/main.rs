//! The JVM repository plugin's process. The IDE starts it when a plugin first calls its service.

use devforge_jvm_repository_backend::RepositoryPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(RepositoryPlugin::new()) {
        eprintln!("devforge-jvm-repository: {error}");
        std::process::exit(1);
    }
}
