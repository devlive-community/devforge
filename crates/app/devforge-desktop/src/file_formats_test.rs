use std::path::Path;
use std::sync::Arc;

use devforge_store::Store;
use devforge_vfs::LineSeparator;

use super::{ChosenEncodings, Conversion};
use crate::documents::{Change, Documents};

const GBK_NAME: &[u8] = &[0xD6, 0xD0, 0xCE, 0xC4, b'\n'];

fn documents(store: &Arc<Store>) -> Documents {
    let documents = Documents::new().expect("documents");
    documents.set_encodings(ChosenEncodings::new(Arc::clone(store)).expect("encodings"));
    documents
}

fn file(dir: &Path, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join("a.txt");
    std::fs::write(&path, bytes).expect("write");
    path
}

#[test]
fn a_file_read_as_another_encoding_stays_so_when_opened_again() {
    let dir = tempfile::tempdir().expect("temp");
    let path = file(dir.path(), GBK_NAME);
    let store = Arc::new(Store::in_memory().expect("store"));
    let first = documents(&store);
    let opened = first.open("w", &path).expect("open");
    assert_eq!(
        (opened.text.as_str(), opened.format.encoding.as_str()),
        ("中文\n", "GBK")
    );

    first.reopen_as(opened.id, "Big5").expect("reopen");
    let read = first.get(opened.id).expect("get");
    assert_eq!(read.format.encoding, "Big5");
    assert_ne!(read.text, opened.text);
    assert!(!read.dirty);

    let again = documents(&store).open("w", &path).expect("open");
    assert_eq!((again.text, again.format), (read.text, read.format));
    assert_eq!(
        std::fs::read(&path).expect("read"),
        GBK_NAME,
        "nothing was written"
    );
}

#[test]
fn unsaved_changes_are_not_lost_to_another_encoding() {
    let dir = tempfile::tempdir().expect("temp");
    let path = file(dir.path(), GBK_NAME);
    let documents = documents(&Arc::new(Store::in_memory().expect("store")));
    let opened = documents.open("w", &path).expect("open");
    let typed = Change {
        from: 0,
        to: 0,
        insert: "x".into(),
    };
    documents
        .edit("w", opened.id, opened.version, &[typed], None)
        .expect("edit");
    let error = documents.reopen_as(opened.id, "Big5").expect_err("dirty");
    assert_eq!(error.code(), "document.dirty");
    let kept = documents.get(opened.id).expect("get");
    assert_eq!(
        (kept.text.as_str(), kept.format.encoding.as_str()),
        ("x中文\n", "GBK")
    );
}

#[test]
fn converting_writes_the_file_another_way() {
    let dir = tempfile::tempdir().expect("temp");
    let path = file(dir.path(), GBK_NAME);
    let documents = documents(&Arc::new(Store::in_memory().expect("store")));
    let id = documents.open("w", &path).expect("open").id;

    let to_utf8 = Conversion {
        encoding: Some("UTF-8".into()),
        line_separator: Some(LineSeparator::CrLf),
        ..Conversion::default()
    };
    documents.convert(id, &to_utf8).expect("convert");
    assert_eq!(std::fs::read(&path).expect("read"), "中文\r\n".as_bytes());

    let to_utf16 = Conversion {
        encoding: Some("UTF-16LE".into()),
        ..Conversion::default()
    };
    documents.convert(id, &to_utf16).expect("convert");
    assert_eq!(
        std::fs::read(&path).expect("read")[..4],
        [0xFF, 0xFE, 0x2D, 0x4E]
    );

    let impossible = Conversion {
        encoding: Some("windows-1252".into()),
        ..Conversion::default()
    };
    let before = std::fs::read(&path).expect("read");
    let error = documents.convert(id, &impossible).expect_err("unmappable");
    assert_eq!(error.code(), "vfs.encoding.unmappable");
    assert_eq!(std::fs::read(&path).expect("read"), before);
    let kept = documents.get(id).expect("get");
    assert_eq!(kept.format.encoding, "UTF-16LE");
}

#[test]
fn a_file_converted_to_utf8_is_detected_again() {
    let dir = tempfile::tempdir().expect("temp");
    let path = file(dir.path(), GBK_NAME);
    let store = Arc::new(Store::in_memory().expect("store"));
    let first = documents(&store);
    let id = first.open("w", &path).expect("open").id;
    first.reopen_as(id, "GBK").expect("reopen");
    let to_utf8 = Conversion {
        encoding: Some("UTF-8".into()),
        ..Conversion::default()
    };
    first.convert(id, &to_utf8).expect("convert");

    // Another program writes it as it was.
    std::fs::write(&path, GBK_NAME).expect("write");
    let again = documents(&store).open("w", &path).expect("open");
    assert_eq!(
        (again.text.as_str(), again.format.encoding.as_str()),
        ("中文\n", "GBK")
    );
}
