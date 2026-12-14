//! The Java plugin's process. The IDE starts it when a Java file is first opened.

use devforge_java_backend::JavaPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(JavaPlugin::default()) {
        eprintln!("devforge-java: {error}");
        std::process::exit(1);
    }
}
