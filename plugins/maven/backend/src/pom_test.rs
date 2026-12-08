use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{Coordinates, DiskPoms, Pom, Poms, effective, interpolate, repository_path};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, text).expect("write");
}

#[test]
fn a_pom_reads_its_parts() {
    let pom = Pom::parse(
        Path::new("/p/pom.xml"),
        r#"<project>
  <parent><groupId>g</groupId><artifactId>parent</artifactId><version>1</version><relativePath/></parent>
  <artifactId>app</artifactId><packaging>war</packaging>
  <properties><java.version>21</java.version></properties>
  <modules><module>a</module></modules>
  <profiles><profile><activation><activeByDefault>true</activeByDefault></activation><modules><module>b</module></modules></profile>
    <profile><modules><module>c</module></modules></profile></profiles>
  <dependencies><dependency><groupId>x</groupId><artifactId>y</artifactId><scope>test</scope><optional>true</optional></dependency></dependencies>
  <build><directory>out</directory><resources><resource><directory>res</directory></resource></resources>
    <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><configuration><release>${java.version}</release></configuration></plugin></plugins></build>
</project>"#,
    )
    .expect("pom");
    let parent = pom.parent.expect("parent");
    assert_eq!(parent.coordinates.artifact, "parent");
    assert_eq!(parent.relative_path, None);
    assert_eq!(pom.group, None);
    assert_eq!(pom.packaging.as_deref(), Some("war"));
    assert_eq!(pom.modules, ["a", "b"]);
    assert!(pom.dependencies[0].optional);
    assert_eq!(pom.build.directory.as_deref(), Some("out"));
    assert_eq!(pom.build.resources, ["res"]);
    assert_eq!(pom.compiler["release"], "${java.version}");
    assert!(Pom::parse(Path::new("/x"), "<settings/>").is_none());
}

#[test]
fn references_are_replaced_and_unknown_ones_kept() {
    let properties = BTreeMap::from([
        ("a".to_string(), "${b}-x".to_string()),
        ("b".to_string(), "1".to_string()),
    ]);
    assert_eq!(interpolate("v${a}/${c}", &properties), "v1-x/${c}");
    let looping = BTreeMap::from([("a".to_string(), "${a}".to_string())]);
    assert_eq!(interpolate("${a}", &looping), "${a}");
}

#[test]
fn a_module_takes_values_from_its_parents_and_imported_boms() {
    let dir = tempfile::tempdir().expect("temp");
    let repo = dir.path().join("repo");
    write(
        &repository_path(&repo, "org.boot", "boot-parent", "3.0", "", "pom"),
        r"<project><groupId>org.boot</groupId><artifactId>boot-parent</artifactId><version>3.0</version>
          <properties><java.version>17</java.version><lib.version>2.0</lib.version></properties>
          <dependencyManagement><dependencies>
            <dependency><groupId>org.lib</groupId><artifactId>lib</artifactId><version>${lib.version}</version></dependency>
            <dependency><groupId>org.bom</groupId><artifactId>bom</artifactId><version>5</version><type>pom</type><scope>import</scope></dependency>
          </dependencies></dependencyManagement></project>",
    );
    write(
        &repository_path(&repo, "org.bom", "bom", "5", "", "pom"),
        r"<project><groupId>org.bom</groupId><artifactId>bom</artifactId><version>5</version>
          <dependencyManagement><dependencies>
            <dependency><groupId>org.lib</groupId><artifactId>lib</artifactId><version>9</version></dependency>
            <dependency><groupId>org.junit</groupId><artifactId>junit</artifactId><version>${project.version}.1</version><scope>test</scope></dependency>
          </dependencies></dependencyManagement></project>",
    );
    let project = dir.path().join("project");
    write(
        &project.join("pom.xml"),
        r"<project><parent><groupId>org.boot</groupId><artifactId>boot-parent</artifactId><version>3.0</version></parent>
          <groupId>com.acme</groupId><artifactId>root</artifactId><version>1.0</version><packaging>pom</packaging>
          <properties><java.version>21</java.version></properties>
          <dependencies><dependency><groupId>org.lib</groupId><artifactId>lib</artifactId></dependency></dependencies></project>",
    );
    write(
        &project.join("app/pom.xml"),
        r"<project><parent><groupId>com.acme</groupId><artifactId>root</artifactId><version>1.0</version></parent>
          <artifactId>app</artifactId>
          <dependencies><dependency><groupId>org.junit</groupId><artifactId>junit</artifactId></dependency></dependencies></project>",
    );
    let mut poms = DiskPoms::new(Some(repo));
    let app = poms.file(&project.join("app/pom.xml")).expect("app");
    let values = effective(&app, &mut poms);
    assert_eq!(
        (values.group.as_str(), values.version.as_str()),
        ("com.acme", "1.0")
    );
    assert_eq!(values.packaging, "jar");
    assert_eq!(values.properties["java.version"], "21");
    assert_eq!(
        values.parents,
        ["com.acme:root:1.0", "org.boot:boot-parent:3.0"]
    );
    let versions: Vec<_> = values
        .dependencies
        .iter()
        .map(|d| format!("{}:{}:{}", d.artifact, d.version, d.scope))
        .collect();
    // The parent's own management wins over the BOM's; the BOM fills in the rest.
    assert_eq!(versions, ["lib:2.0:compile", "junit:5.1:test"]);
}

#[test]
fn a_parent_elsewhere_is_looked_for_in_the_repository() {
    let mut poms = DiskPoms::new(None);
    assert!(
        poms.repository(&Coordinates {
            group: "g".into(),
            artifact: "a".into(),
            version: "1".into(),
        })
        .is_none()
    );
    assert_eq!(
        repository_path(Path::new("/r"), "org.a.b", "c", "1.0", "tests", "jar"),
        PathBuf::from("/r/org/a/b/c/1.0/c-1.0-tests.jar")
    );
}
