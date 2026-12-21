use crate::{Access, Capabilities, FsGrant, FsScope, HostGrant, Permissions, ProcessGrant};

#[test]
fn parses_fs_grants() {
    assert_eq!(
        FsGrant::parse("project:rw"),
        Some(FsGrant {
            scope: FsScope::Project,
            access: Access::ReadWrite
        })
    );
    assert_eq!(
        FsGrant::parse("user:~/.m2:r"),
        Some(FsGrant {
            scope: FsScope::User("~/.m2".into()),
            access: Access::Read
        })
    );
    assert!(FsGrant::parse("user:~:r").is_some());
    for bad in [
        "project",
        "project:x",
        "home:r",
        "user:/etc:r",
        "user:~/../etc:r",
        "user:~/a//b:r",
        "user:~root:r",
    ] {
        assert_eq!(FsGrant::parse(bad), None, "{bad}");
    }
    assert!(Access::ReadWrite.allows(Access::Read));
    assert!(!Access::Read.allows(Access::ReadWrite));
}

#[test]
fn parses_process_grants() {
    let maven = ProcessGrant::parse("@toolchain:maven").expect("toolchain");
    assert_eq!(maven, ProcessGrant::Toolchain("maven".into()));
    assert_eq!(maven.reference(), "@toolchain:maven");
    assert_eq!(
        ProcessGrant::parse("@plugin:bin/tool"),
        Some(ProcessGrant::Plugin("bin/tool".into()))
    );
    assert_eq!(ProcessGrant::parse("@shell"), Some(ProcessGrant::Shell));
    assert_eq!(ProcessGrant::Shell.reference(), "@shell");
    assert_eq!(ProcessGrant::parse("@shell:zsh"), None);
    for bad in ["mvn", "@toolchain:", "@plugin:../x"] {
        assert_eq!(ProcessGrant::parse(bad), None, "{bad}");
    }
}

#[test]
fn matches_hosts() {
    let exact = HostGrant::parse("Repo.Maven.Apache.org").expect("exact");
    assert!(exact.matches("repo.maven.apache.org"));
    assert!(!exact.matches("evil.repo.maven.apache.org"));

    let wildcard = HostGrant::parse("*.aliyun.com").expect("wildcard");
    assert!(wildcard.matches("maven.aliyun.com"));
    assert!(wildcard.matches("a.b.aliyun.com"));
    assert!(!wildcard.matches("aliyun.com"));
    assert!(!wildcard.matches("evilaliyun.com"));

    let setting = HostGrant::parse("@settings:maven.mirrors").expect("setting");
    assert_eq!(setting, HostGrant::Setting("maven.mirrors".into()));
    assert!(!setting.matches("maven.mirrors"));

    let any = HostGrant::parse("*").expect("any");
    assert!(any.matches("localhost") && any.matches("example.com"));

    for bad in [
        "localhost",
        "*.",
        "**",
        "a b.com",
        "@settings:",
        "http://x.com",
    ] {
        assert_eq!(HostGrant::parse(bad), None, "{bad}");
    }
}

#[test]
fn builds_capabilities_and_drops_invalid_entries() {
    let permissions = Permissions {
        fs: vec!["project:r".into(), "nope".into()],
        process: vec!["@toolchain:jdk".into()],
        network: vec!["*.example.com".into()],
        workspace: vec!["model:write".into(), "everything".into()],
        ui: vec!["notifications".into()],
        secrets: vec!["own".into()],
        accounts: Vec::new(),
        ai: Vec::new(),
    };
    let caps = Capabilities::from_permissions(&permissions);
    assert_eq!(caps.fs.len(), 1);
    assert_eq!(caps.process.len(), 1);
    assert_eq!(caps.network.len(), 1);
    assert!(caps.can_read_model());
    assert!(caps.has_workspace("model:write"));
    assert!(!caps.has_workspace("everything"));
    assert!(caps.has_ui("notifications"));
    assert!(caps.secrets);

    let none = Capabilities::none();
    assert!(!none.can_read_model() && !none.secrets && none.fs.is_empty());
}
