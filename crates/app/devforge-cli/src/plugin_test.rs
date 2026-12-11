use std::fs;
use std::path::{Path, PathBuf};

use super::{NewRuntime, RequiredTrust, keygen, new_plugin, pack, sign, verify};

fn scaffold(root: &Path) -> PathBuf {
    let dir = root.join("hello");
    new_plugin(&dir, "com.example.hello", NewRuntime::None).expect("new");
    dir
}

#[test]
fn new_writes_a_plugin_that_packs() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = scaffold(root.path());
    let manifest = fs::read_to_string(dir.join("plugin.toml")).expect("manifest");
    assert!(manifest.contains("id = \"com.example.hello\""));
    assert!(manifest.contains("name = \"plugin.hello.name\""));
    let locale: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("locales/en.json")).expect("locale"))
            .expect("json");
    assert_eq!(locale["plugin.hello.name"], "hello");

    let package = pack(&dir, None).expect("pack");
    assert_eq!(package, root.path().join("com.example.hello-0.1.0.dfp"));
    let report = verify(&package, &[], &[], None).expect("verify");
    assert_eq!(report.id, "com.example.hello");
    assert_eq!(report.level, "unsigned");
    assert_eq!(report.files, 2);

    let error = new_plugin(&dir, "com.example.hello", NewRuntime::None).expect_err("exists");
    assert_eq!(error.code(), "cli.plugin.exists");
    assert!(new_plugin(&root.path().join("x"), "not an id", NewRuntime::None).is_err());
}

#[test]
fn a_plugin_with_code_needs_its_entry_before_packing() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = root.path().join("wasm");
    new_plugin(&dir, "com.example.wasm", NewRuntime::Wasm).expect("new");
    let error = pack(&dir, None).expect_err("entry missing");
    assert_eq!(error.code(), "plugin.manifest.invalid");
    fs::write(dir.join("plugin.wasm"), b"\0asm").expect("entry");
    pack(&dir, Some(&root.path().join("out.dfp"))).expect("pack");
}

#[test]
fn pack_leaves_out_hidden_files_and_old_signatures() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = scaffold(root.path());
    fs::write(dir.join(".DS_Store"), b"x").expect("hidden");
    fs::create_dir_all(dir.join("META-INF")).expect("meta");
    fs::write(dir.join("META-INF/author.sig"), b"stale").expect("sig");
    let package = pack(&dir, None).expect("pack");
    assert_eq!(verify(&package, &[], &[], None).expect("verify").files, 2);
}

#[cfg(unix)]
#[test]
fn pack_refuses_symbolic_links() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = scaffold(root.path());
    std::os::unix::fs::symlink("/etc/hosts", dir.join("hosts")).expect("link");
    assert_eq!(
        pack(&dir, None).expect_err("link").code(),
        "plugin.package.symlink"
    );
}

#[test]
fn signs_and_verifies_with_both_roles() {
    let root = tempfile::tempdir().expect("tempdir");
    let package = pack(&scaffold(root.path()), None).expect("pack");
    let author_key = root.path().join("author.key");
    let market_key = root.path().join("market.key");
    let author = keygen(&author_key).expect("keygen").to_hex();
    let market = keygen(&market_key).expect("keygen").to_hex();
    assert_eq!(
        fs::read_to_string(root.path().join("author.key.pub")).expect("pub"),
        format!("{author}\n")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&author_key)
            .expect("meta")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(keygen(&author_key).is_err(), "never overwrites");

    let error = sign(&package, &market_key, true).expect_err("no author yet");
    assert_eq!(error.code(), "plugin.sign.author-missing");
    sign(&package, &author_key, false).expect("author");
    let report = verify(&package, &[], &[], None).expect("verify");
    assert_eq!(report.level, "self-signed");
    assert_eq!(report.author.as_deref(), Some(author.as_str()));
    let report = verify(&package, &[], std::slice::from_ref(&author), None).expect("verify");
    assert_eq!(report.level, "trusted-author");

    sign(&package, &market_key, true).expect("countersign");
    let report = verify(
        &package,
        std::slice::from_ref(&market),
        &[],
        Some(RequiredTrust::Marketplace),
    )
    .expect("verify");
    assert_eq!(report.level, "marketplace");
    assert_eq!(report.files, 4);
    let error = verify(&package, &[], &[], None).expect_err("untrusted market");
    assert_eq!(error.code(), "plugin.sign.untrusted-key");

    // Signing again as author drops the countersignature made for the old signature.
    sign(&package, &author_key, false).expect("re-sign");
    let report = verify(&package, &[market], &[], None).expect("verify");
    assert_eq!(report.level, "self-signed");
    let error = verify(&package, &[], &[], Some(RequiredTrust::Marketplace)).expect_err("low");
    assert_eq!(error.code(), "plugin.sign.insufficient");
}

#[test]
fn a_process_plugin_gets_its_code_which_is_not_packed() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = root.path().join("hello");
    let written = new_plugin(&dir, "com.example.hello", NewRuntime::Process).expect("new");
    assert_eq!(written.len(), 6);
    let cargo = fs::read_to_string(dir.join("backend/Cargo.toml")).expect("cargo");
    assert!(cargo.contains("name = \"hello-backend\""), "{cargo}");
    assert!(
        cargo.contains("name = \"hello\"\npath = \"src/main.rs\""),
        "{cargo}"
    );
    assert!(!cargo.contains("{short}"), "{cargo}");
    let code = fs::read_to_string(dir.join("backend/src/lib.rs")).expect("lib");
    assert!(code.contains("impl Plugin for Backend"), "{code}");
    // Built, the executable goes where the manifest says; the code stays out of the package.
    fs::create_dir_all(dir.join("backend/target")).expect("target");
    fs::write(dir.join("backend/target/hello"), b"built").expect("built");
    fs::create_dir_all(dir.join("bin")).expect("bin");
    fs::write(dir.join("bin/hello"), b"built").expect("entry");
    let package = pack(&dir, None).expect("pack");
    assert_eq!(verify(&package, &[], &[], None).expect("verify").files, 3);
}
