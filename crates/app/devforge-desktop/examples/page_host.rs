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

use devforge_base::Error;
use devforge_desktop::headless::site::Site;
use devforge_desktop::headless::{Headless, Official, Service};
use devforge_desktop::remote::Reach;
use serde_json::json;

fn main() -> devforge_base::Result<()> {
    #[cfg(unix)]
    if let Some(code) = devforge_desktop::ai_bridge::main() {
        std::process::exit(code.into());
    }
    #[cfg(windows)]
    if let Some(code) = devforge_desktop::ai_confined::main() {
        std::process::exit(code);
    }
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
    // `{url, root, service, license}`: the official marketplace, `root` being a file.
    if let Some(Ok(market)) = std::env::var("CLICK_MARKET")
        .ok()
        .map(|s| serde_json::from_str::<serde_json::Value>(&s))
    {
        let text = |name: &str| market[name].as_str().map(ToString::to_string);
        let root = std::fs::read(text("root").unwrap_or_default())
            .map_err(|e| Error::new("headless.market").with("reason", e.to_string()))?;
        let official = Official {
            url: text("url").unwrap_or_default(),
            root,
            service: text("service").map(|base| Service::new(&base)),
        };
        host.use_marketplace(official, text("license"));
    }
    let mut site = Site::new(host, page, project, None)?;
    if std::env::var_os("CLICK_WELCOME").is_some() {
        site = site.welcome();
    }
    println!("{}", site.url());
    site.serve_while_asked();
    Ok(())
}
