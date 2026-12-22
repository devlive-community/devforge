//! The Google Java Format plugin's process. The IDE starts it when a Java file is formatted.

use devforge_java_format_google_backend::GoogleFormatPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(GoogleFormatPlugin) {
        eprintln!("devforge-java-format-google: {error}");
        std::process::exit(1);
    }
}
