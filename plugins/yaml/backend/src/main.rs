//! The YAML plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_yaml_backend::YamlPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(YamlPlugin::default()) {
        eprintln!("devforge-yaml: {error}");
        std::process::exit(1);
    }
}
