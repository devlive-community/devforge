//! The application's pages in a browser, against the real core and plugins without windows:
//!
//! `cargo run -p devforge-desktop --features headless --example page_host -- <page folder>
//! <home> <project> <plugin packages>...`
//!
//! With `CLICK_SERVER`, the path of a `devforge-server`, the core runs in that one, as for a
//! project on another computer; the one folder of packages is then its resources.
//!
//! Prints the address once it answers, and ends with its input. Everything is kept under `<home>`.

use std::path::PathBuf;

use devforge_desktop::headless::Headless;
use devforge_desktop::headless::site::Site;
use devforge_desktop::remote::Reach;
use serde_json::json;

fn main() -> devforge_base::Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [page, home, project, packages @ ..] = args.as_slice() else {
        eprintln!("page_host <page folder> <home> <project> <plugin packages>...");
        std::process::exit(2);
    };
    if let Some(server) = std::env::var_os("CLICK_SERVER") {
        let mut args = vec!["--home".into(), home.display().to_string()];
        for folder in packages {
            args.extend(["--resources".into(), folder.display().to_string()]);
        }
        let reach = Reach {
            title: "far".into(),
            program: server.to_string_lossy().into_owned(),
            args,
        };
        let site = Site::far(reach, page, project)?;
        println!("{}", site.url());
        site.serve_while_asked();
        return Ok(());
    }
    let mut settings = json!({ "appearance.language": "en" });
    // Those a test adds, as a JSON object.
    if let Some(Ok(more)) = std::env::var("CLICK_SETTINGS")
        .ok()
        .map(|s| serde_json::from_str(&s))
        && let (Some(all), serde_json::Value::Object(more)) = (settings.as_object_mut(), more)
    {
        all.extend(more);
    }
    let (host, problems) = Headless::start(home, packages, &settings)?;
    host.save_files_in(home);
    for problem in problems {
        eprintln!("not loaded: {problem}");
    }
    let site = Site::new(host, page, project, None)?;
    println!("{}", site.url());
    site.serve_while_asked();
    Ok(())
}
