use crate::model::{Block, Message, Request, Role};

use super::{redact, redact_request};

#[test]
fn secrets_are_replaced_and_counted() {
    let text = "\
aws = AKIAABCDEFGHIJKLMNOP
url = postgres://app:s3cr3t-pw@db.internal:5432/main
password: \"hunter2hunter2\"
token eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U
-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEA
-----END RSA PRIVATE KEY-----
ghp_abcdefghijklmnopqrstuvwxyz0123456789
DB_PASSWORD=letmein99
";
    let (clean, found) = redact(text);
    for secret in [
        "AKIAABCDEFGHIJKLMNOP",
        "s3cr3t-pw",
        "hunter2hunter2",
        "eyJhbGciOiJIUzI1NiJ9",
        "MIIEowIBAAKCAQEA",
        "ghp_abc",
    ] {
        assert!(!clean.contains(secret), "{secret} left in {clean}");
    }
    assert!(clean.contains("postgres://app:[REDACTED:connection-password]@db.internal"));
    assert!(clean.contains("password: \"[REDACTED:password]\""));
    assert_eq!(found["aws-access-key"], 1);
    assert_eq!(found["private-key"], 1);
    assert_eq!(found["jwt"], 1);
    assert_eq!(found["github-token"], 1);
}

#[test]
fn ordinary_code_is_left_alone() {
    let code = "let password = read_password();\nlet token = access_token(user);\nfn key(&self) -> &str { &self.key }\nhttps://example.com/a:b@c";
    let (clean, found) = redact(code);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(clean, code);
}

#[test]
fn requests_lose_secrets_in_what_the_user_sends() {
    let mut request = Request {
        system: vec![],
        messages: vec![
            Message::user("my key is AKIAABCDEFGHIJKLMNOP"),
            Message {
                role: Role::Assistant,
                content: vec![Block::text("AKIAABCDEFGHIJKLMNOP")],
            },
            Message {
                role: Role::User,
                content: vec![Block::ToolResult {
                    tool_use_id: "t".into(),
                    content: "API_KEY=abcdef123".into(),
                    is_error: false,
                    pictures: Vec::new(),
                }],
            },
        ],
        tools: vec![],
        max_tokens: 1,
        options: Default::default(),
    };
    let found = redact_request(&mut request);
    assert_eq!(found["aws-access-key"], 1);
    assert_eq!(found["password"], 1);
    assert_eq!(
        request.messages[0].text(),
        "my key is [REDACTED:aws-access-key]"
    );
    assert_eq!(
        request.messages[1].text(),
        "AKIAABCDEFGHIJKLMNOP",
        "the answer stays as it was"
    );
}
