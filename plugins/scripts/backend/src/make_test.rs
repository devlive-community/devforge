use super::*;

fn listed(text: &str) -> Vec<(String, usize, Option<String>)> {
    targets(text)
        .into_iter()
        .filter(|entry| entry.listed)
        .map(|entry| (entry.name, entry.line, entry.about))
        .collect()
}

#[test]
fn targets_are_read_with_what_is_said_of_them() {
    let text = "\
CC := gcc
URL = http://localhost:8080
.PHONY: all clean \\
  release

# Builds everything
all: main.o ## not this one
\t@echo building: all
test check: MODE = fast
test check: all
\tgo test ./...

main.o: main.c
\t$(CC) -c main.c
# Removes what was built
.PHONY: clean
clean::
\trm -f *.o
";
    let about = |text: &str| Some(text.to_string());
    assert_eq!(
        listed(text),
        [
            ("all".to_string(), 6, about("not this one")),
            ("test".into(), 9, None),
            ("check".into(), 9, None),
            ("clean".into(), 16, about("Removes what was built")),
        ]
    );
    let all: Vec<String> = targets(text).into_iter().map(|entry| entry.name).collect();
    assert!(
        all.contains(&"main.o".to_string()),
        "a file can still be asked for"
    );
}

#[test]
fn what_only_looks_like_a_rule_is_none() {
    let text = "\
%.o: %.c
\tcc
$(OUT)/x: y
.DEFAULT_GOAL := help
A ::= b
define NOTE
fake: rule
endef
ifeq ($(OS),Windows_NT)
endif
VALUE = $(shell echo a: b)
real:
";
    let names: Vec<String> = targets(text).into_iter().map(|entry| entry.name).collect();
    assert_eq!(names, ["real"]);
}

#[test]
fn a_target_declared_phony_is_listed_whatever_its_name() {
    let found = listed(".PHONY: docker/build v1.0\ndocker/build:\n\tdocker build .\nout/app:\n");
    assert_eq!(found, [("docker/build".to_string(), 1, None)]);
}
