use super::*;

fn problems(text: &str) -> Vec<(&'static str, String)> {
    parse(text)
        .problems
        .iter()
        .map(|p| (p.key, p.span.of(text).to_string()))
        .collect()
}

#[test]
fn reads_directives_and_blocks() {
    let text = "user www; # me\nhttp {\n  map $a $b { default 0; \"~^x{2}\" 1; }\n  server { listen 80; location ~ \\.php$ { return 200 \"a;b {\"; } }\n}\n";
    let config = parse(text);
    assert_eq!(problems(text), []);
    let names: Vec<_> = config.directives.iter().map(|d| d.name.of(text)).collect();
    assert_eq!(names[..4], ["user", "http", "map", "default"]);
    let last = config.directives.len() - 1;
    assert_eq!(config.directives[last].args[1].of(text), "\"a;b {\"");
    let around: Vec<_> = config.around(text, last).collect();
    assert_eq!(around, ["location", "server", "http"]);
}

#[test]
fn right_files_have_no_problems() {
    for text in [
        "log_format main '$a'\n  '$b';\nupstream a { server b:1; server c; }",
        "if ($a ~* \"x|y\") { set $b 1; }\nset $c ${a}x;",
        "content_by_lua_block { if a then b = {} end }\nroot /a;",
        "types { text/html html; }\n",
        "add_header a\n  b;",
        "geo $x { default 0; 1.2.3.4/8 1; }",
    ] {
        assert_eq!(problems(text), [], "{text}");
    }
}

#[test]
fn says_what_is_missing() {
    for (text, key, at) in [
        ("server {\n root /a\n}", "nginx.no-semicolon", "/a"),
        ("root /a\nindex b;", "nginx.no-semicolon", "/a"),
        ("server { listen 80}", "nginx.no-semicolon", "80"),
        ("listen 80", "nginx.no-semicolon", "80"),
        ("server { listen 80;", "nginx.open-block", "server"),
        ("listen 80; }", "nginx.unexpected", "}"),
        ("location /;", "nginx.no-block", "location"),
        ("root \"/a;\n", "nginx.open-quote", "\""),
    ] {
        assert_eq!(problems(text)[0], (key, at.to_string()), "{text}");
    }
    assert_eq!(problems("root /a\nindex b;").len(), 1);
}
