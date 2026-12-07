use super::{TrustLevel, TrustStore, countersign, sign_author, verify_package};
use crate::KeyPair;

const DIGESTS: &[u8] =
    b"0000000000000000000000000000000000000000000000000000000000000000  plugin.toml\n";

struct Keys {
    author: KeyPair,
    market: KeyPair,
}

fn keys() -> Keys {
    Keys {
        author: KeyPair::from_seed(&[1; 32]),
        market: KeyPair::from_seed(&[2; 32]),
    }
}

fn trusting(keys: &Keys) -> TrustStore {
    let mut trust = TrustStore::new();
    trust.trust_marketplace(&keys.market.public());
    trust
}

#[test]
fn levels_follow_the_signatures_present() {
    let keys = keys();
    let author = sign_author(&keys.author, DIGESTS);
    let market = countersign(&keys.market, DIGESTS, &author).expect("countersign");
    let trust = trusting(&keys);

    let unsigned = verify_package(DIGESTS, None, None, &trust).expect("unsigned");
    assert_eq!(unsigned.level, TrustLevel::Unsigned);

    let own = verify_package(DIGESTS, Some(&author), None, &trust).expect("self");
    assert_eq!(own.level, TrustLevel::SelfSigned);
    assert_eq!(own.author, Some(keys.author.public()));

    let mut trusted = trust.clone();
    trusted.trust_author(&keys.author.public());
    let level = verify_package(DIGESTS, Some(&author), None, &trusted)
        .expect("trusted")
        .level;
    assert_eq!(level, TrustLevel::TrustedAuthor);

    let full = verify_package(DIGESTS, Some(&author), Some(&market), &trust).expect("full");
    assert_eq!(full.level, TrustLevel::Marketplace);
    assert_eq!(full.marketplace, Some(keys.market.public()));
    full.require(TrustLevel::Marketplace).expect("enough");

    let error = own
        .require(TrustLevel::Marketplace)
        .expect_err("not enough");
    assert_eq!(error.code(), "plugin.sign.insufficient");
}

#[test]
fn the_signature_file_is_json() {
    let keys = keys();
    let author = sign_author(&keys.author, DIGESTS);
    let value: serde_json::Value = serde_json::from_slice(&author).expect("json");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["algorithm"], "ed25519");
    assert_eq!(value["key"], keys.author.public().to_hex());
    assert_eq!(value["signature"].as_str().map(str::len), Some(128));
    let market = countersign(&keys.market, DIGESTS, &author).expect("countersign");
    let value: serde_json::Value = serde_json::from_slice(&market).expect("json");
    assert_eq!(value["author"], keys.author.public().to_hex());
}

#[test]
fn any_change_to_the_contents_breaks_the_signatures() {
    let keys = keys();
    let author = sign_author(&keys.author, DIGESTS);
    let market = countersign(&keys.market, DIGESTS, &author).expect("countersign");
    let tampered =
        b"1111111111111111111111111111111111111111111111111111111111111111  plugin.toml\n";
    let error = verify_package(tampered, Some(&author), None, &trusting(&keys)).expect_err("bad");
    assert_eq!(error.code(), "plugin.sign.bad-signature");
    assert!(countersign(&keys.market, tampered, &author).is_err());
    // A marketplace signature does not pass as an author signature.
    let error = verify_package(DIGESTS, Some(&market), None, &trusting(&keys)).expect_err("role");
    assert_eq!(error.code(), "plugin.sign.malformed");
}

#[test]
fn a_countersignature_is_bound_to_its_author() {
    let keys = keys();
    let author = sign_author(&keys.author, DIGESTS);
    let market = countersign(&keys.market, DIGESTS, &author).expect("countersign");
    let other = sign_author(&KeyPair::from_seed(&[3; 32]), DIGESTS);
    let error =
        verify_package(DIGESTS, Some(&other), Some(&market), &trusting(&keys)).expect_err("moved");
    assert_eq!(error.code(), "plugin.sign.author-mismatch");
    let error = verify_package(DIGESTS, None, Some(&market), &trusting(&keys)).expect_err("alone");
    assert_eq!(error.code(), "plugin.sign.author-missing");
}

#[test]
fn untrusted_and_revoked_keys_are_refused() {
    let keys = keys();
    let author = sign_author(&keys.author, DIGESTS);
    let market = countersign(&keys.market, DIGESTS, &author).expect("countersign");
    let error = verify_package(DIGESTS, Some(&author), Some(&market), &TrustStore::new())
        .expect_err("untrusted");
    assert_eq!(error.code(), "plugin.sign.untrusted-key");

    let mut trust = trusting(&keys);
    trust.revoke(&keys.author.public());
    let error = verify_package(DIGESTS, Some(&author), None, &trust).expect_err("revoked");
    assert_eq!(error.code(), "plugin.sign.key-revoked");

    let mut trust = trusting(&keys);
    trust.revoke(&keys.market.public());
    let error = verify_package(DIGESTS, Some(&author), Some(&market), &trust).expect_err("revoked");
    assert_eq!(error.code(), "plugin.sign.key-revoked");
}

#[test]
fn malformed_files_are_reported() {
    let keys = keys();
    let trust = trusting(&keys);
    for bad in [
        &b"not json"[..],
        b"{}",
        b"{\"schema\":1,\"algorithm\":\"ed25519\",\"key\":\"zz\",\"signature\":\"00\"}",
    ] {
        let error = verify_package(DIGESTS, Some(bad), None, &trust).expect_err("bad");
        assert_eq!(error.code(), "plugin.sign.malformed");
    }
    let mut file: serde_json::Value =
        serde_json::from_slice(&sign_author(&keys.author, DIGESTS)).expect("json");
    file["algorithm"] = "rsa".into();
    let bytes = serde_json::to_vec(&file).expect("encode");
    let error = verify_package(DIGESTS, Some(&bytes), None, &trust).expect_err("rsa");
    assert_eq!(error.code(), "plugin.sign.unsupported");
}
