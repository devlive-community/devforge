use std::path::Path;

use serde_json::{Value, json};

use super::{file_url, import, local_repository};
use crate::pom::{DiskPoms, repository_path};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, text).expect("write");
}

fn module<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["modules"]
        .as_array()
        .expect("modules")
        .iter()
        .find(|m| m["name"] == name)
        .expect("module")
}

#[test]
fn a_multi_module_project_becomes_modules_with_roots_and_dependencies() {
    let dir = tempfile::tempdir().expect("temp");
    let repo = dir.path().join("repo");
    write(
        &repository_path(&repo, "org.lib", "lib", "2.0", "", "jar"),
        "",
    );
    write(
        &repository_path(&repo, "org.lib", "lib", "2.0", "sources", "jar"),
        "",
    );
    let root = dir.path().join("shop");
    write(
        &root.join("pom.xml"),
        r"<project><groupId>com.acme</groupId><artifactId>shop</artifactId><version>1.0</version>
          <packaging>pom</packaging><modules><module>core</module><module>web</module><module>gone</module></modules>
          <properties><maven.compiler.release>21</maven.compiler.release></properties></project>",
    );
    write(
        &root.join("core/pom.xml"),
        r"<project><parent><groupId>com.acme</groupId><artifactId>shop</artifactId><version>1.0</version></parent>
          <artifactId>core</artifactId>
          <dependencies>
            <dependency><groupId>org.lib</groupId><artifactId>lib</artifactId><version>2.0</version></dependency>
            <dependency><groupId>org.x</groupId><artifactId>unset</artifactId></dependency>
            <dependency><groupId>org.x</groupId><artifactId>bom</artifactId><version>1</version><type>pom</type></dependency>
          </dependencies></project>",
    );
    write(
        &root.join("web/pom.xml"),
        r"<project><parent><groupId>com.acme</groupId><artifactId>shop</artifactId><version>1.0</version></parent>
          <artifactId>web</artifactId><packaging>war</packaging>
          <build><directory>build-out</directory></build>
          <dependencies>
            <dependency><groupId>com.acme</groupId><artifactId>core</artifactId><version>${project.version}</version></dependency>
            <dependency><groupId>com.acme</groupId><artifactId>core</artifactId><version>1.0</version><type>test-jar</type><scope>test</scope></dependency>
            <dependency><groupId>org.lib</groupId><artifactId>lib</artifactId><version>2.0</version><scope>provided</scope></dependency>
          </dependencies></project>",
    );
    std::fs::create_dir_all(root.join("core/src/main/java")).expect("dir");
    std::fs::create_dir_all(root.join("core/src/test/java")).expect("dir");
    std::fs::create_dir_all(root.join("core/src/main/resources")).expect("dir");

    let mut poms = DiskPoms::new(Some(repo.clone()));
    let answer = import(&root, &mut poms, Some(&repo)).expect("import");
    let names: Vec<_> = answer["modules"]
        .as_array()
        .expect("modules")
        .iter()
        .map(|m| m["name"].as_str().expect("name").to_string())
        .collect();
    assert_eq!(names, ["shop", "core", "web"]);

    let shop = module(&answer, "shop");
    assert_eq!(shop["kind"], "maven-aggregator");
    let core = module(&answer, "core");
    assert_eq!(core["kind"], "java");
    assert_eq!(core["properties"]["java"]["languageLevel"], "21");
    assert_eq!(
        core["properties"]["java"]["output"],
        json!(file_url(&root.join("core/target/classes")))
    );
    assert_eq!(
        core["properties"]["java"]["testOutput"],
        json!(file_url(&root.join("core/target/test-classes")))
    );
    assert!(module(&answer, "shop")["properties"]["java"]["output"].is_null());
    assert_eq!(core["properties"]["maven"]["version"], "1.0");
    let content = &core["contentRoots"][0];
    assert_eq!(content["path"], file_url(&root.join("core")));
    assert_eq!(
        content["excluded"],
        json!([file_url(&root.join("core/target"))])
    );
    let kinds: Vec<_> = content["sourceRoots"]
        .as_array()
        .expect("roots")
        .iter()
        .map(|r| r["kind"].as_str().expect("kind"))
        .collect();
    assert_eq!(kinds, ["main", "test", "resources"]);
    let targets: Vec<_> = core["dependencies"]
        .as_array()
        .expect("dependencies")
        .iter()
        .map(|d| {
            format!(
                "{}/{}",
                d["target"]["name"].as_str().unwrap_or("sdk"),
                d["scope"].as_str().expect("scope")
            )
        })
        .collect();
    assert_eq!(
        targets,
        [
            "sdk/compile",
            "maven:org.lib:lib:2.0/compile",
            "maven:org.x:unset/compile"
        ]
    );

    let web = module(&answer, "web");
    assert_eq!(
        web["contentRoots"][0]["excluded"],
        json!([file_url(&root.join("web/build-out"))])
    );
    let targets: Vec<_> = web["dependencies"]
        .as_array()
        .expect("dependencies")
        .iter()
        .map(|d| {
            format!(
                "{}/{}",
                d["target"]["name"].as_str().unwrap_or("sdk"),
                d["scope"].as_str().expect("scope")
            )
        })
        .collect();
    // The module the web module uses, once, and the library it only compiles against.
    assert_eq!(
        targets,
        [
            "sdk/compile",
            "core/compile",
            "maven:org.lib:lib:2.0/provided"
        ]
    );

    let libraries = answer["libraries"].as_array().expect("libraries");
    assert_eq!(libraries.len(), 2);
    let lib = libraries
        .iter()
        .find(|l| l["name"] == "maven:org.lib:lib:2.0")
        .expect("lib");
    assert_eq!(lib["coordinates"], "org.lib:lib:2.0");
    assert_eq!(
        lib["classes"],
        json!([file_url(&repository_path(
            &repo, "org.lib", "lib", "2.0", "", "jar"
        ))])
    );
    assert!(lib["sources"].is_array());
    assert!(lib.get("docs").is_none());
}

#[test]
fn a_folder_without_a_readable_pom_is_an_error() {
    let dir = tempfile::tempdir().expect("temp");
    let mut poms = DiskPoms::new(None);
    let error = import(dir.path(), &mut poms, None).expect_err("missing");
    assert_eq!(error.code(), "maven.pom-missing");
    write(&dir.path().join("pom.xml"), "<settings/>");
    let error = import(dir.path(), &mut poms, None).expect_err("invalid");
    assert_eq!(error.code(), "maven.pom-invalid");
}

#[test]
fn modules_sharing_an_artifact_id_are_told_apart() {
    let dir = tempfile::tempdir().expect("temp");
    write(
        &dir.path().join("pom.xml"),
        r"<project><groupId>g</groupId><artifactId>root</artifactId><version>1</version>
          <modules><module>a</module><module>b/pom.xml</module></modules></project>",
    );
    write(
        &dir.path().join("a/pom.xml"),
        r"<project><groupId>x</groupId><artifactId>api</artifactId><version>1</version></project>",
    );
    write(
        &dir.path().join("b/pom.xml"),
        r"<project><groupId>y</groupId><artifactId>api</artifactId><version>1</version></project>",
    );
    let mut poms = DiskPoms::new(None);
    let answer = import(dir.path(), &mut poms, None).expect("import");
    assert_eq!(answer["modules"][1]["name"], "x:api");
    assert_eq!(answer["modules"][2]["name"], "y:api");
}

#[test]
fn the_local_repository_follows_the_user_settings() {
    let home = tempfile::tempdir().expect("temp");
    assert_eq!(
        local_repository(home.path()),
        home.path().join(".m2/repository")
    );
    write(
        &home.path().join(".m2/settings.xml"),
        "<settings><localRepository>${user.home}/repo</localRepository></settings>",
    );
    assert_eq!(local_repository(home.path()), home.path().join("repo"));
}
