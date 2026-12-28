use super::*;

fn rules() -> Rules {
    Rules {
        secrets: true,
        ..Rules::default()
    }
}

fn keys(rules: &Rules, message: &str) -> Vec<String> {
    let found = message_problems(rules, message).expect("problems");
    let key = |p: &Value| p["key"].as_str().unwrap_or_default().to_string();
    found.iter().map(key).collect()
}

#[test]
fn messages_are_checked_as_the_user_wants() {
    let conventional = Rules {
        conventional: true,
        subject: 20,
        ..rules()
    };
    assert!(
        keys(
            &conventional,
            "feat(git): add it\n\nA long body line is fine."
        )
        .is_empty()
    );
    assert!(keys(&conventional, "Merge branch 'a' into a much longer name").is_empty());
    assert_eq!(
        keys(&conventional, "Add the thing that was missing"),
        ["review.message.conventional", "review.message.long"]
    );
    let pattern = |source: &str| Rules {
        pattern: Some(source.into()),
        ..rules()
    };
    assert!(keys(&pattern(r"^ABC-\d+ "), "ABC-12 fix").is_empty());
    assert_eq!(
        keys(&pattern(r"^ABC-\d+ "), "fix"),
        ["review.message.pattern"]
    );
    let error = message_problems(&pattern("("), "x").expect_err("no pattern");
    assert_eq!(error.code(), "git.message-pattern-invalid");
}

#[test]
fn settings_make_the_rules() {
    let values = [
        Some(json!("conventional")),
        Some(json!("^x")),
        Some(json!(72)),
        None,
    ];
    let expected = Rules {
        conventional: true,
        subject: 72,
        ..rules()
    };
    assert_eq!(Rules::from_values(values), expected);
}

// The samples are put together here, so that no scanner takes this file for a leak.
#[test]
fn keys_and_tokens_are_known() {
    let letters = "a1B2c3D4e5F6g7H8i9J0";
    for (kind, line) in [
        ("aws", format!("id = {}{}", "AKIA", "ABCDEFGHIJ234567")),
        ("github", format!("{}{letters}{letters}", "ghp_")),
        ("gitlab", format!("{}{letters}", "glpat-")),
        ("ai", format!("{}{letters}", "sk-ant-")),
        (
            "private-key",
            format!("-----BEGIN {} KEY-----", "RSA PRIVATE"),
        ),
        ("named", format!("db.password = \"{letters}\"")),
        ("named", format!("\"apiKey\": '{letters}'")),
    ] {
        assert_eq!(secret_in(&line), Some(kind), "{line}");
    }
    for line in [
        "password = \"${DB_PASSWORD_1234567}\"".to_string(),
        "token: 'your-token-goes-here-1'".to_string(),
        "secret = \"review.secret.private\"".to_string(),
        format!("token = \"{letters}\" # gitleaks:allow"),
    ] {
        assert_eq!(secret_in(&line), None, "{line}");
    }
    assert!(secret_file("app/.env") && secret_file(".env.production"));
    assert!(!secret_file(".env.example") && !secret_file("a/environment.ts"));
}

#[test]
fn only_what_the_commit_adds_is_looked_at() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    let secret = |name: &str| format!("{name} = \"a1B2c3D4e5F6g7H8i9J0\"\n");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(root.join("a b.txt"), secret("old_token") + "one\n").expect("a");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "first"]);
    let text = secret("old_token") + "one\n-- two\n" + &secret("token");
    std::fs::write(root.join("a b.txt"), text).expect("a");
    std::fs::write(root.join("new.txt"), "x\n".to_string() + &secret("secret")).expect("new");
    std::fs::write(root.join(".env"), "A=1\n").expect("env");
    std::fs::write(root.join("other.txt"), secret("secret")).expect("other");
    let args = CommitArgs {
        message: "x".into(),
        paths: vec!["a b.txt".into(), "new.txt".into(), ".env".into()],
        ..CommitArgs::default()
    };
    let found = review(&git, root, &args, &rules()).expect("review");
    assert_eq!(
        found["secrets"],
        json!([
            { "path": ".env", "line": null, "kind": "file" },
            { "path": "a b.txt", "line": 4, "kind": "named" },
            { "path": "new.txt", "line": 2, "kind": "named" },
        ])
    );
    let off = review(&git, root, &args, &Rules::default()).expect("review");
    assert_eq!(off["secrets"], json!([]));

    assert_eq!(template(&git, root), "");
    std::fs::write(root.join("message.txt"), "feat: \n\n# Why?\nRefs: \n").expect("template");
    run(&["config", "commit.template", "message.txt"]);
    assert_eq!(template(&git, root), "feat: \n\nRefs:");
}
