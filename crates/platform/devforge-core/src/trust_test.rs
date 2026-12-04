use std::sync::{Arc, Mutex};

use devforge_ext::{MessageBus, Scope};
use devforge_store::Store;
use devforge_vfs::VfsPath;

use super::{TRUST_CHANGED, TrustSource, TrustState, TrustStore};

fn p(path: &str) -> VfsPath {
    VfsPath::parse(&format!("file://{path}")).expect("valid")
}

fn store() -> (TrustStore, Arc<MessageBus>) {
    let bus = MessageBus::new("app");
    let trust = TrustStore::new(
        Arc::new(Store::in_memory().expect("store")),
        Arc::clone(&bus),
    )
    .expect("trust");
    (trust, bus)
}

#[test]
fn parents_grant_trust_to_projects_below_them() {
    let (trust, _) = store();
    assert_eq!(
        trust.state_of(&p("/work/company/shop")).expect("state"),
        TrustState::Unknown
    );
    trust.trust(&p("/work/company")).expect("trust");
    assert_eq!(
        trust.state_of(&p("/work/company/shop")).expect("state"),
        TrustState::Trusted {
            root: p("/work/company"),
            source: TrustSource::User
        }
    );
    assert!(
        !trust
            .state_of(&p("/work/companyx"))
            .expect("state")
            .is_trusted()
    );
    assert_eq!(trust.trusted_roots().expect("roots"), [p("/work/company")]);
}

#[test]
fn refusals_are_remembered_and_can_be_forgotten() {
    let (trust, bus) = store();
    let scope = Scope::root("test");
    let changes = Arc::new(Mutex::new(0));
    let counter = Arc::clone(&changes);
    bus.subscribe(&TRUST_CHANGED, &scope, move |_| {
        *counter.lock().expect("lock") += 1
    })
    .expect("subscribe");

    trust.refuse(&p("/downloads/sample")).expect("refuse");
    assert_eq!(
        trust.state_of(&p("/downloads/sample")).expect("state"),
        TrustState::Untrusted
    );
    assert_eq!(
        trust.state_of(&p("/downloads/sample/sub")).expect("state"),
        TrustState::Unknown,
        "a refusal is not inherited"
    );
    trust.forget(&p("/downloads/sample")).expect("forget");
    assert_eq!(
        trust.state_of(&p("/downloads/sample")).expect("state"),
        TrustState::Unknown
    );
    assert_eq!(*changes.lock().expect("lock"), 2);
}

#[test]
fn policy_roots_are_trusted_and_locked() {
    let (trust, _) = store();
    trust.set_policy_roots([p("/corp")]);
    trust.trust(&p("/corp/team/app")).expect("user trust");
    match trust.state_of(&p("/corp/team/app/module")).expect("state") {
        TrustState::Trusted { root, source } => {
            assert_eq!(root, p("/corp/team/app"), "nearest root wins");
            assert_eq!(source, TrustSource::User);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(
        trust.state_of(&p("/corp/other")).expect("state"),
        TrustState::Trusted {
            source: TrustSource::Policy,
            ..
        }
    ));
    assert_eq!(
        trust.forget(&p("/corp")).expect_err("locked").code(),
        "trust.policy-managed"
    );
}
