use std::path::Path;

use devforge_base::Result;
use serde_json::{Value, json};

use super::{Host, answer, check};
use crate::classes::{Type, tests::types};

const JAVA: &str = r#"@Mapper interface Cars {
    @Mapping(target = "seats", source = "seatCount")
    @Mapping(target = "colour", source = "car.mke")
    @Mapping(target = "brand", source = "maker")
    @Mapping(target = "color", source = "owner.name")
    CarDto toDto(Car car);
    @Mapping(target = "make", source = "")
    void update(@MappingTarget Car car, CarDto dto);
}
"#;

/// The Java plugin, with the mapper of [`JAVA`].
struct Fake;

impl Host for Fake {
    fn types(&self, method: &str, args: Value) -> Result<Vec<Type>> {
        if method == "types" {
            let wanted = |t: &Type| args["names"][0] == json!(t.name);
            return Ok(types().into_iter().filter(wanted).collect());
        }
        Ok(serde_json::from_value(json!([{
            "name": "app.Cars", "path": "/p/Cars.java",
            "methods": [
                { "name": "toDto", "start": JAVA.find("toDto"), "returnType": "app.CarDto",
                  "parameters": [{ "name": "car", "type": "app.Car" }] },
                { "name": "update", "start": JAVA.find("update"), "returnType": "void",
                  "parameters": [
                      { "name": "car", "type": "app.Car",
                        "annotations": [{ "name": "org.mapstruct.MappingTarget" }] },
                      { "name": "dto", "type": "app.CarDto" } ] },
            ],
        }]))
        .expect("types"))
    }
}

#[test]
fn properties_the_classes_do_not_have_are_found() {
    let found = check(Path::new("/p/Cars.java"), JAVA, &Fake).expect("check");
    let found: Vec<Value> = found["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| json!([f["line"], f["column"], f["key"], f["params"]]))
        .collect();
    assert_eq!(
        found,
        [
            json!([3, 24, "mapping.unknown-target", { "name": "colour", "type": "CarDto" }]),
            json!([3, 47, "mapping.unknown-property", { "name": "mke", "type": "Car" }]),
            json!([4, 42, "mapping.unknown-source", { "name": "maker", "type": null }]),
        ]
    );
}

#[test]
fn paths_are_completed_and_followed() {
    let ask = |method: &str, offset: usize| {
        let args = json!({ "path": "/p/Cars.java", "text": JAVA, "offset": offset });
        answer(method, args, &Fake).expect(method)
    };
    let labels = |offset: usize| -> Vec<String> {
        ask("completion", offset)["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|i| i["label"].as_str().expect("label").to_string())
            .collect()
    };
    let at = |text: &str| JAVA.find(text).expect("in the text");
    assert_eq!(labels(at("colour")), ["brand", "seats"]);
    assert_eq!(labels(at("maker")), ["make", "owner", "seatCount", "car"]);
    assert_eq!(labels(at("mke")), ["make", "owner", "seatCount"]);
    assert_eq!(labels(at("name\"")), ["email"]);
    // The updated parameter is the target, the other the source.
    let empty = at("source = \"\"") + "source = \"".len();
    assert_eq!(labels(empty), ["brand", "seats", "dto"]);
    assert_eq!(labels(at("CarDto toDto")), Vec::<String>::new());

    assert_eq!(
        ask("definition", at("seatCount") + 2),
        json!([{ "path": "/p/Car.java", "start": 60, "end": 72 }])
    );
    assert_eq!(
        ask("definition", at("owner.name") + 1),
        json!([{ "path": "/p/Car.java", "start": 20, "end": 25 }])
    );
    assert_eq!(ask("definition", at("colour")), json!([]));
}
