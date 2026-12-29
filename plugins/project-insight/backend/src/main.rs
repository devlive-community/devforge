//! The Project Analysis plugin's process.

use devforge_project_insight_backend::InsightPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(InsightPlugin::default()) {
        eprintln!("devforge-project-insight: {error}");
        std::process::exit(1);
    }
}
