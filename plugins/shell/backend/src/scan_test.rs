use super::*;

fn problems(text: &str) -> Vec<(String, String)> {
    scan(text)
        .problems
        .iter()
        .map(|p| (p.span.of(text).to_string(), p.name.clone()))
        .collect()
}

fn declared(text: &str, what: What) -> Vec<String> {
    scan(text)
        .names
        .iter()
        .filter(|n| n.declares && n.what == what)
        .map(|n| n.span.of(text).to_string())
        .collect()
}

#[test]
fn right_scripts_have_no_problems() {
    for text in [
        "if [ -f a ]; then echo yes; elif true; then :; else echo no; fi\n",
        "for f in *.txt; do echo \"$f\"; done",
        "for ((i = 0; i < 3; i++)); do echo $i; done",
        "for ((i = 0; i < 3; i++)) { echo $i; }",
        "while read -r line; do echo \"$line\"; done < <(ls)",
        "case \"$1\" in\n  a|b) echo ab ;;\n  (c) echo c;;\n  *) echo other\nesac",
        "case $x in a) if true; then echo; fi ;; esac",
        "f() {\n  local a=1\n}\nfunction g { echo; }\n",
        "x=$(case a in a) echo b;; esac)",
        "echo \"$(echo \"a ) b\")\" `date` $((1 + (2 * 3)))",
        "arr=(a \"b c\" # note\n  d)\necho \"${arr[@]}\" ${#arr[@]} ${x:-\"a}b\"}",
        "[[ $a == b* && ( -f x || $c =~ ^(a|b)$ ) ]] && echo yes",
        "cat <<EOF\nif it's $HOME (\nEOF\n",
        "cat <<-'E' | sort\n\tit's\n\tE\necho",
        "( cd /tmp; ls )\n{ echo a; } 2>&1 | cat",
        "echo if then fi done } # it's\n",
        "echo a#b $'it\\'s' \\\n  more",
        "test \"$a\" = '(' ; echo ok",
        "shopt -s extglob; rm !(a|b)",
        "a && { b; } || c &\nwait",
        "((x++))\nif ((x > 1)); then echo; fi",
        "echo \"${a//\\\"/x}\" >&2 2>/dev/null &>log",
        "",
    ] {
        assert_eq!(problems(text), [], "{text}");
    }
}

#[test]
fn says_what_is_left_open() {
    for (text, at, name) in [
        ("if true; then echo", "if", "fi"),
        ("while true; do echo", "while", "done"),
        ("case a in a) echo;;", "case", "esac"),
        ("f() {\n echo", "{", "}"),
        ("echo $(ls", "$(", ")"),
        ("echo ${a", "${", "}"),
        ("echo \"abc", "\"", "\""),
        ("echo 'abc", "'", "'"),
        ("cat <<EOF\nabc", "<<EOF", "EOF"),
        ("[[ -f a", "[[", "]]"),
        ("echo a; fi", "fi", "fi"),
        ("echo a; done", "done", "done"),
        ("then echo", "then", "then"),
    ] {
        assert_eq!(problems(text), [(at.into(), name.into())], "{text}");
    }
}

#[test]
fn finds_variables_and_functions() {
    let text = "export A=1 B\nread -r c d\nfor e in 1 2; do :; done\nF+=x G[1]=y cmd\nprintf -v h %s\n: ${I:=1}\ngetopts ab: j\n";
    assert_eq!(
        declared(text, What::Variable),
        ["A", "B", "c", "d", "e", "F", "G", "h", "I", "j"]
    );
    let text = "one() { :; }\nfunction two { three () ( : ); }\none\n";
    assert_eq!(declared(text, What::Function), ["one", "two", "three"]);
    let script = scan(text);
    let whole: Vec<_> = script.functions.iter().map(|f| f.whole.of(text)).collect();
    assert_eq!(
        whole,
        [
            "one() { :; }",
            "function two { three () ( : ); }",
            "three () ( : )"
        ]
    );
    // An argument with a `=` is none.
    assert!(declared("dd if=a of=b", What::Variable).is_empty());
}

#[test]
fn any_text_is_read() {
    let text = "f() { case \"$a\" in x|y) echo `ls \"$(cat <<E\n$b é\nE\n)\"`;; esac; } ((1+2)) [[ a ]] ${x:-$(y)} 'é' (a)";
    for (start, _) in text.char_indices() {
        for (end, _) in text.char_indices().filter(|(end, _)| *end >= start) {
            let part = &text[start..end];
            for (_, span) in scan(part).pieces {
                assert!(!span.of(part).is_empty());
            }
        }
    }
    scan(&"$(".repeat(5000));
    scan(&"`".repeat(5001));
    scan(&"${a:-".repeat(300));
}
