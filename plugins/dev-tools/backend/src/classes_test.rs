use super::*;
use crate::json::read;

fn written(json: &str, target: Target) -> String {
    write(&read(json).expect("JSON"), "order", target).expect("code")
}

const ORDER: &str = r#"{"id": 1, "user_name": "a", "paid": true, "items": [
    {"sku": "x", "price": 1, "tags": []}, {"sku": null, "price": 2.5, "note": "n"}], "at": 1700000000000, "next": null}"#;

#[test]
fn records_hold_what_the_json_says() {
    assert_eq!(
        written(ORDER, Target::Record),
        r#"import com.fasterxml.jackson.annotation.JsonProperty;
import java.util.List;

public record Order(
    int id,
    @JsonProperty("user_name") String userName,
    boolean paid,
    List<Item> items,
    long at,
    Object next
) {
    public record Item(
        String sku,
        double price,
        List<Object> tags,
        String note
    ) {}
}
"#
    );
}

#[test]
fn typescript_tells_what_may_be_missing() {
    assert_eq!(
        written(ORDER, Target::TypeScript),
        "export interface Order {\n  id: number;\n  user_name: string;\n  paid: boolean;\n  items: Item[];\n  at: number;\n  next: unknown;\n}\n\nexport interface Item {\n  sku: string | null;\n  price: number;\n  tags?: unknown[];\n  note?: string;\n}\n"
    );
    assert_eq!(
        written(r#"[{"a-b": [1, null]}]"#, Target::TypeScript),
        "export interface Order {\n  \"a-b\": (number | null)[];\n}\n"
    );
}

#[test]
fn classes_have_getters_or_lombok() {
    assert_eq!(
        written(r#"{"class": 1, "ok": true, "of": {"n": 1}}"#, Target::Java),
        r#"import com.fasterxml.jackson.annotation.JsonProperty;

public class Order {
    @JsonProperty("class")
    private int class_;
    private boolean ok;
    private Of of;

    public int getClass_() {
        return class_;
    }

    public void setClass_(int class_) {
        this.class_ = class_;
    }

    public boolean isOk() {
        return ok;
    }

    public void setOk(boolean ok) {
        this.ok = ok;
    }

    public Of getOf() {
        return of;
    }

    public void setOf(Of of) {
        this.of = of;
    }

    public static class Of {
        private int n;

        public int getN() {
            return n;
        }

        public void setN(int n) {
            this.n = n;
        }
    }
}
"#
    );
    assert_eq!(
        written(r#"{"a": 1}"#, Target::Lombok),
        "import lombok.Data;\n\n@Data\npublic class Order {\n    private int a;\n}\n"
    );
}

#[test]
fn names_do_not_clash() {
    let code = written(
        r#"{"list": {"a": 1}, "x": {"address": {"a": 1}}, "y": {"address": {"b": 1}}, "z": {"address": {"a": 1}}, "a_b": 1, "aB": 2, "1st": 1}"#,
        Target::Record,
    );
    for part in [
        "ListValue list",
        "Address address",
        "Address2 address",
        "int aB,",
        "int aB2",
        "int _1st",
    ] {
        assert!(code.contains(part), "{part} in {code}");
    }
    assert!(!code.contains("Address3"));
    let error = write(&read("[1]").expect("JSON"), "", Target::Java).expect_err("no object");
    assert_eq!(error.code(), "tools.json-not-object");
}
