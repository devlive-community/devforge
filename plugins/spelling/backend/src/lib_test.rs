use super::*;

#[test]
fn findings_say_where_the_words_are() {
    let text = "// fine\n// é seperate seperate\n\nint a;\n// lenght\n";
    let words = unknown(Path::new("A.java"), text, &[]);
    let places: Vec<(u64, u64, u64)> = findings(text, &words)
        .iter()
        .map(|f| {
            let number = |key: &str| f[key].as_u64().expect("a number");
            (number("line"), number("column"), number("length"))
        })
        .collect();
    assert_eq!(places, [(2, 6, 8), (2, 15, 8), (5, 4, 6)]);
}

#[test]
fn the_users_words_are_right() {
    let text = "// Frobnicate the lenght";
    let own = ["frobnicate".to_string()];
    let found = unknown(Path::new("A.java"), text, &own);
    let shown: Vec<&str> = found.into_iter().map(|word| &text[word]).collect();
    assert_eq!(shown, ["lenght"]);
}

#[test]
fn fixes_keep_the_capital_and_end_with_keeping_the_word() {
    let found = fixes("Recieve");
    assert_eq!(found["fixes"][0]["id"], "use:Receive");
    let last = found["fixes"]
        .as_array()
        .and_then(|f| f.last())
        .expect("a fix");
    assert_eq!(last["id"], ADD);
}
