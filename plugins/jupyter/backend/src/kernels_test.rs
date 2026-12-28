use super::*;

fn kernel(id: &str, language: &str, ready: bool, preferred: bool) -> Kernel {
    Kernel {
        id: id.into(),
        spec: id.into(),
        language: language.into(),
        ready,
        preferred,
        ..Kernel::default()
    }
}

#[test]
fn a_notebook_gets_the_kernel_that_fits() {
    let all = [
        kernel("a", "python", false, false),
        kernel("b", "python", true, false),
        kernel("ir", "r", true, false),
    ];
    let id = |found: Option<&Kernel>| found.map(|kernel| kernel.id.clone()).unwrap_or_default();
    assert_eq!(id(choose(&all, "", "python3")), "b");
    assert_eq!(
        id(choose(&all[..1], "python", "")),
        "a",
        "one that can be made ready"
    );
    assert_eq!(id(choose(&all, "R", "gone")), "ir");
    assert_eq!(id(choose(&all, "julia", "julia-1.9")), "");
    let mut own = all.to_vec();
    own.insert(1, kernel("venv", "python", false, true));
    assert_eq!(
        id(choose(&own, "python", "")),
        "venv",
        "the project's own, not another"
    );
}

#[test]
fn kernels_jupyter_was_told_about_are_found() {
    let dir = tempfile::tempdir().expect("dir");
    let put = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        std::fs::write(path, text).expect("written");
    };
    let r = r#"{"argv": ["R", "-f", "{resource_dir}/a.R", "{connection_file}"], "display_name": "R", "language": "R", "env": {"A": "1"}}"#;
    put("one/kernels/ir/kernel.json", r);
    put(
        "two/kernels/ir/kernel.json",
        &r.replace("\"R\", \"language", "\"Other\", \"language"),
    );
    put(
        "one/kernels/python3/kernel.json",
        r#"{"argv": ["python", "-m"], "display_name": "P", "language": "python"}"#,
    );
    put("one/kernels/bad/kernel.json", "{");
    let path =
        std::env::join_paths([dir.path().join("one"), dir.path().join("two")]).expect("paths");
    let path = path.to_string_lossy().into_owned();
    let folders = folders(&|name| (name == "JUPYTER_PATH").then(|| path.clone()));
    let found = of_specs(&folders[..2]);
    assert_eq!(found.len(), 1);
    let ir = &found[0];
    assert_eq!(
        (ir.name.as_str(), ir.language.as_str(), ir.ready),
        ("R", "r", true)
    );
    assert_eq!(
        Path::new(&ir.argv[2]),
        dir.path().join("one/kernels/ir/a.R")
    );
    assert_eq!(
        [&ir.argv[0], &ir.argv[1], &ir.argv[3]],
        ["R", "-f", "{connection_file}"]
    );
    assert_eq!(ir.env["A"], "1");
}
