//! The XML plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_xml_backend::XmlPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(XmlPlugin::default()) {
        eprintln!("devforge-xml: {error}");
        std::process::exit(1);
    }
}
