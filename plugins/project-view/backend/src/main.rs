//! The project view plugin's process. The IDE starts it when the view first asks for files
//! and stops it when the plugin is turned off.

use devforge_project_view_backend::ProjectViewPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(ProjectViewPlugin::new()) {
        eprintln!("devforge-project-view: {error}");
        std::process::exit(1);
    }
}
