use std::path::{MAIN_SEPARATOR, Path};
use std::sync::Arc;

use devforge_store::Store;

use super::{LIMIT, RecentProjects, display_path, project_name};

fn recent() -> RecentProjects {
    RecentProjects::new(Arc::new(Store::in_memory().expect("store")), None).expect("recent")
}

fn paths(recent: &RecentProjects) -> Vec<String> {
    recent
        .list()
        .expect("list")
        .into_iter()
        .map(|p| p.path)
        .collect()
}

#[test]
fn lists_pinned_projects_first_then_the_latest() {
    let recent = recent();
    recent.opened_at(Path::new("/w/a"), 1).expect("a");
    recent.opened_at(Path::new("/w/b"), 2).expect("b");
    recent.opened_at(Path::new("/w/c"), 3).expect("c");
    assert_eq!(paths(&recent), ["/w/c", "/w/b", "/w/a"]);

    recent.set_pinned("/w/a", true).expect("pin");
    assert_eq!(paths(&recent), ["/w/a", "/w/c", "/w/b"]);

    // Opening again moves a project up and keeps its pin.
    recent.opened_at(Path::new("/w/b"), 4).expect("b again");
    assert_eq!(paths(&recent), ["/w/a", "/w/b", "/w/c"]);
    let listed = recent.list().expect("list");
    assert!(listed[0].pinned);
    assert_eq!(listed[1].name, "b");
    assert_eq!(listed[1].opened_at, 4);
    assert!(!listed[1].exists);

    recent.remove("/w/c").expect("remove");
    assert_eq!(paths(&recent), ["/w/a", "/w/b"]);
}

#[test]
fn keeps_at_most_the_limit_but_never_drops_pinned_projects() {
    let recent = recent();
    recent.opened_at(Path::new("/w/pinned"), 0).expect("pinned");
    recent.set_pinned("/w/pinned", true).expect("pin");
    for index in 1..=LIMIT + 5 {
        let at = i64::try_from(index).expect("index");
        recent
            .opened_at(Path::new(&format!("/w/{index}")), at)
            .expect("open");
    }
    let listed = paths(&recent);
    assert_eq!(listed.len(), LIMIT);
    assert_eq!(listed[0], "/w/pinned");
    assert_eq!(listed[1], format!("/w/{}", LIMIT + 5));
    assert!(!listed.contains(&"/w/1".to_string()));
}

#[test]
fn reports_whether_the_directory_still_exists() {
    let temp = tempfile::tempdir().expect("temp");
    let recent = recent();
    recent.opened(temp.path()).expect("open");
    assert!(recent.list().expect("list")[0].exists);
}

#[test]
fn shortens_the_home_directory() {
    let home = Path::new("/home/me");
    assert_eq!(
        display_path(Path::new("/home/me/code/app"), Some(home)),
        format!("~{MAIN_SEPARATOR}code/app")
    );
    assert_eq!(display_path(home, Some(home)), "~");
    assert_eq!(display_path(Path::new("/srv/app"), Some(home)), "/srv/app");
    assert_eq!(
        display_path(Path::new("/home/meet"), Some(home)),
        "/home/meet"
    );
    assert_eq!(project_name(Path::new("/w/demo")), "demo");
}

#[test]
fn searches_names_and_paths_ignoring_case() {
    let recent = recent();
    recent.opened_at(Path::new("/w/Shop"), 1).expect("shop");
    recent.opened_at(Path::new("/code/blog"), 2).expect("blog");
    let names = |query: &str| -> Vec<String> {
        recent
            .search(query)
            .expect("search")
            .into_iter()
            .map(|p| p.name)
            .collect()
    };
    assert_eq!(names(""), ["blog", "Shop"]);
    assert_eq!(names("  sho "), ["Shop"]);
    assert_eq!(names("CODE"), ["blog"]);
    assert!(names("nothing").is_empty());
}
