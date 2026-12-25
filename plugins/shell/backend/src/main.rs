//! The Shell plugin's process. The IDE starts it when a file the plugin reads is first opened,
//! or a script is to run.

use devforge_shell_backend::ShellPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(ShellPlugin) {
        eprintln!("devforge-shell: {error}");
        std::process::exit(1);
    }
}
