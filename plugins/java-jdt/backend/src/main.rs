//! The Java language server plugin's process. The IDE starts it when a project window first
//! opens a Java file and asks how to start the language server.

use devforge_java_jdt_backend::JdtPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(JdtPlugin::new()) {
        eprintln!("devforge-java-jdt: {error}");
        std::process::exit(1);
    }
}
