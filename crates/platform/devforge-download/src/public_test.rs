use super::*;

#[test]
fn only_addresses_of_the_internet_are_public() {
    for ip in [
        "1.1.1.1",
        "172.32.0.1",
        "100.128.0.1",
        "2606:4700::1111",
        "::ffff:8.8.8.8",
    ] {
        assert!(is_public(ip.parse().expect(ip)), "{ip}");
    }
    for ip in [
        "0.0.0.0",
        "10.0.0.1",
        "127.0.0.1",
        "127.9.9.9",
        "169.254.169.254",
        "172.16.0.1",
        "192.168.1.1",
        "100.100.100.200",
        "168.63.129.16",
        "198.18.0.1",
        "224.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "fe80::1",
        "fc00::1",
        "fd00:ec2::254",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "64:ff9b::a9fe:a9fe",
        "2002:7f00:1::",
        "2001:db8::1",
    ] {
        assert!(!is_public(ip.parse().expect(ip)), "{ip}");
    }
    assert!(may_be("198.18.0.7".parse().expect("stand-in")));
    assert!(!may_be("192.168.0.7".parse().expect("private")));
}

#[test]
fn hosts_that_are_private_by_name_are_refused() {
    for url in [
        "http://localhost:8080/",
        "http://a.localhost/",
        "http://LOCALHOST./",
        "http://[::1]/",
        "http://127.0.0.1/",
        "http://user@10.0.0.1/",
        "http://metadata.google.internal/",
        "http://printer.local/",
        "http://169.254.169.254/latest/meta-data/",
    ] {
        let error = check_host(&url.parse().expect(url)).expect_err(url);
        assert_eq!(error.code(), "download.address-private", "{url}");
    }
    for url in [
        "https://example.com/",
        "https://notlocalhost.com/",
        "http://1.1.1.1/",
    ] {
        check_host(&url.parse().expect(url)).expect(url);
    }
}

#[test]
fn a_redirect_leads_to_addresses_of_the_web() {
    let base = "https://a.example/docs/page?x=1".parse().expect("base");
    for (location, address) in [
        ("http://b.example/c#d", Some("http://b.example/c")),
        ("//b.example/c", Some("https://b.example/c")),
        ("/c?d=e:f", Some("https://a.example/c?d=e:f")),
        ("c", Some("https://a.example/docs/c")),
        ("?y=2", Some("https://a.example/docs/page?y=2")),
        ("file:///etc/passwd", None),
    ] {
        assert_eq!(led_to(&base, location).as_deref(), address, "{location}");
    }
}
