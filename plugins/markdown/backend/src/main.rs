//! The Markdown plugin's process. The IDE starts it when a Markdown file is first opened.

use devforge_markdown_backend::MarkdownPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(MarkdownPlugin) {
        eprintln!("devforge-markdown: {error}");
        std::process::exit(1);
    }
}
