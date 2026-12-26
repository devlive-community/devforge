//! The Protocol Buffers plugin's process. The IDE starts it when a file the plugin reads is first opened.

use devforge_protobuf_backend::ProtobufPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(ProtobufPlugin::default()) {
        eprintln!("devforge-protobuf: {error}");
        std::process::exit(1);
    }
}
