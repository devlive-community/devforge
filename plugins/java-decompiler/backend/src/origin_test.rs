use std::path::PathBuf;

use super::{Origin, family, top_level};

#[test]
fn a_decompiled_path_names_the_class_file_it_stands_for() {
    assert_eq!(
        Origin::parse("decompiled:///jar/libs/a.jar!/org/A.java").expect("jar"),
        Origin::Jar {
            archive: PathBuf::from("/libs/a.jar"),
            entry: "org/A.class".into()
        }
    );
    assert_eq!(
        Origin::parse("decompiled:///jar/jdk/jmods/java.base.jmod!/classes/java/lang/Object.java")
            .expect("jmod"),
        Origin::Jmod {
            archive: PathBuf::from("/jdk/jmods/java.base.jmod"),
            entry: "classes/java/lang/Object.class".into()
        }
    );
    assert_eq!(
        Origin::parse("decompiled:///jrt/jdk/lib/modules!/java.base/java/lang/String.java")
            .expect("image"),
        Origin::Image {
            image: PathBuf::from("/jdk/lib/modules"),
            entry: "/java.base/java/lang/String.class".into()
        }
    );
    assert_eq!(
        Origin::parse("decompiled:///file/C:/out/A.java").expect("windows"),
        Origin::File(PathBuf::from("C:/out/A.class"))
    );
    assert_eq!(
        Origin::parse("decompiled:///file/p/out/A.class").expect("as named"),
        Origin::File(PathBuf::from("/p/out/A.class"))
    );
    let code = |path: &str| Origin::parse(path).expect_err(path).code().to_string();
    assert_eq!(code("jar:///a.jar!/A.class"), "decompiler.path-invalid");
    assert_eq!(
        code("decompiled:///jar/a.jar!/A.txt"),
        "decompiler.path-invalid"
    );
    assert_eq!(
        code("decompiled:///jar/a.zip!/b.jar!/C.java"),
        "decompiler.nested-archive"
    );
    assert_eq!(
        code("decompiled:///git/a/A.java"),
        "decompiler.scheme-unsupported"
    );
}

#[test]
fn a_nested_class_stands_for_its_top_level_class_with_all_its_nested_ones() {
    let names = [
        "org/A.class",
        "org/A$B.class",
        "org/A$B$1.class",
        "org/AB.class",
        "org/Other$A.class",
    ];
    let exists = |name: &str| names.contains(&name);
    assert_eq!(top_level("org/A$B$1.class", exists), "org/A.class");
    assert_eq!(top_level("org/A.class", exists), "org/A.class");
    assert_eq!(
        top_level("org/Gone$X.class", exists),
        "org/Gone$X.class",
        "without its top-level class, a nested one stands alone"
    );
    assert_eq!(
        family("org/A.class", names),
        ["org/A.class", "org/A$B$1.class", "org/A$B.class"]
    );
}
