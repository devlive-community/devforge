use super::*;

fn release(version: &str, lts: bool) -> Release {
    Release {
        version: version.into(),
        url: format!("https://example.org/x-{version}.tar.gz"),
        sum: Sum::In("https://example.org/sums".into()),
        size: Some(7),
        lts,
    }
}

fn releases() -> Releases {
    Releases::new(("maker", "Maker"), 2, |_| Ok(Vec::new()))
}

#[test]
fn releases_come_newest_first_without_outdated_previews() {
    let all = ["1.9.2", "1.10.0-rc1", "1.10.0", "1.11.0-rc1", "1.11.0-rc2"];
    let all = ordered(all.map(|version| release(version, false)).to_vec());
    let versions: Vec<_> = all.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, ["1.11.0-rc2", "1.11.0-rc1", "1.10.0", "1.9.2"]);
}

#[test]
fn lines_and_packages_are_offered() {
    let all = [
        release("1.11.0-rc1", false),
        release("1.10.1", true),
        release("1.10.0", false),
        release("1.1.0", false),
    ];
    let options = releases().options(&all);
    assert_eq!(options["versions"][0]["major"], "1.11");
    assert_eq!(options["versions"][0]["earlyAccess"], true);
    assert_eq!(options["versions"][1]["support"], "lts");
    let ids = |query: Value| -> Vec<String> {
        let packages = releases().packages(&all, &query);
        let packages = packages["packages"].as_array().cloned().unwrap_or_default();
        packages
            .iter()
            .map(|p| p["id"].as_str().unwrap_or_default().into())
            .collect()
    };
    assert_eq!(ids(json!({ "version": "1.10" })), ["1.10.1", "1.10.0"]);
    assert_eq!(ids(json!({ "version": "1.1" })), ["1.1.0"]);
    assert_eq!(ids(json!({ "vendors": ["other"] })), [""; 0]);
    assert_eq!(
        ids(Value::Null),
        ["1.10.1", "1.10.0", "1.1.0", "1.11.0-rc1"]
    );
}

#[test]
fn a_release_is_checked_against_its_line_in_the_list() {
    let all = [release("1.10.1", false)];
    let list = "aa  x-1.10.0.tar.gz\nbb *x-1.10.1.tar.gz\n";
    let found = resolve(&all, &json!({ "id": "1.10.1" }), |_| Ok(list.into())).expect("found");
    assert_eq!(found["checksum"], "bb");
    assert_eq!(found["filename"], "x-1.10.1.tar.gz");
    let missing = resolve(&all, &json!({ "id": "1.10.1" }), |_| Ok(String::new()));
    assert_eq!(
        missing.expect_err("sum").code(),
        "toolchain.checksum-missing"
    );
    let unknown = resolve(&all, &json!({ "id": "2" }), |_| Ok(String::new()));
    assert_eq!(unknown.expect_err("id").code(), "toolchain.package-unknown");
}
