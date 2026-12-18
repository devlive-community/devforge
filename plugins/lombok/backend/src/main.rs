//! The Lombok plugin's process. The IDE starts it when the Java plugin first asks it for the
//! members of a class.

use devforge_lombok_backend::LombokPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(LombokPlugin) {
        eprintln!("devforge-lombok: {error}");
        std::process::exit(1);
    }
}
