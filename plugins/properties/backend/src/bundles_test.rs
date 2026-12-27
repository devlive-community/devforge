use std::fs;

use super::*;

struct Disk;

impl Files for Disk {
    fn text(&self, path: &Path) -> Option<String> {
        fs::read_to_string(path).ok()
    }
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("project");
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(path, text).expect("file");
    }
    dir
}

/// The file changed as the change set says.
fn applied(set: &Value, path: &Path) -> String {
    let mut text = Disk.text(path).unwrap_or_default();
    for change in set["changes"].as_array().expect("changes") {
        if change["path"] != json!(path) {
            continue;
        }
        for edit in change["edits"].as_array().expect("edits").iter().rev() {
            let at = |name: &str| edit[name].as_u64().expect("offset") as usize;
            assert_eq!(&text[at("start")..at("end")], edit["old"]);
            text.replace_range(at("start")..at("end"), edit["text"].as_str().expect("text"));
        }
    }
    text
}

#[test]
fn languages_are_told_from_names() {
    assert_eq!(split("messages"), ("messages", ""));
    assert_eq!(split("messages_de"), ("messages", "de"));
    assert_eq!(split("app_messages_zh_CN"), ("app_messages", "zh_CN"));
    assert_eq!(split("m_sr_Latn_RS"), ("m", "sr_Latn_RS"));
    assert_eq!(split("m_es_419"), ("m", "es_419"));
    assert_eq!(split("application_local"), ("application_local", ""));
    assert_eq!(split("_de"), ("_de", ""));
}

#[test]
fn bundles_are_found_and_shown() {
    let dir = project(&[
        ("src/i18n/messages.properties", "a=A\nb=B\n"),
        ("src/i18n/messages_zh_CN.properties", "b=乙\nc=丙\n"),
        ("src/application.properties", "x=1\n"),
        ("target/i18n/messages.properties", "a=A\n"),
        ("other/messages.properties", ""),
    ]);
    let shown = view(dir.path(), &Disk);
    let bundles = shown["bundles"].as_array().expect("bundles");
    assert_eq!(bundles.len(), 2);
    let main = &bundles[1];
    assert_eq!(main["name"], "messages");
    assert_eq!(main["files"][1]["language"], "zh_CN");
    let keys: Vec<&str> = main["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .filter_map(|row| row["key"].as_str())
        .collect();
    assert_eq!(keys, ["a", "b", "c"]);
    assert_eq!(main["rows"][0]["cells"][1], Value::Null);
    assert_eq!(main["rows"][1]["cells"][1]["text"], "乙");
    assert_eq!(
        main["rows"][1]["cells"][0]["at"],
        json!({ "line": 1, "from": 0, "to": 1 })
    );
}

#[test]
fn texts_are_set_where_they_belong() {
    let dir = project(&[
        ("m.properties", "a = A\nb = B\nc = C\n"),
        ("m_de.properties", "a = X\nc = Z\nalone\n"),
        ("m_ja.properties", "a=\\u3042"),
    ]);
    let root = dir.path();
    let (id, de, ja) = (
        root.join("m"),
        root.join("m_de.properties"),
        root.join("m_ja.properties"),
    );
    let set = |path: &Path, key: &str, text: Option<&str>| {
        let asked = Change::Set {
            bundle: id.clone(),
            path: path.to_path_buf(),
            key: key.into(),
            text: text.map(str::to_string),
        };
        applied(&change(root, asked, &Disk).expect("change"), path)
    };
    assert_eq!(set(&de, "b", Some("Ü")), "a = X\nb = Ü\nc = Z\nalone\n");
    assert_eq!(set(&de, "a", Some("1\n2")), "a = 1\\n2\nc = Z\nalone\n");
    assert_eq!(set(&de, "alone", Some("x")), "a = X\nc = Z\nalone=x\n");
    assert_eq!(set(&de, "a", None), "c = Z\nalone\n");
    assert_eq!(set(&ja, "b", Some("い")), "a=\\u3042\nb=\\u3044");
    let first = root.join("m.properties");
    fs::write(&ja, "c=\\u3042\n").expect("file");
    assert_eq!(set(&ja, "b", Some("x")), "b=x\nc=\\u3042\n");
    fs::write(&ja, "a=\\u3042").expect("file");
    assert_eq!(set(&ja, "new", Some("x")), "a=\\u3042\nnew=x\n");

    let add = |key: &str| {
        let asked = Change::Add {
            bundle: id.clone(),
            key: key.into(),
            text: "D".into(),
        };
        change(root, asked, &Disk)
    };
    assert_eq!(
        applied(&add(" d ").expect("added"), &first),
        "a = A\nb = B\nc = C\nd = D\n"
    );
    let code = |outcome: Result<Value>| outcome.expect_err("refused").code().to_string();
    assert_eq!(code(add("alone")), "translations.key-exists");
    assert_eq!(code(add(" ")), "translations.key-missing");

    let gone = Change::Remove {
        bundle: id.clone(),
        key: "a".into(),
    };
    let gone = change(root, gone, &Disk).expect("removed");
    assert_eq!(gone["changes"].as_array().map(Vec::len), Some(3));
    assert_eq!(applied(&gone, &de), "c = Z\nalone\n");
    assert_eq!(applied(&gone, &ja), "");

    let language = |language: &str| {
        let asked = Change::Language {
            bundle: id.clone(),
            language: language.into(),
        };
        change(root, asked, &Disk)
    };
    let created = language("zh-CN").expect("created");
    assert_eq!(
        created["changes"][0]["path"],
        json!(root.join("m_zh_CN.properties"))
    );
    assert_eq!(code(language("de")), "translations.language-exists");
    assert_eq!(code(language("German")), "translations.language-invalid");
}

#[test]
fn code_that_names_a_key_leads_to_it() {
    let dir = project(&[
        ("messages.properties", "order.paid=Paid *now*\n"),
        ("messages_de.properties", "order.paid=Bezahlt\n"),
    ]);
    let ask = |method: &str, file: &str, code: &str| {
        let offset = code.find('|').expect("a cursor");
        let text = code.replacen('|', "", 1);
        in_code(
            Some(dir.path()),
            method,
            Path::new(file),
            &text,
            offset,
            &Disk,
        )
    };
    let places = |file: &str, code: &str| ask("definition", file, code).as_array().map(Vec::len);
    assert_eq!(
        places("A.java", "x.getMessage(\"order.p|aid\", null)"),
        Some(2)
    );
    assert_eq!(places("A.java", "var k = \"|order.paid\";"), Some(2));
    assert_eq!(
        places("A.java", "@NotNull(message = \"{order.paid|}\")"),
        Some(2)
    );
    assert_eq!(places("A.java", "order.p|aid"), Some(0));
    assert_eq!(
        places("a.html", "<p th:text=\"#{order.pa|id(1)}\">"),
        Some(2)
    );
    assert_eq!(places("a.html", "<p title=\"order.pa|id\">"), Some(0));

    let items = ask("completion", "A.java", "é.getMessage(\"or|");
    assert_eq!(items["items"][0]["label"], "order.paid");
    assert_eq!(items["items"][0]["start"], "é.getMessage(\"".len());
    let items = ask("completion", "A.java", "var k = \"or|\";");
    assert_eq!(items["items"], json!([]));

    let shown = ask("hover", "A.java", "var k = \"order.pa|id\";");
    assert_eq!(shown["markdown"], "- `de` Bezahlt\n- `–` Paid \\*now\\*");
    assert_eq!(ask("hover", "A.java", "var k = \"or|\";"), Value::Null);
}

#[test]
fn json_and_yaml_files_are_bundles_by_their_places() {
    let dir = project(&[
        ("ui/src/locales/zh-CN.json", "{\"a\": {\"b\": \"乙\"}}"),
        ("ui/src/locales/en-US.json", "{\"a\": {\"b\": \"B\"}}"),
        ("ui/src/locales/index.json", "{}"),
        ("app/i18n/en/common.json", "{\"x.y\": \"X\"}"),
        ("app/i18n/pt-br/common.json", "{}"),
        ("config/locales/en.yml", "en:\n  hi: Hi\n"),
        ("config/locales/devise.en.yml", "en:\n  out: Out\n"),
        ("src/messages.fr.json", "{}"),
        ("src/messages.en.json", "{}"),
        ("data/de.json", "{}"),
        ("data/fr.json", "{}"),
        ("lang/app.json", "{}"),
    ]);
    let root = dir.path();
    let shown: Vec<(PathBuf, Vec<String>)> = find(root)
        .into_iter()
        .map(|b| {
            let id = b.id().strip_prefix(root).expect("inside").to_path_buf();
            (id, b.files.into_iter().map(|f| f.language).collect())
        })
        .collect();
    let of = |id: &str, languages: &[&str]| {
        let languages = languages.iter().map(ToString::to_string).collect();
        (id.split('/').collect::<PathBuf>(), languages)
    };
    assert_eq!(
        shown,
        [
            of("app/i18n/common", &["en", "pt-br"]),
            of("config/locales", &["en"]),
            of("config/locales/devise", &["en"]),
            of("src/messages", &["en", "fr"]),
            of("ui/src/locales", &["en-US", "zh-CN"]),
        ]
    );

    let language = |bundle: &str, language: &str| {
        let asked = Change::Language {
            bundle: bundle
                .split('/')
                .fold(root.to_path_buf(), |p, part| p.join(part)),
            language: language.into(),
        };
        let set = change(root, asked, &Disk).expect("created");
        let made = &set["changes"][0];
        let path = PathBuf::from(made["path"].as_str().expect("path"));
        let path = path.strip_prefix(root).expect("inside").to_path_buf();
        (path, made["text"].as_str().expect("text").to_string())
    };
    let path = |path: &str| path.split('/').collect::<PathBuf>();
    assert_eq!(
        language("ui/src/locales", "zh_TW"),
        (path("ui/src/locales/zh-TW.json"), "{}\n".into())
    );
    assert_eq!(
        language("app/i18n/common", "de"),
        (path("app/i18n/de/common.json"), "{}\n".into())
    );
    assert_eq!(
        language("config/locales/devise", "de"),
        (path("config/locales/devise.de.yml"), "de:\n".into())
    );

    // As the other languages have it: with dots, or as maps.
    let add = |bundle: &str, file: &str| {
        let asked = Change::Set {
            bundle: root.join(path(bundle)),
            path: root.join(path(file)),
            key: "k.l".into(),
            text: Some("L".into()),
        };
        applied(
            &change(root, asked, &Disk).expect("set"),
            &root.join(path(file)),
        )
    };
    assert_eq!(
        add("app/i18n/common", "app/i18n/pt-br/common.json"),
        "{\n  \"k.l\": \"L\"\n}"
    );
    assert_eq!(
        add("config/locales", "config/locales/en.yml"),
        "en:\n  hi: Hi\n  k:\n    l: L\n"
    );
}
