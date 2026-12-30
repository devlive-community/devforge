//! The Kotlin plugin's process. The IDE starts it when a Kotlin file is first opened or run. Started
//! as `devforge-kotlin work` it compiles and runs a file instead.

use devforge_kotlin_backend::{KotlinPlugin, file};

fn main() {
    if std::env::args().nth(1).as_deref() == Some(file::COMMAND) {
        std::process::exit(file::main());
    }
    if let Err(error) = devforge_process_sdk::serve(KotlinPlugin::new()) {
        eprintln!("devforge-kotlin: {error}");
        std::process::exit(1);
    }
}
