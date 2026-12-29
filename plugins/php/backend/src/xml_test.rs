use super::*;

#[test]
fn an_answer_is_read() {
    let text = r#"<?xml version="1.0" encoding="iso-8859-1"?>
<response xmlns="urn:debugger_protocol_v1" command="run" status="break"><xdebug:message filename="file:///a%20b.php" lineno="5" exception="E"><![CDATA[a < b]]></xdebug:message><property name="$a&quot;&#62;" type="string" encoding="base64"><![CDATA[dMOkaA==]]></property></response>"#;
    let response = read(text).expect("response");
    assert_eq!(response.value("status"), "break");
    let message = response.child("message").expect("message");
    assert_eq!(
        (message.number("lineno"), message.text.as_str()),
        (Some(5), "a < b")
    );
    let property = response.child("property").expect("property");
    assert_eq!(property.value("name"), "$a\">");
    assert_eq!(property.content(), "täh");
    assert_eq!(read("<a><b>"), None);
}

#[test]
fn text_is_encoded_and_decoded() {
    for (text, code) in [
        ("", ""),
        ("a", "YQ=="),
        ("ab", "YWI="),
        ("abc", "YWJj"),
        ("ü$x", "w7wkeA=="),
    ] {
        assert_eq!(encoded(text), code);
        assert_eq!(decoded(code), text.as_bytes());
    }
}
