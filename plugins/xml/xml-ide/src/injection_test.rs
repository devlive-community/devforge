use super::Injector;

fn injected(text: &str, patterns: &[&str]) -> Vec<String> {
    let injectors: Vec<Injector> = patterns
        .iter()
        .map(|pattern| Injector {
            language: "sql".into(),
            place: "element".into(),
            pattern: Some(pattern.to_string()),
        })
        .collect();
    crate::analyze_with(text, &injectors)
        .injections
        .into_iter()
        .map(|i| {
            let pieces: Vec<&str> = i.pieces.iter().map(|p| &text[p.start..p.end]).collect();
            pieces.join("|")
        })
        .collect()
}

#[test]
fn elements_of_a_root_hold_the_language() {
    let text = "<mapper><select id=\"a\">select *<if test=\"x\"  >and x</if><!-- c --> y &lt; 1<![CDATA[ and z < 2]]></select><cache/></mapper>";
    assert_eq!(
        injected(text, &["mapper/select"]),
        ["select *|and x| y | 1| and z < 2"]
    );
    assert!(injected(text, &["other/select"]).is_empty());
    assert!(injected(text, &["mapper/cache"]).is_empty());
}

#[test]
fn an_element_injected_itself_is_apart_from_the_one_around_it() {
    let text = "<mapper><insert>insert <selectKey>select 1</selectKey>into t</insert></mapper>";
    assert_eq!(
        injected(text, &["mapper/insert", "mapper/selectKey"]),
        ["insert |into t", "select 1"]
    );
}

#[test]
fn an_element_being_typed_is_read_as_far_as_it_goes() {
    assert_eq!(
        injected("<mapper><select>select * from <", &["mapper/select"]).len(),
        1
    );
}
