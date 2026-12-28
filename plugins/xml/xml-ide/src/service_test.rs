use std::path::Path;
use std::sync::Arc;

use super::{complete, definition, hover};
use crate::schema::File;

const XSD: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:t="urn:t" targetNamespace="urn:t" elementFormDefault="qualified">
  <xs:element name="job" type="t:Job"/>
  <xs:complexType name="Job">
    <xs:annotation><xs:documentation>What
      to run.</xs:documentation></xs:annotation>
    <xs:sequence>
      <xs:element name="step" type="t:Step" maxOccurs="2"/>
      <xs:element name="done" type="xs:boolean"/>
    </xs:sequence>
    <xs:attribute name="kind" type="t:Kind" use="required"/>
    <xs:attribute name="note"/>
  </xs:complexType>
  <xs:complexType name="Step"><xs:attribute name="run" use="required"/></xs:complexType>
  <xs:simpleType name="Kind"><xs:restriction base="xs:string"><xs:enumeration value="fast"/><xs:enumeration value="slow"/></xs:restriction></xs:simpleType>
</xs:schema>"#;

fn files() -> Vec<Arc<File>> {
    vec![Arc::new(File::new(Path::new("/p/t.xsd"), XSD))]
}

/// What is offered at `|`: the text each leaves.
fn offered(text: &str) -> Vec<String> {
    let at = text.find('|').expect("a cursor");
    let text = text.replace('|', "");
    let items = complete(&files(), Path::new("/p/a.xml"), &text, at);
    let place = |item: &serde_json::Value, name: &str| {
        usize::try_from(item[name].as_u64().expect("offset")).expect("fits")
    };
    items
        .iter()
        .map(|item| {
            let (start, end) = (place(item, "start"), place(item, "end"));
            let insert = item["insert"].as_str().expect("text");
            format!(
                "{}[{insert}]{}",
                &text[start.saturating_sub(1)..start],
                &text[end..]
            )
        })
        .collect()
}

#[test]
fn elements_are_offered_in_the_order_the_schema_asks_for() {
    assert_eq!(offered("<job xmlns='urn:t'><|"), ["<[step run=\"${1}\"/>]"]);
    assert_eq!(
        offered("<job xmlns='urn:t'><step run='1'/><s|\n</job>"),
        [
            "<[step run=\"${1}\"/>]\n</job>",
            "<[done>${1}</done>]\n</job>"
        ]
    );
    assert_eq!(
        offered("<j:job xmlns:j='urn:t'><j:step/><j:step/><|"),
        ["<[j:done>${1}</j:done>]"]
    );
    assert_eq!(
        offered("<job xmlns='urn:t'><st| run=''/>"),
        ["<[step] run=''/>"]
    );
    assert_eq!(offered("<job xmlns='urn:t'><step></|"), ["/[step>]"]);
    assert!(offered("<job xmlns='urn:x'><|").is_empty());
    assert!(offered("<job xmlns='urn:t'><!-- <|").is_empty());
}

#[test]
fn where_any_element_may_be_those_of_other_schemas_are_offered() {
    let box_of = r###"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:b">
      <xs:element name="box"><xs:complexType><xs:sequence>
        <xs:any namespace="##other" maxOccurs="unbounded"/>
      </xs:sequence></xs:complexType></xs:element></xs:schema>"###;
    let mut files = files();
    files.push(Arc::new(File::new(Path::new("/p/b.xsd"), box_of)));
    let labels = |text: &str| {
        let items = complete(&files, Path::new("/p/a.xml"), text, text.len());
        let labels = items.iter().filter_map(|i| i["label"].as_str());
        labels.map(str::to_string).collect::<Vec<_>>()
    };
    assert_eq!(labels("<box xmlns='urn:b' xmlns:t='urn:t'><t:"), ["t:job"]);
    assert!(labels("<box xmlns='urn:b'><").is_empty());
}

#[test]
fn attributes_and_values_are_offered() {
    assert_eq!(
        offered("<job xmlns='urn:t' |>"),
        [" [kind=\"${1}\"]>", " [note=\"${1}\"]>"]
    );
    assert_eq!(
        offered("<job xmlns='urn:t' n| kind='fast'>"),
        [" [note=\"${1}\"] kind='fast'>"]
    );
    assert_eq!(
        offered("<job xmlns='urn:t' kind=\"f|x\">"),
        ["\"[fast]\">", "\"[slow]\">"]
    );
    assert_eq!(
        offered("<job xmlns='urn:t'><done>|</done>"),
        [">[true]</done>", ">[false]</done>"]
    );
}

#[test]
fn names_lead_to_the_schema_and_say_what_they_are() {
    let files = files();
    let document = "<job xmlns='urn:t' kind='slow'><step run='1'/></job>";
    let path = Path::new("/p/a.xml");
    let lead = |path: &Path, text: &str, at: &str| {
        let at = text.find(at).expect("in the text") + 1;
        let (to, span) = definition(&files, path, text, at)?;
        assert_eq!(to, Path::new("/p/t.xsd"));
        let line = XSD[..span.start].rsplit('\n').next().unwrap_or_default();
        Some(format!("{}{}", line.trim(), &XSD[span.start..span.end]))
    };
    let to = |at: &str| lead(path, document, at);
    assert_eq!(to("job").as_deref(), Some("<xs:element name=\"job"));
    assert_eq!(to("step").as_deref(), Some("<xs:element name=\"step"));
    assert_eq!(to("/job").as_deref(), Some("<xs:element name=\"job"));
    assert_eq!(to("kind").as_deref(), Some("<xs:attribute name=\"kind"));
    assert!(to("slow").is_some_and(|line| line.ends_with("value=\"slow")));
    assert_eq!(to("urn:t"), None);
    let own = Path::new("/p/t.xsd");
    assert_eq!(
        lead(own, XSD, "t:Step").as_deref(),
        Some("<xs:complexType name=\"Step")
    );
    let said = |at: &str| {
        let at = document.find(at).expect("in the text");
        hover(&files, path, document, at).map(|(said, _)| said)
    };
    assert_eq!(said("job").as_deref(), Some("**job**\n\nWhat to run."));
    assert_eq!(said("kind").as_deref(), Some("**kind**\n\n`fast`, `slow`"));
}
