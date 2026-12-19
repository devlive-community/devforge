//! The VCS Hosting plugin's process. The IDE starts it when its window first asks.

use devforge_vcs_hosting_backend::HostingPlugin;

fn main() {
    // Run by git to answer for an account (see the SDK's askpass).
    devforge_process_sdk::askpass::answer_if_asked();
    if let Err(error) = devforge_process_sdk::serve(HostingPlugin::default()) {
        eprintln!("devforge-vcs-hosting: {error}");
        std::process::exit(1);
    }
}
