use std::path::Path;
use std::sync::Arc;

use crate::schema::File;
use crate::service::problems;

const SHOP: &str = r###"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns="urn:shop" targetNamespace="urn:shop" elementFormDefault="qualified">
  <xs:include schemaLocation="types.xsd"/>
  <xs:element name="shop"><xs:complexType>
    <xs:sequence>
      <xs:element name="name" type="xs:string"/>
      <xs:element name="open" type="xs:boolean" minOccurs="0"/>
      <xs:element ref="item" minOccurs="1" maxOccurs="unbounded"/>
      <xs:any namespace="##other" processContents="lax" minOccurs="0"/>
    </xs:sequence>
    <xs:attribute name="city" type="Size" use="required"/>
  </xs:complexType></xs:element>
  <xs:element name="item" abstract="true" type="Item"/>
  <xs:element name="book" substitutionGroup="item"/>
  <xs:element name="toy" substitutionGroup="item"><xs:complexType><xs:complexContent>
    <xs:extension base="Item"><xs:all><xs:element name="age" type="xs:int"/><xs:element name="big" type="xs:string" minOccurs="0"/></xs:all></xs:extension>
  </xs:complexContent></xs:complexType></xs:element>
</xs:schema>"###;
const TYPES: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:simpleType name="Size"><xs:restriction base="xs:string"><xs:enumeration value="S"/><xs:enumeration value="L"/></xs:restriction></xs:simpleType>
  <xs:complexType name="Item"><xs:attributeGroup ref="common"/></xs:complexType>
  <xs:attributeGroup name="common"><xs:attribute name="price" type="xs:decimal"/></xs:attributeGroup>
</xs:schema>"#;

fn found(body: &str) -> Vec<String> {
    let files = [("shop.xsd", SHOP), ("types.xsd", TYPES)];
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| Arc::new(File::new(&Path::new("/p/xsd").join(name), text)))
        .collect();
    let text = body.replace("<shop", "<shop xmlns='urn:shop'");
    let all = problems(&files, Path::new("/p/shop.xml"), &text);
    all.iter()
        .map(|d| {
            let expected = d.params.get("expected").and_then(|e| e.as_str());
            let key = d.key.trim_start_matches("xml.schema.");
            format!(
                "{key} {} {}",
                &text[d.start..d.end],
                expected.unwrap_or("-")
            )
        })
        .collect()
}

#[test]
fn a_document_that_fits_has_no_problems() {
    let none = Vec::<String>::new();
    assert_eq!(
        found(
            "<shop city='S'><name>x</name><book price='1.5'/><toy><big/><age>3</age></toy></shop>"
        ),
        none
    );
    assert_eq!(
        found(
            "<shop city='${size}'><name/><open>true</open><book/><o:x xmlns:o='urn:o' y='1'/></shop>"
        ),
        none
    );
    // Another vocabulary is nobody's business.
    assert_eq!(found("<other><shoe/></other>"), none);
}

#[test]
fn what_does_not_fit_is_told_where_it_is() {
    assert_eq!(
        found("<shop size='1'><name>x</name></shop>"),
        [
            "unknown-attribute size -",
            "missing-attribute shop -",
            "incomplete shop open, book, toy"
        ]
    );
    assert_eq!(
        found("<shop city='M'><name>x</name><book price='much'/>words</shop>"),
        ["value M S, L", "text words -", "number much -"]
    );
    assert_eq!(
        found("<shop city='S'><open>maybe</open><book/></shop>"),
        ["misplaced open name", "value maybe true, false"]
    );
    assert_eq!(
        found("<shop city='S'><name/><book/><name/></shop>"),
        ["misplaced name book, toy"]
    );
    assert_eq!(
        found("<shop city='S'><name/><toy><age>1</age><age>2</age></toy></shop>"),
        ["misplaced age big"]
    );
    assert_eq!(
        found("<shop city='S'><name/><book><x/></book></shop>"),
        ["not-allowed x -"]
    );
}
