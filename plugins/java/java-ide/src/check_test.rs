use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Diagnostic, Project, SourceFile};

const CLEAN: &str = "package shop;
import java.util.List;
import java.util.Map;
import java.util.*;
import static java.util.Collections.emptyList;
import static shop.Prices.*;
/** Uses {@link Map} in its comment only. */
public class Shop<T> {
  List<T> items = emptyList();
  java.util.List<String> names;
  Prices.Kind kind;
  Set<T> seen;
  <R> R pick(R one) { class Local {} Local l = new Local(); var copy = l == null ? null : one; return copy; }
  int tax() { return TAX; }
}
";

const PRICES: &str = "package shop;
public class Prices {
  public static final int TAX = 7;
  public enum Kind { SMALL }
}
";

const WRONG: &str = "package shop;
import java.util.Lisst;
import java.utill.List;
import java.utill.*;
import static shop.Pricez.TAX;
import java.util.Map;
public class Wrong {
  Strin name;
  Prices.Kindd kind;
  java.utill.List<Object> other;
  void run() throws Exceptionn { new Missing(); }
}
";

const BUILT: &str = "package shop;
@lombok.Builder
public class Built {
  Built.BuiltBuilder builder() { return null; }
}
";

fn project(jdk: bool) -> Project {
    let mut classes = ClassSet::new();
    if jdk {
        for class in [
            "java.lang.Object",
            "java.lang.String",
            "java.util.List",
            "java.util.Map",
            "java.util.Set",
            "java.util.Collections",
        ] {
            classes.add_class(class);
        }
    }
    let files = [
        ("/src/shop/Shop.java", CLEAN),
        ("/src/shop/Prices.java", PRICES),
        ("/src/shop/Wrong.java", WRONG),
        ("/src/shop/Built.java", BUILT),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn check(project: &Project, path: &str, text: &str) -> Vec<(String, String, String)> {
    let file = SourceFile::parse(PathBuf::from(path), text.to_string());
    project
        .semantic_diagnostics(&file)
        .into_iter()
        .map(
            |Diagnostic {
                 start,
                 end,
                 key,
                 params,
                 ..
             }| {
                (
                    key.to_string(),
                    text[start as usize..end as usize].to_string(),
                    params.get("name").cloned().unwrap_or_default(),
                )
            },
        )
        .collect()
}

#[test]
fn a_file_that_compiles_has_nothing_to_report() {
    let project = project(true);
    assert_eq!(check(&project, "/src/shop/Shop.java", CLEAN), []);
    assert_eq!(check(&project, "/src/shop/Prices.java", PRICES), []);
}

#[test]
fn unknown_types_and_imports_are_errors_and_unused_imports_warnings() {
    let project = project(true);
    let found = check(&project, "/src/shop/Wrong.java", WRONG);
    let expected = [
        ("java.check.unknown-type", "Lisst", "java.util.Lisst"),
        ("java.check.unknown-package", "utill", "java.utill"),
        ("java.check.unknown-package", "utill", "java.utill"),
        ("java.check.unknown-type", "Pricez", "shop.Pricez.TAX"),
        (
            "java.check.unused-import",
            "import java.util.Map;",
            "java.util.Map",
        ),
        ("java.check.unknown-type", "Strin", "Strin"),
        ("java.check.unknown-type", "Prices.Kindd", "Prices.Kindd"),
        (
            "java.check.unknown-type",
            "java.utill.List",
            "java.utill.List",
        ),
        ("java.check.unknown-type", "Exceptionn", "Exceptionn"),
        ("java.check.unknown-type", "Missing", "Missing"),
    ]
    .map(|(key, text, name)| (key.to_string(), text.to_string(), name.to_string()));
    assert_eq!(found, expected);
}

#[test]
fn a_member_type_an_annotation_processor_may_add_is_not_reported() {
    let project = project(true);
    assert_eq!(check(&project, "/src/shop/Built.java", BUILT), []);
}

#[test]
fn without_the_jdk_nothing_is_reported() {
    let project = project(false);
    assert_eq!(check(&project, "/src/shop/Wrong.java", WRONG), []);
}

#[test]
fn the_type_parameters_of_a_constructor_are_known_in_it() {
    let project = project(true);
    let text = "package shop;
public class Made {
  <M extends Object> Made(M member) { M other = member; other.hashCode(); }
}
";
    assert_eq!(check(&project, "/src/shop/Made.java", text), []);
}

#[test]
fn flow_errors_are_reported_even_without_the_jdk() {
    let text = "package shop;
public class Flow {
  static final boolean DEBUG = false;
  int value(boolean on) {
    int x;
    if (on) x = 1;
    use(x);
    if (on) return 1;
  }
  void stop() { return; use(1); }
  void quiet() { int y; if (DEBUG) y = 1; use(y); }
  void broken() { int z; use(z }
}
";
    let expected = [
        ("java.flow.unassigned", "x", "x"),
        ("java.flow.missing-return", "}", ""),
        ("java.flow.unreachable", "use(1);", ""),
    ]
    .map(|(key, text, name)| (key.to_string(), text.to_string(), name.to_string()));
    for jdk in [true, false] {
        let project = project(jdk);
        assert_eq!(check(&project, "/src/shop/Flow.java", text), expected);
    }
}
