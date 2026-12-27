use std::fs;

use super::*;
use crate::bundles::{Change, change, check};

struct Disk;

impl Files for Disk {
    fn text(&self, path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }
}

fn found(file: &str, code: &str) -> Vec<String> {
    let keys = keys(Path::new(file), code);
    keys.into_iter()
        .map(|range| code[range].to_string())
        .collect()
}

#[test]
fn the_keys_code_surely_names_are_found() {
    let script = "import { useTranslation } from 'react-i18next';
        t('a.b'); i18n.t(\"c\", { n: 1 }); t(`d.${x}`); t('e.' + x); format('no'); t('ns:f.g');
        t('Some text'); const k = 'a.c'; <Trans i18nKey=\"h\" />; t('.i')";
    assert_eq!(found("a.tsx", script), ["a.b", "c", "f.g", "h"]);
    assert_eq!(
        found("a.ts", "const t = (x) => x; t('a.b')"),
        Vec::<String>::new()
    );
    assert_eq!(
        found("a.vue", "<p :title=\"$t('a.b')\">{{ $t('c') }}</p>"),
        ["a.b", "c"]
    );
    let java = "source.getMessage(\"a.b\", null); rs.getString(\"column\");
        @NotNull(message = \"{c.d}\") @Size(message = \"{jakarta.x}\") t(\"no\")";
    assert_eq!(found("A.java", java), ["a.b", "c.d"]);
    assert_eq!(
        found("a.html", "<p th:text=\"#{a.b(1)}\" title=\"#{a.${c}}\">"),
        ["a.b"]
    );
}

#[test]
fn keys_are_followed_through_code() {
    let dir = tempfile::tempdir().expect("project");
    let root = dir.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(path, text).expect("file");
    };
    write(
        "src/locales/en.json",
        "{\n  \"order\": { \"paid\": \"Paid\" },\n  \"item_one\": \"1\"\n}\n",
    );
    write(
        "src/locales/zh-CN.json",
        "{\n  \"order\": { \"paid\": \"已付\" }\n}\n",
    );
    let code = "import i18n from 'i18n';\n\nexport const é = i18n.t('order.paid') + i18n.t('order.gone') + i18n.t('item') + i18n.t('order');\n";
    write("src/a.ts", code);
    write("node_modules/x/a.js", "t('order.paid')");

    let checked = check(root, &root.join("src/a.ts"), code, &Disk);
    let findings = checked["findings"].as_array().expect("findings");
    assert_eq!(findings.len(), 1, "{findings:?}");
    let column = "export const é = i18n.t('order.paid') + i18n.t('"
        .chars()
        .count()
        + 1;
    assert_eq!(
        (
            &findings[0]["line"],
            &findings[0]["column"],
            &findings[0]["length"]
        ),
        (&json!(3), &json!(column), &json!(10))
    );
    assert_eq!(findings[0]["params"]["key"], "order.gone");

    let places = view(root, "order.paid", &Disk);
    assert_eq!(places["count"], 1);
    assert_eq!(
        places["places"][0]["file"],
        json!(Path::new("src").join("a.ts"))
    );
    assert_eq!(places["places"][0]["at"]["line"], 2);

    let rename = Change::Rename {
        bundle: root.join("src/locales"),
        key: "order.paid".into(),
        to: "order.done".into(),
        code: true,
    };
    let set = change(root, rename, &Disk).expect("changes");
    let changes = set["changes"].as_array().expect("changes");
    assert_eq!(changes.len(), 3);
    let start = code.find("order.paid").expect("there");
    assert_eq!(
        changes[2]["edits"],
        json!([{ "start": start, "end": start + 10, "old": "order.paid", "text": "order.done" }])
    );
    let taken = Change::Rename {
        bundle: root.join("src/locales"),
        key: "order.paid".into(),
        to: "item_one".into(),
        code: false,
    };
    let error = change(root, taken, &Disk).expect_err("taken");
    assert_eq!(error.code(), "translations.key-exists");
}
