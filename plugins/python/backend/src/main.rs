//! The Python plugin's process. The IDE starts it when a file of its is first opened or a
//! program is run.

use devforge_python_backend::PythonPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(PythonPlugin::new()) {
        eprintln!("devforge-python: {error}");
        std::process::exit(1);
    }
}
