use super::*;

/// The place at the `|` of `text`, and the word there.
fn place(text: &str) -> Option<(Place, String)> {
    let offset = text.find('|').expect("a place");
    let text = text.replacen('|', "", 1);
    at(&text, offset, true).map(|at| (at.place, text[at.word].to_string()))
}

fn value(property: &str, word: &str) -> Option<(Place, String)> {
    Some((Place::Value(property.into()), word.into()))
}

#[test]
fn places_are_told_apart() {
    let property = |word: &str| Some((Place::Property, word.to_string()));
    assert_eq!(place("a { dis| }"), property("dis"));
    assert_eq!(place("a { color: red; ma|rgin"), property("margin"));
    assert_eq!(place("a { b { } --x| }"), property("--x"));
    assert_eq!(place("a { display: fl|"), value("display", "fl"));
    assert_eq!(place("a { width: calc(1px + va|"), value("width", "va"));
    assert_eq!(place("a { width: $ga|p"), value("width", "$gap"));
    assert_eq!(place("$gap: | "), value("$gap", ""));
    assert_eq!(place("a:ho|"), Some((Place::Selector, ":ho".into())));
    assert_eq!(
        place("a::be|fore {}"),
        Some((Place::Selector, "::before".into()))
    );
    assert_eq!(place("@me|"), Some((Place::Selector, "@me".into())));
    assert_eq!(
        place("@media scr|een {"),
        Some((Place::Rule, "screen".into()))
    );
    assert_eq!(place("/* } */ a { .in-#{$x} & { co|"), property("co"));
}

#[test]
fn comments_and_strings_have_no_places() {
    assert_eq!(place("a { /* co| */ }"), None);
    assert_eq!(place("a { // co|\n }"), None);
    assert_eq!(place("a { content: \"co|\" }"), None);
    assert_eq!(
        place("a { content: 'x\\'y'; co|"),
        Some((Place::Property, "co".into()))
    );
    assert_eq!(
        place("a { background: url(http://x/|"),
        value("background", "")
    );
}

#[test]
fn a_page_has_style_sheets_in_its_style_elements() {
    let page = "<b>a</b><style lang=\"scss\">\np {}</style><p>";
    let inside = page.find("p {").expect("rule");
    let (sheet_at, slashes) = sheet("vue", page, inside).expect("sheet");
    assert_eq!(&page[sheet_at], "\np {}");
    assert!(slashes);
    assert_eq!(sheet("html", page, 3), None);
    assert_eq!(sheet("html", page, page.len()), None);
}

#[test]
fn variables_are_found_where_they_are_declared() {
    let text = ":root { --gap: 1px } $w : 2; a:hover { color: var(--gap) } @m: 1;";
    assert_eq!(variables(text, false), ["--gap", "$w"]);
    assert_eq!(variables(text, true), ["--gap", "$w", "@m"]);
}
