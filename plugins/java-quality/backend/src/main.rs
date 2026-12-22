//! The Java Code Quality plugin's process. The IDE starts it when code is first checked.

use devforge_java_quality_backend::QualityPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(QualityPlugin::new()) {
        eprintln!("devforge-java-quality: {error}");
        std::process::exit(1);
    }
}
