//! The ESLint plugin's process.

use devforge_eslint_backend::EslintPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(EslintPlugin::new()) {
        eprintln!("devforge-eslint: {error}");
        std::process::exit(1);
    }
}
