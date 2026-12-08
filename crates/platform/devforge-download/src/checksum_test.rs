use std::fs;

use super::{Algorithm, Checksum, Hasher};

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const ABC_SHA512: &str = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";

fn digest(algorithm: Algorithm, bytes: &[u8]) -> String {
    let mut hasher = Hasher::new(algorithm);
    hasher.update(bytes);
    hasher.finish()
}

#[test]
fn digests_match_the_published_vectors() {
    assert_eq!(digest(Algorithm::Sha256, b"abc"), ABC_SHA256);
    assert_eq!(digest(Algorithm::Sha512, b"abc"), ABC_SHA512);
}

#[test]
fn a_checksum_is_hex_of_the_right_length() {
    let upper = Checksum::new(
        Algorithm::Sha256,
        &format!(" {} ", ABC_SHA256.to_uppercase()),
    )
    .expect("upper case");
    assert_eq!(upper.hex, ABC_SHA256);
    for bad in [
        "",
        "abc",
        &ABC_SHA256[1..],
        &format!("{}g", &ABC_SHA256[1..]),
    ] {
        let error = Checksum::new(Algorithm::Sha256, bad).expect_err(bad);
        assert_eq!(error.code(), "download.checksum-invalid");
    }
    assert!(
        Checksum::new(Algorithm::Sha512, ABC_SHA256).is_err(),
        "too short for sha512"
    );
}

#[test]
fn a_checksum_file_may_name_the_file_after_the_digest() {
    let file = format!("{ABC_SHA512}  apache-maven-3.9.9-bin.tar.gz\n");
    let checksum = Checksum::from_file_text(Algorithm::Sha512, &file).expect("parse");
    assert_eq!(checksum.hex, ABC_SHA512);
}

#[test]
fn a_file_is_verified_against_its_checksum() {
    let temp = tempfile::tempdir().expect("temp");
    let path = temp.path().join("abc");
    fs::write(&path, b"abc").expect("write");
    let good = Checksum::new(Algorithm::Sha256, ABC_SHA256).expect("good");
    good.verify_file(&path).expect("matches");

    fs::write(&path, b"abd").expect("write");
    let error = good.verify_file(&path).expect_err("changed");
    assert_eq!(error.code(), "download.checksum-mismatch");
    assert_eq!(
        error.param("expected").map(ToString::to_string),
        Some(format!("{ABC_SHA256:?}"))
    );

    let missing = good
        .verify_file(&temp.path().join("gone"))
        .expect_err("missing");
    assert_eq!(missing.code(), "download.io");
}
