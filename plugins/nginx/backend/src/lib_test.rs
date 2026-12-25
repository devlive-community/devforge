use super::*;

#[test]
fn leaves_the_files_of_others_alone() {
    let ours = |path: &str, text: &str| is_nginx(Path::new(path), text);
    assert!(ours("/etc/nginx/x.conf", ""));
    assert!(ours("/p/nginx.conf", ""));
    assert!(ours(
        "/p/deploy/default.conf",
        "server {\n  listen 80;\n}\n"
    ));
    assert!(ours("/p/a.conf", "location /a {\n"));
    assert!(!ours("/p/redis.conf", "bind 127.0.0.1\nport 6379\n"));
    assert!(!ours(
        "/p/application.conf",
        "akka {\n  http {\n    server.port = 1\n  }\n}\n"
    ));
    let args = json!({ "path": "/p/redis.conf", "text": "bind }", "offset": 1 });
    let structure = answer("analyze", args.clone()).expect("a structure");
    assert_eq!(structure["diagnostics"], json!([]));
    assert_eq!(
        answer("completion", args).expect("items"),
        json!({ "items": [] })
    );
}
