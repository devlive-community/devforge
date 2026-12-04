use super::{Error, ParamValue, is_valid_code};

#[test]
fn validates_code_syntax() {
    assert!(is_valid_code("cancelled"));
    assert!(is_valid_code("plugin.resolve.conflict"));
    assert!(is_valid_code("vfs.not-found"));
    assert!(is_valid_code("index.v2.corrupt"));
    assert!(!is_valid_code(""));
    assert!(!is_valid_code("Plugin.failed"));
    assert!(!is_valid_code("plugin..failed"));
    assert!(!is_valid_code("plugin.failed."));
    assert!(!is_valid_code("plugin.-failed"));
    assert!(!is_valid_code("plugin failed"));
    assert!(!is_valid_code("plugin_failed"));
}

#[test]
fn carries_parameters_and_cause() {
    let cause = Error::new("io.permission-denied").with("path", "/tmp/a");
    let error = Error::new("vfs.save-failed")
        .with("path", "a.txt")
        .with("attempts", 3_u32)
        .caused_by(cause.clone());

    assert_eq!(error.code(), "vfs.save-failed");
    assert_eq!(error.param("attempts"), Some(&ParamValue::Int(3)));
    assert_eq!(error.cause(), Some(&cause));
    assert_eq!(
        error.to_string(),
        r#"vfs.save-failed {attempts=3, path="a.txt"}: io.permission-denied {path="/tmp/a"}"#
    );
}

#[test]
fn rejects_invalid_dynamic_codes() {
    assert!(Error::dynamic("plugin.custom.failure").is_some());
    assert!(Error::dynamic("Not A Code").is_none());
}

#[test]
fn recognises_cancellation() {
    assert!(Error::cancelled().is_cancelled());
    assert!(!Error::new("vfs.not-found").is_cancelled());
}

#[test]
fn serializes_for_the_frontend() {
    let error = Error::new("plugin.resolve.conflict")
        .with("plugin", "org.devlive.devforge.maven")
        .with("versions", vec!["1.0.0", "2.0.0"]);
    let json = serde_json::to_string(&error).expect("serialize");
    assert_eq!(
        json,
        r#"{"code":"plugin.resolve.conflict","params":{"plugin":"org.devlive.devforge.maven","versions":["1.0.0","2.0.0"]}}"#
    );
    let back: Error = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, error);
}

#[test]
#[should_panic(expected = "invalid error code")]
fn invalid_static_code_panics_in_debug_builds() {
    let _ = Error::new("Bad Code");
}
