//! The core for a window on another computer (see `remote`).

fn main() -> std::process::ExitCode {
    devforge_desktop::remote::server::main()
}
