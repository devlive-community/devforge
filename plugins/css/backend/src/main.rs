//! The CSS plugin's process. The IDE starts it when a style sheet is first asked about.

use devforge_css_backend::CssPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(CssPlugin) {
        eprintln!("devforge-css: {error}");
        std::process::exit(1);
    }
}
