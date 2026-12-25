use super::*;

fn shown(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .map(|change| match change {
            Change::Show(window, notice) => {
                format!("{window}+{}", notice["id"].as_str().expect("id"))
            }
            Change::Clear(window, id) => format!("{window}-{id}"),
        })
        .collect()
}

#[test]
fn a_project_is_asked_for_once_and_remembered() {
    let data = tempfile::tempdir().expect("data");
    let (shop, other) = (Path::new("/work/shop"), Path::new("/work/other"));
    let mut consent = Consent::load(Some(data.path()));
    assert!(consent.opened("a", shop).is_empty());
    let (may, changes) = consent.ask(shop);
    assert!(!may);
    assert_eq!(shown(&changes), ["a+project-tools"]);
    assert!(consent.ask(shop).1.is_empty(), "asked already");
    // A window that shows it later, or whose page loads again, is asked too.
    assert_eq!(shown(&consent.opened("b", shop)), ["b+project-tools"]);
    assert_eq!(
        shown(&consent.allow("b")),
        ["a-project-tools", "b-project-tools"]
    );
    assert!(consent.ask(shop).0);
    assert!(!consent.ask(other).0);
    assert!(consent.asking(other) && !consent.asking(shop));
    consent.opened("c", Path::new("/work"));
    assert_eq!(
        consent.project_of(&shop.join("a.ts")).as_deref(),
        Some(shop)
    );
    assert_eq!(consent.project_of(Path::new("/else/a.ts")), None);

    let mut again = Consent::load(Some(data.path()));
    assert!(again.ask(shop).0);
    again.opened("a", shop);
    again.forget();
    assert!(!Consent::load(Some(data.path())).ask(shop).0);
}

#[test]
fn a_closed_question_is_not_asked_again_and_allows_nothing() {
    let shop = Path::new("/work/shop");
    let mut consent = Consent::load(None);
    consent.opened("a", shop);
    consent.ask(shop);
    assert_eq!(shown(&consent.close("a")), ["a-project-tools"]);
    assert_eq!(consent.ask(shop), (false, Vec::new()));
    assert!(consent.opened("a", shop).is_empty());
}

#[test]
fn a_failure_is_told_once_until_it_works() {
    let shop = Path::new("/work/shop");
    let mut consent = Consent::load(None);
    consent.opened("a", shop);
    assert_eq!(
        shown(&consent.outcome(shop, Some("no plugin x"))),
        ["a+eslint-failed"]
    );
    assert!(consent.outcome(shop, Some("no plugin x")).is_empty());
    assert_eq!(shown(&consent.outcome(shop, None)), ["a-eslint-failed"]);
    assert!(consent.outcome(shop, None).is_empty());
}
