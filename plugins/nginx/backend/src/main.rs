//! The Nginx plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_nginx_backend::NginxPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(NginxPlugin) {
        eprintln!("devforge-nginx: {error}");
        std::process::exit(1);
    }
}
