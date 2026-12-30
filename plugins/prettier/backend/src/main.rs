//! The Prettier plugin's process.

use devforge_prettier_backend::PrettierPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(PrettierPlugin::new()) {
        eprintln!("devforge-prettier: {error}");
        std::process::exit(1);
    }
}
