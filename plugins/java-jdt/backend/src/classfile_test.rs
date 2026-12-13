use super::uri_of;

#[test]
fn a_path_gives_back_the_servers_uri() {
    let uri = "jdt://contents/rt.jar/java.util/LinkedHashMap.class?=demo/%5C/jdk";
    let encoded: String = uri
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let path = format!("jdt:///{encoded}/LinkedHashMap.java");
    assert_eq!(uri_of(&path).as_deref(), Some(uri));
    assert_eq!(uri_of("jdt:///%ZZ/A.java"), None);
    assert_eq!(uri_of("file:///a/A.java"), None);
    assert_eq!(
        uri_of("jdt:///file%3A%2F%2Fx/A.java"),
        None,
        "only the server's own URIs"
    );
}
