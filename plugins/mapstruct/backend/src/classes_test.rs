use serde_json::json;

use super::{Classes, Lookup, Properties, Type};

/// A car with an owner, and what it is mapped to.
pub(crate) fn types() -> Vec<Type> {
    let field = |name: &str, ty: &str, start: usize| json!({ "name": name, "type": ty, "start": start, "end": start + name.len() });
    serde_json::from_value(json!([
        { "name": "app.Car", "path": "/p/Car.java",
          "fields": [field("make", "java.lang.String", 10), field("owner", "app.Owner", 20)],
          "methods": [{ "name": "getSeatCount", "returnType": "int", "start": 60, "end": 72 }] },
        { "name": "app.Owner", "path": "/p/Owner.java", "supertypes": ["lib.Person"],
          "fields": [field("email", "java.lang.String", 5)] },
        { "name": "app.CarDto", "path": "/p/CarDto.java", "supertypes": ["java.lang.Object"],
          "fields": [field("brand", "java.lang.String", 7)],
          "methods": [
              { "name": "setSeats", "returnType": "void", "parameters": [{ "type": "int" }], "start": 30, "end": 38 },
              { "name": "color", "returnType": "app.CarDto", "parameters": [{ "type": "app.Owner" }] } ] },
    ]))
    .expect("types")
}

#[test]
fn properties_are_fields_accessors_and_fluent_setters() {
    let classes = Classes::new(|name| types().into_iter().find(|t| t.name == name));
    let target = |class: &str, name: &str| match classes.property(class, name) {
        Lookup::Found { target, .. } => target.unwrap_or_default(),
        other => format!("{other:?}"),
    };
    assert_eq!(target("app.Car", "seatCount"), "int");
    assert_eq!(target("app.CarDto", "seats"), "int");
    assert_eq!(target("app.CarDto", "color"), "app.Owner");
    assert_eq!(target("app.CarDto", "make"), "Missing");
    assert_eq!(
        target("app.Owner", "name"),
        "Unknown",
        "a library's class may have it"
    );
    assert_eq!(target("java.util.Map", "key"), "Unknown");
    assert_eq!(classes.names("app.CarDto"), ["brand", "seats"]);
}
