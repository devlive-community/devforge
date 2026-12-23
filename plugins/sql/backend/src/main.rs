//! The SQL plugin's process. The IDE starts it when a script is first opened.

use devforge_sql_backend::SqlPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(SqlPlugin::default()) {
        eprintln!("devforge-sql: {error}");
        std::process::exit(1);
    }
}
