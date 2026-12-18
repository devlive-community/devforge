//! The VCS Hosting plugin's process. The IDE starts it when its window first asks.

use devforge_vcs_hosting_backend::HostingPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(HostingPlugin) {
        eprintln!("devforge-vcs-hosting: {error}");
        std::process::exit(1);
    }
}
