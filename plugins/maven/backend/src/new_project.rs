//! A new Java project built with Maven: its POM, a program that runs and a test that passes.
//!
//! The platform's point `org.devlive.devforge.platform.projectGenerator` calls `generate`
//! (`{directory, name, options: {groupId, javaVersion, sample}}`).
//!
//! Errors: `maven.group-invalid` (`group`), `maven.new-project-failed` (`path`, `reason`).

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;

/// The implementation the generator names.
pub const IMPLEMENTATION: &str = "new-project";

/// Words Java keeps for itself, which no part of a package may be.
const RESERVED: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
    "_",
];

#[derive(Debug, Deserialize)]
pub struct NewProject {
    pub directory: PathBuf,
    pub name: String,
    #[serde(default)]
    pub options: Options,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub group_id: String,
    pub java_version: String,
    pub sample: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            group_id: "org.example".into(),
            java_version: "21".into(),
            sample: true,
        }
    }
}

/// Whether `group` can name a Java package too.
fn is_package(group: &str) -> bool {
    group.split('.').all(|part| {
        let mut chars = part.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !RESERVED.contains(&part)
    })
}

/// The artifact a project called `name` makes: lower case, with what Maven refuses as dashes.
fn artifact(name: &str) -> String {
    let mut id = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
            id.push(c.to_ascii_lowercase());
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_matches(['-', '.']);
    if id.is_empty() {
        "app".into()
    } else {
        id.into()
    }
}

fn pom(group: &str, artifact: &str, java: &str, sample: bool) -> String {
    let dependencies = if sample {
        "
  <dependencies>
    <dependency>
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>5.11.4</version>
      <scope>test</scope>
    </dependency>
  </dependencies>
"
    } else {
        ""
    };
    // Java 8's compiler has no `--release`.
    let level = if java == "8" {
        "    <maven.compiler.source>8</maven.compiler.source>
    <maven.compiler.target>8</maven.compiler.target>"
            .to_string()
    } else {
        format!("    <maven.compiler.release>{java}</maven.compiler.release>")
    };
    // Maven's own defaults differ by its version, and old ones do not run JUnit 5.
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0"
         xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
         xsi:schemaLocation="http://maven.apache.org/POM/4.0.0 http://maven.apache.org/xsd/maven-4.0.0.xsd">
  <modelVersion>4.0.0</modelVersion>

  <groupId>{group}</groupId>
  <artifactId>{artifact}</artifactId>
  <version>1.0-SNAPSHOT</version>

  <properties>
{level}
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
{dependencies}
  <build>
    <plugins>
      <plugin>
        <groupId>org.apache.maven.plugins</groupId>
        <artifactId>maven-compiler-plugin</artifactId>
        <version>3.13.0</version>
      </plugin>
      <plugin>
        <groupId>org.apache.maven.plugins</groupId>
        <artifactId>maven-surefire-plugin</artifactId>
        <version>3.2.5</version>
      </plugin>
    </plugins>
  </build>
</project>
"#
    )
}

/// The project's files, by their path in its folder.
fn files(project: &NewProject) -> Result<Vec<(String, String)>> {
    let options = &project.options;
    let group = options.group_id.trim();
    if !is_package(group) {
        return Err(Error::new("maven.group-invalid").with("group", group));
    }
    let java = match options.java_version.trim() {
        version if !version.is_empty() && version.chars().all(|c| c.is_ascii_digit()) => version,
        _ => "21",
    };
    let mut files = vec![
        (
            "pom.xml".to_string(),
            pom(group, &artifact(&project.name), java, options.sample),
        ),
        (
            ".gitignore".to_string(),
            "target/\n.devforge/\n.DS_Store\n".to_string(),
        ),
    ];
    if options.sample {
        let package = group.replace('.', "/");
        files.push((
            format!("src/main/java/{package}/Main.java"),
            format!(
                r#"package {group};

public class Main {{
    public static void main(String[] args) {{
        System.out.println(greeting("world"));
    }}

    static String greeting(String name) {{
        return "Hello, " + name + "!";
    }}
}}
"#
            ),
        ));
        files.push((
            format!("src/test/java/{package}/MainTest.java"),
            format!(
                r#"package {group};

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;

class MainTest {{
    @Test
    void greetsByName() {{
        assertEquals("Hello, Java!", Main.greeting("Java"));
    }}
}}
"#
            ),
        ));
    }
    Ok(files)
}

/// Writes the project in its folder.
pub fn generate(project: &NewProject) -> Result<()> {
    let files = files(project)?;
    let failed = |path: &Path, e: std::io::Error| {
        Error::new("maven.new-project-failed")
            .with("path", path.display().to_string())
            .with("reason", e.to_string())
    };
    for dir in ["src/main/java", "src/test/java"] {
        let dir = project.directory.join(dir);
        std::fs::create_dir_all(&dir).map_err(|e| failed(&dir, e))?;
    }
    for (path, text) in files {
        let path = project.directory.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| failed(parent, e))?;
        }
        std::fs::write(&path, text).map_err(|e| failed(&path, e))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "new_project_test.rs"]
mod tests;
