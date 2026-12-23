use super::{Structure, analyze};

fn keys(structure: &Structure) -> Vec<&str> {
    structure.diagnostics.iter().map(|d| d.key).collect()
}

fn styled<'a>(text: &'a str, structure: &Structure, style: &str) -> Vec<&'a str> {
    let found = structure.highlights.iter().find(|h| h.style == style);
    found.map_or_else(Vec::new, |h| {
        h.spans.chunks(2).map(|s| &text[s[0]..s[1]]).collect()
    })
}

const FILE: &str = "# build\n# it\nARG V=21\nFROM jdk:$V AS build\nRUN --mount=type=cache,target=/m \\\n  mvn \"-D=${V}x\"\n\nFROM jre\nCOPY --from=build a b\n";

#[test]
fn a_file_has_colors_folds_and_an_outline() {
    let structure = analyze(FILE);
    assert_eq!(keys(&structure), [""; 0]);
    assert_eq!(
        styled(FILE, &structure, "keyword"),
        ["ARG", "FROM", "AS", "RUN", "FROM", "COPY"]
    );
    assert_eq!(styled(FILE, &structure, "constant"), ["V", "V"]);
    assert_eq!(styled(FILE, &structure, "property"), ["--mount", "--from"]);
    assert_eq!(styled(FILE, &structure, "string"), ["\"-D=${", "}x\""]);
    let folds: Vec<_> = structure
        .folds
        .iter()
        .map(|f| f.of(FILE).lines().next().unwrap_or_default())
        .collect();
    assert_eq!(folds.len(), 4, "{folds:?}");
    let names: Vec<_> = structure.outline.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["ARG", "build", "jre"]);
    assert_eq!(structure.outline[1].detail.as_deref(), Some("jdk:$V"));
    assert_eq!(structure.outline[2].children[0].name, "COPY");
}

#[test]
fn mistakes_are_told() {
    let structure = analyze("RUN x\nFROM a AS s\nFORM b\nCOPY\nFROM b AS S\nRUN <<E\n");
    assert_eq!(
        keys(&structure),
        [
            "dockerfile.before-stage",
            "dockerfile.unknown-instruction",
            "dockerfile.no-arguments",
            "dockerfile.duplicate-stage",
            "dockerfile.open-heredoc",
        ]
    );
}
