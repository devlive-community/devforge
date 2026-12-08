use super::{bypasses, redact};

#[test]
fn hosts_on_the_no_proxy_list_bypass_the_proxy() {
    let list: Vec<String> = [
        "localhost",
        ".corp.example",
        "example.org",
        "10.0.0.1",
        "*.internal",
    ]
    .map(String::from)
    .to_vec();
    for host in [
        "localhost",
        "repo.corp.example",
        "corp.example",
        "example.org",
        "a.example.org",
        "10.0.0.1",
        "x.internal",
    ] {
        assert!(bypasses(host, &list), "{host}");
    }
    for host in [
        "example.com",
        "notexample.org",
        "10.0.0.10",
        "corp.example.com",
    ] {
        assert!(!bypasses(host, &list), "{host}");
    }
    assert!(bypasses("anything", &["*".to_string()]));
    assert!(!bypasses("anything", &[String::new(), ".".to_string()]));
    assert!(bypasses("[::1]", &["::1".to_string()]));
}

#[test]
fn passwords_are_left_out_of_proxy_addresses() {
    assert_eq!(redact("http://user:pw@proxy:8080"), "http://***@proxy:8080");
    assert_eq!(redact("socks5://proxy:1080"), "socks5://proxy:1080");
}
