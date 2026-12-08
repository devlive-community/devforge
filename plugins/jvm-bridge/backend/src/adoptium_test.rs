use serde_json::json;

use super::{Machine, latest_url, parse_latest};

fn mac() -> Machine {
    Machine {
        os: "mac",
        arch: "aarch64",
    }
}

fn answer(checksum: &str, name: &str) -> String {
    json!([{
        "binary": {
            "architecture": "aarch64",
            "image_type": "jre",
            "package": {
                "checksum": checksum,
                "link": "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jre_aarch64_mac_hotspot_21.0.13.1_2.tar.gz",
                "name": name,
                "size": 47_946_379,
            },
        },
        "release_name": "jdk-21.0.13.1+2",
        "vendor": "eclipse",
        "version": { "major": 21, "openjdk_version": "21.0.13.1+2-LTS" },
    }])
    .to_string()
}

#[test]
fn the_latest_jre_for_this_machine_is_asked_for() {
    assert_eq!(
        latest_url(21, &mac()),
        "https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=aarch64&image_type=jre&os=mac&vendor=eclipse"
    );
    let current = Machine::current();
    assert!(["mac", "linux", "alpine-linux", "windows"].contains(&current.os));
}

#[test]
fn the_answer_gives_the_download_and_its_checksum() {
    let release = parse_latest(
        &answer(
            &"AB".repeat(32),
            "OpenJDK21U-jre_aarch64_mac_hotspot_21.0.13.1_2.tar.gz",
        ),
        &mac(),
    )
    .expect("release");
    assert_eq!(release.name, "jdk-21.0.13.1+2");
    assert_eq!(release.version, "21.0.13.1+2");
    assert_eq!(
        release.filename,
        "OpenJDK21U-jre_aarch64_mac_hotspot_21.0.13.1_2.tar.gz"
    );
    assert_eq!(release.sha256, "ab".repeat(32));
    assert_eq!(release.size, Some(47_946_379));
}

#[test]
fn nothing_for_this_machine_or_a_bad_answer_is_an_error() {
    let none = parse_latest("[]", &mac()).expect_err("none");
    assert_eq!(none.code(), "bridge.runtime-unavailable");
    assert_eq!(
        parse_latest("{}", &mac()).expect_err("invalid").code(),
        "bridge.catalog-invalid"
    );
    let short = parse_latest(&answer("abc", "x.tar.gz"), &mac()).expect_err("checksum");
    assert_eq!(short.code(), "bridge.catalog-invalid");
    let escaping =
        parse_latest(&answer(&"ab".repeat(32), "../x.tar.gz"), &mac()).expect_err("name");
    assert_eq!(escaping.code(), "bridge.catalog-invalid");
}
