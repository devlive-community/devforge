use std::fs;

use super::{
    gradle_level, gradle_toolchain, java_version, major, mise, pom_level, read, sdkmanrc,
    tool_versions,
};

#[test]
fn major_versions_old_and_new() {
    assert_eq!(major("21"), Some(21));
    assert_eq!(major("21.0.2+13"), Some(21));
    assert_eq!(major("1.8"), Some(8));
    assert_eq!(major("1.8.0_392"), Some(8));
    assert_eq!(major("'17'"), Some(17));
    assert_eq!(major("1"), None);
    assert_eq!(major("latest"), None);
    assert_eq!(major("1.9"), None);
}

#[test]
fn version_files() {
    let sdkman = sdkmanrc("# pinned\njava=21.0.2-tem\nmaven=3.9.6\n").expect("sdkman");
    assert_eq!(
        (sdkman.major, sdkman.vendor.as_deref()),
        (21, Some("temurin"))
    );
    assert_eq!(sdkman.detail, "java=21.0.2-tem");
    assert_eq!(sdkmanrc("java=17.0.9.fx-zulu").expect("fx").major, 17);
    assert!(sdkmanrc("maven=3.9.6").is_none());

    let plain = java_version("1.8\n").expect("plain");
    assert_eq!((plain.major, plain.vendor), (8, None));
    let named = java_version("temurin-17.0.9").expect("named");
    assert_eq!(
        (named.major, named.vendor.as_deref()),
        (17, Some("temurin"))
    );
    let unknown = java_version("openjdk64-17.0.2").expect("jenv");
    assert_eq!(
        (unknown.major, unknown.vendor),
        (17, None),
        "an unknown vendor is no preference"
    );

    let asdf =
        tool_versions("nodejs 20.1.0\njava temurin-21.0.2+13.0.LTS corretto-17\n").expect("asdf");
    assert_eq!((asdf.major, asdf.vendor.as_deref()), (21, Some("temurin")));
    assert_eq!(asdf.detail, "java temurin-21.0.2+13.0.LTS corretto-17");

    let tools = mise("[env]\njava = \"no\"\n[tools]\nnode = \"20\"\njava = \"corretto-21\"\n")
        .expect("mise");
    assert_eq!(
        (tools.major, tools.vendor.as_deref()),
        (21, Some("corretto"))
    );
    assert_eq!(
        mise("[tools]\njava = [\"17\", \"21\"]\n")
            .expect("list")
            .major,
        17
    );
    assert!(mise("[env]\njava = \"21\"\n").is_none());
}

#[test]
fn maven_levels() {
    let pom = r#"<project>
  <properties>
    <java.version>17</java.version>
    <!-- <maven.compiler.release>21</maven.compiler.release> -->
    <maven.compiler.source>${java.version}</maven.compiler.source>
  </properties>
  <build><plugins>
    <plugin>
      <artifactId>maven-compiler-plugin</artifactId>
      <configuration><source>1.8</source></configuration>
    </plugin>
    <plugin>
      <artifactId>maven-enforcer-plugin</artifactId>
      <configuration><rules><requireJavaVersion><version>[11,)</version></requireJavaVersion></rules></configuration>
    </plugin>
  </plugins></build>
</project>"#;
    // The highest level counts; a property it refers to is resolved, comments are not read.
    assert_eq!(
        pom_level(pom),
        Some((
            17,
            "<maven.compiler.source>17</maven.compiler.source>".into()
        ))
    );
    assert_eq!(
        pom_level(
            "<project><properties><maven.compiler.release>21</maven.compiler.release></properties></project>"
        ),
        Some((
            21,
            "<maven.compiler.release>21</maven.compiler.release>".into()
        ))
    );
    assert_eq!(pom_level("<project/>"), None);
}

#[test]
fn gradle_toolchains_and_levels() {
    let kts = "java {\n    toolchain {\n        languageVersion.set(JavaLanguageVersion.of(21))\n    }\n}\n";
    assert_eq!(
        gradle_toolchain(kts),
        Some((21, "JavaLanguageVersion.of(21)".into()))
    );
    assert_eq!(
        gradle_toolchain("kotlin { jvmToolchain(17) }").map(|(m, _)| m),
        Some(17)
    );
    let groovy = "sourceCompatibility = JavaVersion.VERSION_1_8\ntargetCompatibility = '11'\n";
    assert_eq!(
        gradle_level(groovy),
        Some((11, "targetCompatibility = '11'".into()))
    );
    assert_eq!(
        gradle_level("    sourceCompatibility = JavaVersion.VERSION_17").map(|(m, _)| m),
        Some(17)
    );
}

#[test]
fn a_project_s_requirements_strongest_first() {
    let root = tempfile::tempdir().expect("temp");
    fs::write(root.path().join(".java-version"), "21\n").expect("file");
    fs::write(
        root.path().join("pom.xml"),
        "<project><properties><java.version>17</java.version></properties></project>",
    )
    .expect("pom");
    let found = read(root.path());
    let summary: Vec<(&str, &str, &str)> = found
        .iter()
        .map(|r| {
            (
                r.source.file.as_str(),
                r.version.as_str(),
                r.recommended.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [(".java-version", "21", "21"), ("pom.xml", ">=17", "17")]
    );
    assert!(read(&root.path().join("missing")).is_empty());
}
