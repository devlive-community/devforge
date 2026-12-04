use std::collections::BTreeMap;

use devforge_base::{Error, PluginId};
use semver::{Version, VersionReq};

use crate::{Candidate, Environment, Request, ResolveError, Suggestion, Universe, resolve};

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn v(text: &str) -> Version {
    Version::parse(text).expect("version")
}

fn req(text: &str) -> VersionReq {
    VersionReq::parse(text).expect("req")
}

fn candidate(name: &str, version: &str, platform: &str, deps: &[(&str, &str)]) -> Candidate {
    Candidate {
        id: id(name),
        version: v(version),
        dependencies: deps.iter().map(|(d, r)| (id(d), req(r))).collect(),
        incompatible: BTreeMap::new(),
        platform: Some(req(platform)),
        api: BTreeMap::new(),
    }
}

fn env() -> Environment {
    Environment {
        platform: v("1.4.0"),
        api: BTreeMap::new(),
    }
}

fn conflict(universe: &Universe, request: &Request) -> crate::Conflict {
    match resolve(universe, &env(), request) {
        Err(ResolveError::NoSolution(conflict)) => *conflict,
        other => panic!("expected a conflict, got {other:?}"),
    }
}

#[test]
fn explains_a_dependency_needing_a_newer_platform_and_suggests_fixes() {
    // spring-boot 3.1 needs java ^2.0, but java 2.x needs platform 2.x; spring-boot 2.9 works.
    let mut universe = Universe::new();
    universe.add(candidate("java", "1.6.0", ">=1.0.0, <2.0.0", &[]));
    universe.add(candidate("java", "2.0.0", ">=2.0.0", &[]));
    universe.add(candidate(
        "spring-boot",
        "3.1.0",
        ">=1.0.0",
        &[("java", "^2.0")],
    ));
    universe.add(candidate(
        "spring-boot",
        "2.9.0",
        ">=1.0.0",
        &[("java", "^1.0")],
    ));
    let request = Request {
        roots: vec![(id("spring-boot"), req(">=3.0"))],
        ..Request::default()
    };

    let conflict = conflict(&universe, &request);
    assert_eq!(conflict.plugin, id("java"));
    assert_eq!(
        conflict.suggestions,
        [
            Suggestion::UpgradePlatform {
                range: req(">=2.0.0")
            },
            Suggestion::UseVersion {
                id: id("spring-boot"),
                version: v("2.9.0")
            },
        ]
    );
    let text = conflict.render();
    assert!(
        text.contains("org.devlive.devforge.spring-boot 3.1.0 requires ^2.0"),
        "{text}"
    );
    assert!(
        text.contains("2.0.0 needs platform >=2.0.0, this IDE is 1.4.0"),
        "{text}"
    );
    assert!(text.contains("1. update the IDE"), "{text}");

    let codes: Vec<_> = conflict
        .lines()
        .iter()
        .map(|l| l.code().to_string())
        .collect();
    assert_eq!(
        codes,
        [
            "resolver.explain.required-by",
            "resolver.explain.platform",
            "resolver.explain.outside-range",
            "resolver.suggest.upgrade-platform",
            "resolver.suggest.use-version",
        ]
    );
}

#[test]
fn suggests_unpinning_removing_and_missing_repositories() {
    let mut universe = Universe::new();
    universe.add(candidate("lombok", "1.8.0", "*", &[]));
    universe.add(candidate("lombok", "1.7.0", "*", &[]));
    let mut request = Request {
        roots: vec![(id("lombok"), req(">=1.8"))],
        ..Request::default()
    };
    request.installed.insert(id("lombok"), v("1.7.0"));
    request.pinned.insert(id("lombok"));
    assert!(
        conflict(&universe, &request)
            .suggestions
            .contains(&Suggestion::Unpin { id: id("lombok") })
    );

    let mut helper = candidate("old-helper", "1.0.0", "*", &[]);
    helper.incompatible.insert(id("lombok"), req("*"));
    universe.add(helper);
    let both = Request {
        roots: vec![(id("old-helper"), req("*")), (id("lombok"), req("*"))],
        ..Request::default()
    };
    assert!(
        conflict(&universe, &both)
            .suggestions
            .contains(&Suggestion::Remove { id: id("lombok") })
    );

    let missing = Request {
        roots: vec![(id("kotlin"), req("*"))],
        ..Request::default()
    };
    let missing_conflict = conflict(&universe, &missing);
    assert_eq!(
        missing_conflict.suggestions,
        [Suggestion::NotAvailable { id: id("kotlin") }]
    );

    let error: Error = ResolveError::NoSolution(Box::new(missing_conflict)).into();
    assert_eq!(error.code(), "resolver.explain.required-by-user");
    let mut root = &error;
    while let Some(cause) = root.cause() {
        root = cause;
    }
    assert_eq!(root.code(), "resolver.no-solution");
}
