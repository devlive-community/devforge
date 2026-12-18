//! The Local History plugin's process. The IDE starts it when a window shows a project, so it
//! hears of every file opened and saved there.

use devforge_local_history_backend::HistoryPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(HistoryPlugin::new()) {
        eprintln!("devforge-local-history: {error}");
        std::process::exit(1);
    }
}
