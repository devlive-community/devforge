use super::*;

#[test]
fn keys_are_read_and_nearer_files_win() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::write(
        root.join("lombok.config"),
        "# top\nlombok.accessors.chain = true\nlombok.accessors.prefix += m\nlombok.log.fieldName = LOG\n",
    )
    .expect("top");
    let module = root.join("module");
    std::fs::create_dir_all(module.join("src")).expect("dirs");
    std::fs::write(
        module.join("lombok.config"),
        "lombok.accessors.prefix += _\nlombok.getter.noIsPrefix = true\n",
    )
    .expect("module");
    let config = Config::for_file(&module.join("src").join("A.java"));
    assert!(config.chain && !config.fluent);
    assert_eq!(config.prefix, ["m", "_"]);
    assert!(config.no_is_prefix);
    assert_eq!(config.log_field, "LOG");

    // Stopping bubbling leaves the files above out.
    std::fs::write(module.join("lombok.config"), "config.stopBubbling = true\n").expect("stop");
    let config = Config::for_file(&module.join("src").join("A.java"));
    assert_eq!(config, Config::default());
}

#[test]
fn prefixes_are_cleared_and_removed() {
    let mut config = Config::default();
    config.apply("lombok.accessors.prefix += a\nlombok.accessors.prefix += b\nlombok.accessors.prefix -= a\n");
    assert_eq!(config.prefix, ["b"]);
    config.apply("clear lombok.accessors.prefix\nlombok.log.fieldIsStatic = false");
    assert!(config.prefix.is_empty() && !config.log_static);
}
