use super::*;

#[derive(Debug, Default)]
struct Nobody;

impl Here for Nobody {
    fn errand(&self, _errand: Errand) {}
    fn menu(&self) {}
}

#[cfg(unix)]
fn refused(script: &str) -> Error {
    let reach = Reach {
        title: "far".into(),
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
    };
    Link::open(reach, Start::default(), Arc::new(Nobody)).expect_err(script)
}

#[cfg(unix)]
#[test]
fn it_is_told_why_there_is_no_link() {
    let reason = |error: &Error| error.params().get("reason").map(text);
    let denied = refused("echo 'Permission denied (publickey).' >&2; exit 255");
    assert_eq!(denied.code(), "remote.unreachable");
    assert_eq!(
        reason(&denied).as_deref(),
        Some("Permission denied (publickey).")
    );
    let said = refused("echo 'This account is currently not available.'");
    assert_eq!(
        reason(&said).as_deref(),
        Some("This account is currently not available.")
    );
    let old =
        r#"printf '\n#devforge-link#\n\001\000\000\000\036{"link":1,"version":"0.0.1"}  '; cat"#;
    assert_eq!(refused(old).code(), "remote.version");
}

#[test]
fn a_program_that_is_not_there_is_no_link() {
    let reach = Reach {
        title: "far".into(),
        program: "/no/such/program".into(),
        args: Vec::new(),
    };
    let error = Link::open(reach, Start::default(), Arc::new(Nobody)).expect_err("none");
    assert_eq!(error.code(), "remote.unreachable");
}
