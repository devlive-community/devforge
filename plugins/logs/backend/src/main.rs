//! The Logs plugin's process.

use devforge_logs_backend::LogsPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(LogsPlugin::default()) {
        eprintln!("devforge-logs: {error}");
        std::process::exit(1);
    }
}
