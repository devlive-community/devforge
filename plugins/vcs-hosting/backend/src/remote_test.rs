use super::*;

fn at(host: &str, path: &str) -> Option<Address> {
    Some(Address {
        host: host.into(),
        path: path.into(),
    })
}

#[test]
fn remotes_are_read_in_every_usual_form() {
    assert_eq!(
        address("https://github.com/devlive/devforge.git"),
        at("github.com", "devlive/devforge")
    );
    assert_eq!(
        address("https://user:t@github.com/devlive/devforge"),
        at("github.com", "devlive/devforge")
    );
    assert_eq!(
        address("git@gitee.com:devlive/devforge.git"),
        at("gitee.com", "devlive/devforge")
    );
    assert_eq!(
        address("ssh://git@gitlab.example.com:2222/group/sub/app.git/"),
        at("gitlab.example.com", "group/sub/app")
    );
    assert_eq!(
        address("  https://GitHub.com/a/b/ "),
        at("github.com", "a/b")
    );
}

#[test]
fn local_and_short_remotes_are_not_hosted() {
    for url in [
        "/srv/git/app.git",
        "../app",
        "C:\\repos\\app",
        "file:///srv/app.git",
        "https://github.com/a",
        "git@github.com:a",
        "https://github.com/a/../b",
        "localhost:a/b",
    ] {
        assert_eq!(address(url), None, "{url}");
    }
}

#[test]
fn services_go_by_host() {
    assert_eq!(service_of("github.com", None), Some(Service::GitHub));
    assert_eq!(service_of("gitee.com", None), Some(Service::Gitee));
    assert_eq!(service_of("gitlab.com", None), Some(Service::GitLab));
    assert_eq!(
        service_of("git.corp.com", Some("https://git.corp.com/")),
        Some(Service::GitLab)
    );
    assert_eq!(service_of("git.corp.com", Some("https://gitlab.com")), None);
    assert_eq!(service_of("bitbucket.org", None), None);
}

#[test]
fn values_are_percent_encoded() {
    assert_eq!(encode("group/sub app"), "group%2Fsub%20app");
    assert_eq!(encode("a-b_c.d~"), "a-b_c.d~");
    assert_eq!(encode("中"), "%E4%B8%AD");
}
