use super::*;

#[test]
fn words_come_with_their_endings_and_beginnings() {
    let words = "4\ncreate/XKVNGADS\ncarry/ZRSDG\nplay/S\nLondon/M\n";
    let all = expand(words, AFFIXES);
    for word in [
        "create",
        "creating",
        "created",
        "creates",
        "recreated",
        "carries",
        "plays",
        "london's",
    ] {
        assert!(all.contains(word), "{word}");
    }
    for word in ["createing", "carrys", "playing"] {
        assert!(!all.contains(word), "{word}");
    }
}

#[test]
fn the_dictionary_knows_common_and_technical_words() {
    for word in [
        "the",
        "receive",
        "separately",
        "doesn't",
        "classpath",
        "deserialize",
        "java",
    ] {
        assert!(has(word), "{word}");
    }
    for word in [
        "behaviour",
        "recognised",
        "organisation",
        "centred",
        "signalling",
    ] {
        assert!(has(word), "{word}");
    }
    for word in ["recieve", "seperate", "teh", "lenght"] {
        assert!(!has(word), "{word}");
    }
}

#[test]
fn near_words_are_suggested() {
    assert_eq!(
        suggestions("recieve").first().map(String::as_str),
        Some("receive")
    );
    assert!(suggestions("lenght").contains(&"length".to_string()));
    assert!(suggestions("seperate").contains(&"separate".to_string()));
    assert!(suggestions("xqzvkwpj").is_empty());
}
