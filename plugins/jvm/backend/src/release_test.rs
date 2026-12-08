use std::collections::BTreeMap;
use std::path::Path;

use super::{features, normalize_version, parse, vendor};

/// `release` keys and values.
type Pairs<'a> = &'a [(&'a str, &'a str)];

fn facts(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn release_files_are_read_as_key_value_pairs() {
    let text = "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.5\"\nOS_ARCH=aarch64\n\nnot a pair\nMODULES=\"java.base java.sql\"\n";
    let read = parse(text);
    assert_eq!(read["IMPLEMENTOR"], "Eclipse Adoptium");
    assert_eq!(read["JAVA_VERSION"], "21.0.5");
    assert_eq!(read["OS_ARCH"], "aarch64");
    assert_eq!(read["MODULES"], "java.base java.sql");
    assert_eq!(read.len(), 4);
}

#[test]
fn jdk_versions_become_plain_versions() {
    let cases = [
        // Runtime versions as vendors write them.
        ("21.0.5+11-LTS", "21.0.5+11"),
        ("21.0.10+8-LTS-217", "21.0.10+8"),
        ("25.0.4+7-LTS-jvmci-b01", "25.0.4+7"),
        ("17.0.14+1-b1367.22", "17.0.14+1"),
        ("21.0.12.1+1-LTS", "21.0.12.1+1"),
        ("22-ea+5-2024", "22-ea+5"),
        ("23-beta+12", "23-beta+12"),
        ("11.0.2", "11.0.2"),
        ("21", "21"),
        // Java 8 and before.
        ("1.8.0_392-b08", "8.0.392+8"),
        ("1.8.0_202", "8.0.202"),
        ("1.8.0", "8.0"),
        ("1.7.0_80-b15", "7.0.80+15"),
    ];
    for (text, expected) in cases {
        assert_eq!(normalize_version(text).as_deref(), Some(expected), "{text}");
    }
    for text in ["", "abc", "1.x", "21.a", "1.8.0_x"] {
        assert_eq!(normalize_version(text), None, "{text}");
    }
}

#[test]
fn vendors_are_named_as_download_catalogs_name_them() {
    let cases: [(Pairs, Option<&str>); 13] = [
        (&[("IMPLEMENTOR", "Eclipse Adoptium")], Some("temurin")),
        (&[("IMPLEMENTOR", "Azul Systems, Inc.")], Some("zulu")),
        (&[("IMPLEMENTOR", "Amazon.com Inc.")], Some("corretto")),
        (&[("IMPLEMENTOR", "BellSoft")], Some("liberica")),
        (&[("IMPLEMENTOR", "Microsoft")], Some("microsoft")),
        (&[("IMPLEMENTOR", "SAP SE")], Some("sapmachine")),
        (
            &[
                ("IMPLEMENTOR", "Vendor"),
                ("IMPLEMENTOR_VERSION", "JBRSDK-17.0.14+1-1367.22-nomod"),
            ],
            Some("jbr"),
        ),
        (&[("IMPLEMENTOR", "Oracle Corporation")], Some("oracle")),
        (
            &[
                ("IMPLEMENTOR", "Oracle Corporation"),
                ("GRAALVM_VERSION", "25.0.4"),
            ],
            Some("oracle-graalvm"),
        ),
        (&[("IMPLEMENTOR", "GraalVM Community")], Some("graalvm-ce")),
        (
            &[
                ("IMPLEMENTOR", "IBM Corporation"),
                ("IMPLEMENTOR_VERSION", "IBM Semeru Runtime"),
            ],
            Some("semeru"),
        ),
        (&[("IMPLEMENTOR", "Debian")], Some("debian")),
        (&[("JAVA_VERSION", "1.8.0_202")], None),
    ];
    for (pairs, expected) in cases {
        assert_eq!(vendor(&facts(pairs)).as_deref(), expected, "{pairs:?}");
    }
}

#[test]
fn features_come_from_modules_and_files() {
    let none = Path::new("/nowhere");
    let read = facts(&[("MODULES", "java.base javafx.base jdk.crac")]);
    assert_eq!(features(&read, none), vec!["javafx", "crac"]);
    let graal = facts(&[("MODULES", "java.base org.graalvm.nativeimage")]);
    assert_eq!(features(&graal, none), vec!["graalvm-native-image"]);
    // A module whose name only starts like one of them is not it.
    let plain = facts(&[("MODULES", "java.base javafx.basement")]);
    assert!(features(&plain, none).is_empty());
}
