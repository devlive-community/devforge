//! The Maven plugin's process. The IDE starts it when another plugin first asks it something,
//! such as the toolchains plugin looking for Maven distributions.

use devforge_maven_backend::MavenPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve_serial(MavenPlugin::new()) {
        eprintln!("devforge-maven: {error}");
        std::process::exit(1);
    }
}
