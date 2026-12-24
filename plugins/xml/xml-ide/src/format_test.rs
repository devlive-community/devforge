use super::{Declined, format};

fn check(before: &str, after: &str) {
    assert_eq!(format(before, 4).as_deref(), Ok(after));
    assert_eq!(format(after, 4).as_deref(), Ok(after), "formatted again");
}

#[test]
fn elements_are_indented_and_text_is_kept() {
    check(
        "<?xml version=\"1.0\"?><a><b><c>x  y</c><d/></b>\n\n\n\n\n<e></e><f>\n </f></a >",
        "<?xml version=\"1.0\"?>\n<a>\n    <b>\n        <c>x  y</c>\n        <d/>\n    </b>\n\n\n    <e></e>\n    <f>\n </f>\n</a>\n",
    );
}

#[test]
fn an_element_with_text_among_its_elements_stays_as_it_is() {
    check(
        "<r>\n<p>One <b>two</b>\n<i><u>x</u></i> &amp;</p>\n<q><![CDATA[ <x> ]]></q></r>",
        "<r>\n    <p>One <b>two</b>\n<i><u>x</u></i> &amp;</p>\n    <q><![CDATA[ <x> ]]></q>\n</r>\n",
    );
    check(
        "<r><a xml:space=\"preserve\"> <b/> </a><text><t>1</t><t>2</t></text></r>",
        "<r>\n    <a xml:space=\"preserve\"> <b/> </a>\n    <text><t>1</t><t>2</t></text>\n</r>\n",
    );
}

#[test]
fn attributes_stay_on_their_lines() {
    check(
        "<project xmlns = \"m\"   a='1'\n  b=\"2\"\n    c=\"3\" ><x\n      y=\"1\"\n z=\"2\" /></project>",
        "<project xmlns=\"m\" a='1'\n         b=\"2\"\n         c=\"3\">\n    <x\n        y=\"1\"\n        z=\"2\" />\n</project>\n",
    );
}

#[test]
fn comments_keep_their_place() {
    check(
        "<!-- top -->\n<r> <!-- r -->\n<a/><!-- a -->\n\n<!-- two\n  lines -->\n<b><!-- none --></b>\n<c>\n<!-- only -->\n</c>\n</r>\n<!-- end -->",
        "<!-- top -->\n<r> <!-- r -->\n    <a/> <!-- a -->\n\n    <!-- two\n  lines -->\n    <b><!-- none --></b>\n    <c>\n        <!-- only -->\n    </c>\n</r>\n<!-- end -->\n",
    );
}

#[test]
fn line_endings_and_marks_are_kept() {
    assert_eq!(
        format(
            "\u{feff}<!DOCTYPE a [\r\n<!ENTITY x \"y\">]>\r\n<a>\r\n<b/></a>",
            2
        )
        .as_deref(),
        Ok("\u{feff}<!DOCTYPE a [\r\n<!ENTITY x \"y\">]>\r\n<a>\r\n  <b/>\r\n</a>\r\n")
    );
    assert_eq!(format("\n", 2).as_deref(), Ok("\n"));
}

#[test]
fn what_is_not_well_formed_is_left_alone() {
    for text in ["<a>", "<a></b>", "<a b=1/>", "<a/>text", "</a>", "<a"] {
        assert_eq!(format(text, 4), Err(Declined::SyntaxErrors), "{text}");
    }
}
