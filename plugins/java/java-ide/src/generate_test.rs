use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Project, SourceFile};

const SHAPES: &str = "package geo;
public interface Shape<T> {
  double area(T unit);
  default String name() { return \"shape\"; }
}
";

const BASE: &str = "package geo;
public abstract class Base {
  protected Base(String id, int... sizes) {}
  protected abstract void draw() throws java.io.IOException;
  public String label() { return \"\"; }
  public final int size() { return 0; }
  void local() {}
}
";

fn project(text: &str) -> (Project, SourceFile) {
    let mut classes = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.lang.String",
        "java.lang.Integer",
        "java.util.Objects",
        "java.util.Arrays",
        "java.io.IOException",
    ] {
        classes.add_class(class);
    }
    let file =
        |path: &str, text: &str| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string()));
    let own = file("/src/geo/Own.java", text);
    let project = Project::new(
        classes,
        vec![
            file("/src/geo/Shape.java", SHAPES),
            file("/src/geo/Base.java", BASE),
            own.clone(),
        ],
    );
    (project, (*own).clone())
}

/// The ids of the actions at `|` in `text`, with the ids of their members, those selected
/// marked `*`.
fn actions(text: &str) -> Vec<(String, Vec<String>)> {
    let offset = text.find('|').expect("cursor");
    let text = text.replace('|', "");
    let (project, file) = project(&text);
    project
        .generate_actions(&file, offset)
        .into_iter()
        .map(|action| {
            let members = action
                .members
                .unwrap_or_default()
                .into_iter()
                .map(|m| {
                    if m.selected {
                        format!("*{}", m.label)
                    } else {
                        m.label
                    }
                })
                .collect();
            (action.id.to_string(), members)
        })
        .collect()
}

/// `text` once `action` is generated for `members` at `|`, the cursor shown as `|`.
fn generate(text: &str, action: &str, members: &[&str]) -> String {
    let offset = text.find('|').expect("cursor");
    let text = text.replace('|', "");
    let (project, file) = project(&text);
    let members: Vec<String> = members.iter().map(|m| m.to_string()).collect();
    let generated = project.generate(&file, offset, action, &members);
    assert_eq!(generated.reason, None);
    let mut made = String::new();
    let mut at = 0;
    for edit in &generated.edits {
        made.push_str(&text[at..edit.start]);
        made.push_str(&edit.text);
        at = edit.end;
    }
    made.push_str(&text[at..]);
    let cursor = generated.cursor.expect("cursor");
    made.insert(cursor, '|');
    made
}

/// The id of a method to choose.
fn method(id: &str) -> String {
    id.to_string()
}

#[test]
fn a_class_offers_what_it_does_not_have_yet() {
    let found = actions(
        "package geo;
public class Own {
  private final String id;
  private int count = 1;
  static int made;
  private boolean active;
  public int getCount() { return count; }
  |
}
",
    );
    let ids: Vec<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "constructor",
            "getter",
            "setter",
            "getterAndSetter",
            "equalsHashCode",
            "toString",
        ]
    );
    // A final field must be set: only it is chosen to begin with.
    assert_eq!(found[0].1, ["*id", "count", "active"]);
    assert_eq!(
        found[1].1,
        ["*id", "*made", "*active"],
        "count has its getter"
    );
    assert_eq!(found[2].1, ["*count", "*made", "*active"]);
    assert_eq!(found[4].1, ["*id", "*count", "*active"]);
}

#[test]
fn interfaces_and_anonymous_classes_offer_nothing() {
    assert!(actions("package geo; interface Own { |void f(); }").is_empty());
    assert!(
        actions(
            "package geo; class Own { Runnable r = new Runnable() { | public void run() {} }; }"
        )
        .is_empty()
    );
    assert!(actions("package geo; | class Own {}").is_empty());
}

#[test]
fn a_constructor_getters_and_setters_go_after_the_member_at_the_cursor() {
    let text = "package geo;

public class Own {
    private final String id;
    private boolean active;

    void run() {
        work(|);
    }

    void stop() {}
}
";
    assert_eq!(
        generate(text, "constructor", &["id", "active"]),
        "package geo;

public class Own {
    private final String id;
    private boolean active;

    void run() {
        work();
    }

    |public Own(String id, boolean active) {
        this.id = id;
        this.active = active;
    }

    void stop() {}
}
"
    );
    let made = generate(text, "getterAndSetter", &["active", "id"]);
    assert!(
        made.contains(
            "    |public boolean isActive() {
        return active;
    }

    public void setActive(boolean active) {
        this.active = active;
    }

    void stop() {}"
        ),
        "{made}"
    );
    assert!(
        !made.contains("getId"),
        "id is final: no getter and setter pair"
    );
}

#[test]
fn an_empty_class_gets_its_members_between_its_braces() {
    assert_eq!(
        generate("package geo;\nclass Own {|}\n", "constructor", &[]),
        "package geo;\nclass Own {\n    |public Own() {\n    }\n}\n"
    );
    assert_eq!(
        generate(
            "package geo;\n\tclass Own { static int n;| }\n",
            "getter",
            &["n"]
        ),
        "package geo;\n\tclass Own { static int n;\n\n\t\t|public static int getN() {\n\t\t\treturn n;\n\t\t}\n\t}\n"
    );
}

#[test]
fn equals_hash_code_and_to_string_import_what_they_use() {
    let text = "package geo;

import java.util.List;

public class Own<T> {
    private String name;
    private double weight;
    private int[] sizes;
    private List<T> parts;
|}
";
    assert_eq!(
        generate(text, "equalsHashCode", &["name", "weight", "sizes"]),
        "package geo;

import java.util.Arrays;
import java.util.List;
import java.util.Objects;

public class Own<T> {
    private String name;
    private double weight;
    private int[] sizes;
    private List<T> parts;

    |@Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (o == null || getClass() != o.getClass()) return false;
        Own<?> own = (Own<?>) o;
        return Objects.equals(name, own.name) && Double.compare(weight, own.weight) == 0 && Arrays.equals(sizes, own.sizes);
    }

    @Override
    public int hashCode() {
        int result = Objects.hash(name, weight);
        result = 31 * result + Arrays.hashCode(sizes);
        return result;
    }
}
"
    );
    let made = generate(text, "toString", &["name", "sizes"]);
    assert!(
        made.contains(
            "    |@Override
    public String toString() {
        return \"Own{\" +
                \"name='\" + name + '\\'' +
                \", sizes=\" + Arrays.toString(sizes) +
                '}';
    }"
        ),
        "{made}"
    );
}

#[test]
fn inherited_methods_are_offered_with_the_class_type_arguments() {
    let text = "package geo;
public class Own extends Base implements Shape<Integer> {
  // Parts.
  |
}
";
    let found = actions(text);
    let listed = |id: &str| {
        found
            .iter()
            .find(|(action, _)| action == id)
            .map(|(_, members)| members.clone())
            .unwrap_or_default()
    };
    // Abstract methods are chosen to begin with; final and package-private-elsewhere are
    // not offered.
    assert_eq!(
        listed("implement"),
        ["*draw(): void", "*area(Integer): double"]
    );
    assert_eq!(
        listed("override"),
        ["label(): String", "local(): void", "name(): String"]
    );
    let constructor = generate(text, "constructor", &[]);
    assert!(
        constructor.contains(
            "  |public Own(String id, int... sizes) {
    super(id, sizes);
  }"
        ),
        "{constructor}"
    );

    let made = generate(
        text,
        "implement",
        &[
            &method("geo.Base#draw()"),
            &method("geo.Shape#area(java.lang.Integer)"),
        ],
    );
    assert_eq!(
        made,
        "package geo;

import java.io.IOException;

public class Own extends Base implements Shape<Integer> {
  // Parts.
  |@Override
  protected void draw() throws IOException {
  }

  @Override
  public double area(Integer unit) {
    return 0;
  }
}
"
    );
    let made = generate(
        text,
        "override",
        &[&method("geo.Base#label()"), &method("geo.Shape#name()")],
    );
    assert!(made.contains("    return super.label();"), "{made}");
    assert!(made.contains("    return Shape.super.name();"), "{made}");
}

#[test]
fn an_enum_gets_its_members_after_its_constants() {
    assert_eq!(
        generate(
            "package geo;\nenum Own {\n    RED, GREEN;\n\n    private final int code;|\n}\n",
            "constructor",
            &["code"]
        ),
        "package geo;\nenum Own {\n    RED, GREEN;\n\n    private final int code;\n\n    |Own(int code) {\n        this.code = code;\n    }\n}\n"
    );
    assert_eq!(
        generate("package geo;\nenum Own {\n    RED|\n}\n", "toString", &[]),
        "package geo;\nenum Own {\n    RED;\n\n    |@Override\n    public String toString() {\n        return \"Own{}\";\n    }\n}\n"
    );
}
