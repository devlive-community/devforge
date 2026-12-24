use std::sync::{Arc, Mutex};

use devforge_base::PluginId;
use serde_json::{Value, json};

use super::{CONTEXTS, Template, Templates, snippet, template_set};
use crate::documents::Documents;

fn plugin() -> PluginId {
    PluginId::parse("org.example.sample").expect("id")
}

fn template(abbreviation: &str, text: &str) -> Template {
    Template {
        abbreviation: abbreviation.into(),
        description: format!("sample.{abbreviation}"),
        body: text.into(),
        contexts: Vec::new(),
        defaults: Default::default(),
    }
}

fn open(name: &str, text: &str) -> (tempfile::TempDir, Documents, devforge_core::DocumentId) {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join(name);
    std::fs::write(&file, text).expect("write");
    let documents = Documents::new().expect("documents");
    let id = documents.open("project-1", &file).expect("open").id;
    (dir, documents, id)
}

#[test]
fn a_template_becomes_a_snippet_with_numbered_fields() {
    let mut fori = template(
        "fori",
        "for (int $INDEX$ = 0; $INDEX$ < $LIMIT$; $INDEX$++) {\n\t$END$\n}",
    );
    fori.defaults.insert("INDEX".into(), "i".into());
    assert_eq!(
        snippet(&fori, ""),
        "for (int ${1:i} = 0; ${1:i} < ${2:}; ${1:i}++) {\n\t${0}\n}"
    );
    // The cursor ends at the end when the template does not say; `$$` is a dollar, and
    // braces that would read as a field or lose a backslash are escaped.
    assert_eq!(
        snippet(&template("cost", "\"$$\" + $X$ + \"$${a}\\{\""), ""),
        "\"$\" + ${1:} + \"$\\{a}\\\\{\"${0}"
    );
}

#[test]
fn a_contribution_is_refused_when_a_template_does_not_read() {
    let good = json!({
        "extensions": [".sample"],
        "templates": [{"abbreviation": "sout", "description": "d", "body": "print($END$);",
                       "contexts": ["statement"], "defaults": {"X": "x"}}],
    });
    let set = template_set(&plugin(), &good).expect("set");
    assert_eq!(set.templates[0].contexts, ["statement"]);
    assert_eq!(set.implementation, None);
    for bad in [
        json!({"templates": [{"abbreviation": "s out", "description": "d", "body": "x"}]}),
        json!({"templates": [{"abbreviation": "s", "description": "d", "body": "$open"}]}),
        json!({"templates": [{"abbreviation": "s", "description": "d", "body": "$a b$"}]}),
    ] {
        let error = template_set(&plugin(), &bad).expect_err("refused");
        assert_eq!(error.code(), "plugin.contribution.invalid");
    }
}

#[test]
fn templates_are_offered_by_prefix_where_their_context_applies() {
    let (_dir, documents, id) = open("A.sample", "x.so\n  so\n  // so\n");
    let templates = Templates::default();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = Arc::clone(&asked);
    templates.set_caller(move |plugin, implementation, method, args| {
        assert_eq!(
            (plugin.as_str(), implementation, method),
            ("org.example.sample", "ctx", CONTEXTS)
        );
        seen.lock().expect("lock").push(args.clone());
        let text = args["text"].as_str().expect("text");
        let offset = args["offset"].as_u64().expect("offset") as usize;
        let line_start = text[..offset].rfind('\n').map_or(0, |n| n + 1);
        Ok(if text[line_start..offset].contains("//") {
            json!([])
        } else {
            json!(["statement"])
        })
    });
    let mut sout = template("sout", "print($END$);");
    sout.contexts = vec!["statement".into()];
    let mut soutm = template("soutm", "print(\"m\");");
    soutm.contexts = vec!["member".into()];
    let anywhere = template("Sort", "sort();");
    templates.add(super::TemplateSet {
        plugin: plugin(),
        implementation: Some("ctx".into()),
        extensions: vec![".sample".into()],
        filenames: Vec::new(),
        templates: vec![sout, soutm, anywhere],
    });

    // `so` on its own line: the statement template and the one with no context.
    let found = templates.at(&documents, id, 9, false).expect("at");
    assert_eq!((found.from, found.to), (7, 9));
    let words: Vec<_> = found
        .items
        .iter()
        .map(|i| i.abbreviation.as_str())
        .collect();
    assert_eq!(words, ["sout", "Sort"]);
    assert_eq!(found.items[0].snippet, "print(${0});");
    assert_eq!(asked.lock().expect("lock")[0]["offset"], 7);
    // Exactly the word, as Tab expands it.
    let exact = templates.at(&documents, id, 9, true).expect("at");
    assert!(exact.items.is_empty());
    // Nothing after a `.`, without asking the plugin; nothing in a comment.
    let asks = asked.lock().expect("lock").len();
    assert!(
        templates
            .at(&documents, id, 4, false)
            .expect("at")
            .items
            .is_empty()
    );
    assert_eq!(asked.lock().expect("lock").len(), asks);
    assert!(
        templates
            .at(&documents, id, 17, false)
            .expect("at")
            .items
            .is_empty()
    );
    // Not for other files.
    let (_other, docs, other) = open("A.txt", "so");
    assert!(
        templates
            .at(&docs, other, 2, false)
            .expect("at")
            .items
            .is_empty()
    );
    assert_eq!(
        templates.abbreviations(&documents, id).expect("words"),
        ["Sort", "sout", "soutm"]
    );
    templates.remove_plugin(&plugin());
    assert!(
        templates
            .abbreviations(&documents, id)
            .expect("words")
            .is_empty()
    );
}

#[test]
fn a_template_surrounds_what_is_selected() {
    let text = "class A {\n    void m() {\n        a();\n        if (b) {\n            c(${x});\n        }\n    }\n}\n";
    let (_dir, documents, id) = open("A.sample", text);
    let templates = Templates::default();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = Arc::clone(&asked);
    templates.set_caller(move |_, _, _, args| {
        seen.lock().expect("lock").push(args.clone());
        Ok(json!(["statement"]))
    });
    let mut wrap = template("ifs", "if ($CONDITION$) {\n\t$SELECTION$\n}");
    wrap.contexts = vec!["statement".into()];
    let mut parens = template("parens", "($SELECTION$)");
    parens.contexts = vec!["expression".into()];
    templates.add(super::TemplateSet {
        plugin: plugin(),
        implementation: Some("ctx".into()),
        extensions: vec![".sample".into()],
        filenames: Vec::new(),
        templates: vec![wrap, parens, template("so", "x")],
    });
    // Both statements, chosen with the blanks around them.
    let from = text.find("        a();").expect("a");
    let to = text.find("    }\n}").expect("end");
    let found = templates.surround(&documents, id, from, to).expect("found");
    assert_eq!((found.from, found.to), (from + 8, to - 1));
    assert_eq!(found.items.len(), 1);
    assert_eq!(
        found.items[0].snippet,
        "if (${1:}) {\n\ta();\n\tif (b) {\n\t    c($\\{x});\n\t}\n}${0}"
    );
    {
        let asked = asked.lock().expect("lock");
        assert_eq!(asked[0]["offset"], from + 8);
        assert_eq!(asked[0]["end"], to - 1);
    }
    // Nothing selected: the line. A blank one has nothing to surround.
    let line = templates
        .surround(&documents, id, from + 10, from + 10)
        .expect("line");
    assert_eq!((line.from, line.to), (from + 8, from + 12));
    let end = text.len();
    let blank = templates.surround(&documents, id, end, end).expect("blank");
    assert!(blank.items.is_empty());
    // One that surrounds is not typed.
    assert_eq!(
        templates.abbreviations(&documents, id).expect("words"),
        ["so"]
    );
}

#[test]
fn the_users_templates_come_first_and_replace_a_plugins() {
    let (_dir, documents, id) = open("A.sample", "so");
    let templates = Templates::default();
    templates.add(super::TemplateSet {
        plugin: plugin(),
        implementation: None,
        extensions: vec![".sample".into()],
        filenames: Vec::new(),
        templates: vec![template("sout", "plugin"), template("sort", "sort")],
    });
    templates.set_custom(|| {
        json!([
            {"abbreviation": "sout", "description": "Mine", "body": "mine($X$)", "extensions": [".Sample"]},
            {"abbreviation": "sob", "body": "broken $X", "extensions": [".sample"]},
            {"abbreviation": "soc", "body": "elsewhere", "extensions": [".other"]},
        ])
    });
    let found = templates.at(&documents, id, 2, false).expect("at");
    let items: Vec<_> = found
        .items
        .iter()
        .map(|i| {
            (
                i.abbreviation.as_str(),
                i.plugin.is_some(),
                i.snippet.as_str(),
            )
        })
        .collect();
    assert_eq!(
        items,
        [
            ("sout", false, "mine(${1:})${0}"),
            ("sort", true, "sort${0}")
        ]
    );
    assert_eq!(
        templates.abbreviations(&documents, id).expect("words"),
        ["sort", "sout"]
    );
}
