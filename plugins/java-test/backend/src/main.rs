//! The Java test plugin's process. The IDE starts it when a JUnit configuration first runs.

use devforge_java_test_backend::TestPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(TestPlugin::new()) {
        eprintln!("devforge-java-test: {error}");
        std::process::exit(1);
    }
}
