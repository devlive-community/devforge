use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::super::{Project, SourceFile};

fn project(files: &[(&str, &str)]) -> Project {
    let files = files
        .iter()
        .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())))
        .collect();
    Project::new(ClassSet::new(), files)
}

const ANNOTATIONS: &str = "package fw;
public @interface Component { String value() default \"\"; }
";
const SERVICE: &str = "package fw;
@Component
public @interface Service {}
";
const INJECT: &str = "package fw;
public @interface Inject {}
";
const USERS: &str = "package app;
import fw.*;
import java.util.List;
@Service(\"users\")
public class Users implements Api {
  @Inject Repo repo;
  public Users(Repo repo, @Inject Api api) {}
  static class Plain {}
}
";
const API: &str = "package app;
public interface Api {}
";
const PLAIN: &str = "package app;
public class Repo {}
";

#[test]
fn annotated_types_come_with_resolved_names_and_meta_annotations() {
    let project = project(&[
        ("/p/fw/Component.java", ANNOTATIONS),
        ("/p/fw/Service.java", SERVICE),
        ("/p/fw/Inject.java", INJECT),
        ("/p/app/Users.java", USERS),
        ("/p/app/Api.java", API),
        ("/p/app/Repo.java", PLAIN),
    ]);
    let found = project.annotated(&|name| name == "fw.Component");
    let names: Vec<&str> = found.iter().map(|t| t.name.as_str()).collect();
    // Service carries Component itself; Users carries it through Service.
    assert_eq!(names, ["fw.Service", "app.Users"]);
    let users = &found[1];
    assert_eq!(users.annotations[0].name, "fw.Service");
    assert_eq!(users.annotations[0].meta, ["fw.Component"]);
    assert_eq!(users.annotations[0].arguments["value"], "\"users\"");
    assert!(users.supertypes.contains(&"app.Api".to_string()));
    assert_eq!(
        &USERS[users.start.expect("start")..users.end.expect("end")],
        "Users"
    );
    assert_eq!(users.fields[0].ty, "app.Repo");
    assert_eq!(users.fields[0].annotations[0].name, "fw.Inject");
    let constructor = &users.methods[0];
    assert!(constructor.constructor);
    assert_eq!(constructor.parameters[1].ty, "app.Api");
    assert_eq!(constructor.parameters[1].name, "api");
    assert_eq!(constructor.parameters[1].annotations[0].name, "fw.Inject");

    // Annotations on members count as well; a member type stands alone.
    let injected = project.annotated(&|name| name == "fw.Inject");
    let names: Vec<&str> = injected.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["app.Users"]);
}

#[test]
fn annotations_of_unread_classes_are_named_by_their_imports() {
    let text = "package app;\nimport org.lib.Marked;\n@Marked class A {}\n@org.lib.Other class B {}\n@Unknown class C {}\n";
    let project = project(&[("/p/app/A.java", text)]);
    let found = project.annotated(&|name| name == "org.lib.Marked" || name == "org.lib.Other");
    let names: Vec<&str> = found.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["app.A", "app.B"]);
}

#[test]
fn types_are_found_by_binary_name() {
    let text = "package app;\nclass Outer { interface Inner {} }\ninterface Other {}\n";
    let project = project(&[("/p/app/Outer.java", text)]);
    let names = ["app.Outer$Inner".to_string(), "app.Missing".to_string()];
    let found: Vec<String> = project.named(&names).into_iter().map(|t| t.name).collect();
    assert_eq!(found, ["app.Outer$Inner"]);
}

#[test]
fn types_below_a_class_tell_their_type_arguments_for_it() {
    let project = project(&[
        (
            "/p/fw/Store.java",
            "package fw;\npublic interface Store<T, K> {}\n",
        ),
        (
            "/p/fw/Paged.java",
            "package fw;\npublic interface Paged<K, E> extends Store<E, K> {}\n",
        ),
        (
            "/p/app/Users.java",
            "package app;\nimport fw.Paged;\npublic interface Users extends Paged<String, User> {}\n",
        ),
        (
            "/p/app/User.java",
            "package app;\npublic class User extends Object {}\n",
        ),
    ]);
    let found = project.extending(&["fw.Store".to_string()]);
    let seen: Vec<(&str, &str)> = found
        .iter()
        .map(|t| (t.name.as_str(), t.seen_as["fw.Store"].as_str()))
        .collect();
    assert_eq!(seen[1], ("app.Users", "fw.Store<app.User, String>"));
    assert_eq!(seen.len(), 2);
}

#[test]
fn types_tell_their_parameters_and_what_their_comments_say() {
    let text = "package app;
/** A page.
 * @param rows what is on it */
public record Page<T>(java.util.List<T> rows) {}
/** One user.
 * <p>Kept <b>forever</b>, a &lt; b. */
class User extends Base<Long> {
  /** The {@code name} shown. */
  @Deprecated private String name, nick;
  int age;
  /**
   * Finds users.
   * @param id who
   * @return those found
   */
  Page<User> find(long id, int size) { return null; }
}
class Base<K> { K id; }
";
    let project = project(&[("/p/app/Page.java", text)]);
    let mut found = project.named(&["app.Page".to_string(), "app.User".to_string()]);
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let (page, user) = (&found[0], &found[1]);
    assert_eq!(
        (page.doc.as_str(), &page.type_parameters),
        ("A page.", &vec!["T".to_string()])
    );
    assert_eq!(page.fields[0].ty, "java.util.List<T>");
    assert_eq!(page.fields[0].doc, "what is on it");
    assert_eq!(user.doc, "One user.\nKept forever, a < b.");
    assert_eq!(user.generic, ["app.Base<Long>"]);
    assert_eq!(user.fields[0].doc, "The `name` shown.");
    assert_eq!(user.fields[1].doc, "The `name` shown.");
    assert_eq!(user.fields[2].doc, "");
    let find = &user.methods[0];
    assert_eq!(
        (find.doc.as_str(), find.returns.as_str()),
        ("Finds users.", "those found")
    );
    assert_eq!(find.return_type, "app.Page<app.User>");
    assert_eq!(
        (
            find.parameters[0].doc.as_str(),
            find.parameters[1].doc.as_str()
        ),
        ("who", "")
    );
}
