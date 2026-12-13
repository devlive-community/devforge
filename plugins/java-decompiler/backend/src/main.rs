//! The Java decompiler plugin's process. The IDE starts it when a decompiled file is first read.

use devforge_java_decompiler_backend::DecompilerPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(DecompilerPlugin::default()) {
        eprintln!("devforge-java-decompiler: {error}");
        std::process::exit(1);
    }
}
