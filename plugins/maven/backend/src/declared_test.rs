use super::*;

const POM: &str = r"<?xml version='1.0'?>
<project>
  <!-- <dependency><version>0</version></dependency> -->
  <parent>
    <groupId>org.example</groupId>
    <artifactId>parent</artifactId>
    <version>3.1</version>
  </parent>
  <properties>
    <a.version> 1.2 </a.version>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.a</groupId>
      <artifactId>a</artifactId>
      <version>${a.version}</version>
    </dependency>
    <dependency>
      <groupId>org.b</groupId>
      <artifactId>b</artifactId>
      <exclusions>
        <exclusion>
          <groupId>x</groupId>
          <artifactId>y</artifactId>
        </exclusion>
      </exclusions>
    </dependency>
  </dependencies>
  <build><plugins><plugin><artifactId>maven-jar-plugin</artifactId><version>3.4.0</version></plugin></plugins></build>
</project>
";

fn with(text: &str, insertion: &Insertion) -> String {
    let (before, after) = text.split_at(insertion.at);
    format!("{before}{}{after}", insertion.text)
}

#[test]
fn versions_are_found_where_they_are_written() {
    let found = versions(POM);
    let seen: Vec<String> = found
        .iter()
        .map(|d| format!("{}:{}:{}", d.group, d.artifact, &POM[d.place.clone()]))
        .collect();
    assert_eq!(
        seen,
        [
            "org.example:parent:3.1",
            "org.a:a:${a.version}",
            "org.apache.maven.plugins:maven-jar-plugin:3.4.0"
        ]
    );
    let name = property_name(&found[1].version).expect("a property");
    let (value, place) = property(POM, name).expect("its value");
    assert_eq!((value.as_str(), &POM[place]), ("1.2", "1.2"));
    assert!(versions("<project><dependency>").is_empty());
}

#[test]
fn an_exclusion_is_added() {
    let made = exclude(POM, ("org.a", "a"), "org.c", "c").expect("declared");
    let expected = "      <version>${a.version}</version>
      <exclusions>
        <exclusion>
          <groupId>org.c</groupId>
          <artifactId>c</artifactId>
        </exclusion>
      </exclusions>
    </dependency>";
    let text = with(POM, &made);
    assert!(text.contains(expected), "{text}");

    let made = exclude(POM, ("org.b", "b"), "org.c", "c").expect("declared");
    let text = with(POM, &made);
    let expected = "        </exclusion>
        <exclusion>
          <groupId>org.c</groupId>
          <artifactId>c</artifactId>
        </exclusion>
      </exclusions>";
    assert!(text.contains(expected), "{text}");
    assert_eq!(exclude(POM, ("org.z", "z"), "org.c", "c"), None);
}

#[test]
fn an_empty_list_of_exclusions_is_filled() {
    let pom = "<project>\r\n<dependencies>\r\n<dependency>\r\n\t<groupId>g</groupId>\r\n\t<artifactId>a</artifactId>\r\n\t<exclusions></exclusions>\r\n</dependency>\r\n</dependencies>\r\n</project>";
    let text = with(pom, &exclude(pom, ("g", "a"), "x", "y").expect("declared"));
    assert!(
        text.contains("\t<exclusions>\r\n\t\t<exclusion>\r\n\t\t\t<groupId>x</groupId>"),
        "{text}"
    );
    assert!(
        text.contains("\t\t</exclusion>\r\n\t</exclusions>\r\n</dependency>"),
        "{text}"
    );
}

#[test]
fn the_parent_is_beside_or_above() {
    let path = Path::new("/p/app/pom.xml");
    let parent_of = |relative: &str| {
        parent(
            path,
            &format!("<project><parent>{relative}</parent></project>"),
        )
    };
    assert_eq!(parent_of(""), Some("/p/pom.xml".into()));
    assert_eq!(
        parent_of("<relativePath>../base</relativePath>"),
        Some("/p/base/pom.xml".into())
    );
    assert_eq!(parent_of("<relativePath/>"), None);
    assert_eq!(parent(path, "<project></project>"), None);
}
