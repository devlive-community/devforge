//! The Dockerfile plugin's process. The IDE starts it when a file the plugin reads is first
//! opened.

use devforge_dockerfile_backend::DockerfilePlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(DockerfilePlugin) {
        eprintln!("devforge-dockerfile: {error}");
        std::process::exit(1);
    }
}
