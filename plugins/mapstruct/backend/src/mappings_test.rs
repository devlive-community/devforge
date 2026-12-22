use super::{Side, names, paths};

#[test]
fn the_paths_of_mappings_are_read_wherever_they_are() {
    let text = r#"
// @Mapping(target = "commented")
@Mapper(uses = Other.class)
interface Cars {
    @Mapping(target = "seats", source = "car.seatCount", defaultValue = "4")
    @org.mapstruct.Mapping(source = "make", target = "brand", qualifiedByName = "x")
    @Mappings({
        @Mapping(target = "a" + B, ignore = true),
        @Mapping(expression = "java(f(\"target\"))", target = "id")
    })
    Dto toDto(Car car);
    void Mapping(String target);
    @Mapping(target = "open
}
"#;
    let found: Vec<(Side, &str)> = paths(text)
        .iter()
        .map(|p| (p.side, &text[p.start..p.end]))
        .collect();
    assert_eq!(
        found,
        [
            (Side::Target, "seats"),
            (Side::Source, "car.seatCount"),
            (Side::Source, "make"),
            (Side::Target, "brand"),
            (Side::Target, "id"),
            (Side::Target, "open"),
        ]
    );
}

#[test]
fn a_path_is_names_between_dots() {
    let text = "x car.owner. y";
    let found: Vec<&str> = names(text, 2, 12)
        .into_iter()
        .map(|(a, b)| &text[a..b])
        .collect();
    assert_eq!(found, ["car", "owner", ""]);
}
