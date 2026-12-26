use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn project(name: &str) -> ProjectInfo {
    ProjectInfo {
        path: format!("/{name}"),
        name: name.into(),
    }
}

fn pages() -> Pages {
    let pages = Pages::default();
    pages.opened("project-1", project("web"));
    pages
        .add("project-1", "project-2", project("server"))
        .expect("add");
    pages
        .add("project-2", "project-3", project("docs"))
        .expect("beside an added one");
    pages.opened("project-10", project("other"));
    pages.opened("project-9", project("more"));
    pages
}

fn labels(group: &Group) -> Vec<&str> {
    group.pages.iter().map(|page| page.label.as_str()).collect()
}

#[test]
fn projects_added_beside_any_page_share_its_window() {
    let pages = pages();
    let group = pages.group_of("project-2").expect("group");
    assert_eq!(labels(&group), ["project-1", "project-2", "project-3"]);
    assert_eq!(group.active, "project-3");
    assert_eq!(pages.window_of("project-3").as_deref(), Some("project-1"));
    let mains: Vec<bool> = group.pages.iter().map(|page| page.main).collect();
    assert_eq!(mains, [true, false, false]);
    assert!(pages.add("welcome", "project-4", project("x")).is_err());
}

#[test]
fn removing_the_page_shown_shows_the_one_before() {
    let pages = pages();
    let heard = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&heard);
    pages.on_change(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    assert!(pages.select("project-2"));
    assert!(pages.select("project-2"), "already shown: nobody is told");
    assert_eq!(heard.load(Ordering::SeqCst), 1);
    assert!(pages.remove("project-2"));
    let group = pages.group_of("project-1").expect("group");
    assert_eq!(
        (labels(&group), group.active.as_str()),
        (vec!["project-1", "project-3"], "project-1")
    );
    assert!(!pages.remove("project-1"), "the main one is the window's");
    assert!(!pages.select("project-2"));
}

#[test]
fn a_closed_window_takes_its_projects_along() {
    let pages = pages();
    assert_eq!(
        pages.paths(),
        [
            vec!["/web", "/server", "/docs"],
            vec!["/more"],
            vec!["/other"]
        ]
    );
    assert_eq!(pages.closed("project-1"), ["project-2", "project-3"]);
    assert_eq!(pages.window_of("project-3"), None);
}
