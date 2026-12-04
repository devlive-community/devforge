use std::collections::BTreeMap;

use devforge_base::PluginId;
use semver::{Version, VersionReq};

use super::{Candidate, Environment, Request, Universe, resolve};

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn v(text: &str) -> Version {
    Version::parse(text).expect("version")
}

fn req(text: &str) -> VersionReq {
    VersionReq::parse(text).expect("req")
}

fn candidate(name: &str, version: &str, deps: &[(&str, &str)]) -> Candidate {
    Candidate {
        id: id(name),
        version: v(version),
        dependencies: deps.iter().map(|(d, r)| (id(d), req(r))).collect(),
        incompatible: BTreeMap::new(),
        platform: Some(req(">=1.0.0, <2.0.0")),
        api: BTreeMap::new(),
    }
}

fn env() -> Environment {
    Environment {
        platform: v("1.4.0"),
        api: BTreeMap::from([("devforge:platform".to_string(), v("1.3.0"))]),
    }
}

fn root(name: &str, range: &str) -> Request {
    Request {
        roots: vec![(id(name), req(range))],
        ..Request::default()
    }
}

#[test]
fn picks_newest_compatible_versions_in_dependency_order() {
    let mut universe = Universe::new();
    universe.add(candidate("jvm", "1.0.0", &[]));
    universe.add(candidate("jvm", "1.2.0", &[]));
    universe.add(candidate("jvm", "2.0.0", &[]));
    universe.add(candidate("java", "1.5.0", &[("jvm", "^1.1")]));
    universe.add(candidate(
        "maven",
        "1.4.2",
        &[("jvm", "^1.0"), ("java", "^1.4")],
    ));

    let resolution = resolve(&universe, &env(), &root("maven", "*")).expect("resolve");
    assert_eq!(resolution.versions[&id("jvm")], v("1.2.0"));
    assert_eq!(resolution.order, [id("jvm"), id("java"), id("maven")]);
}

#[test]
fn backtracks_when_the_newest_version_conflicts() {
    let mut universe = Universe::new();
    universe.add(candidate("jvm", "1.0.0", &[]));
    universe.add(candidate("jvm", "2.0.0", &[]));
    universe.add(candidate(
        "spring-boot",
        "3.1.0",
        &[("jvm", "^2.0"), ("java", "^2.0")],
    ));
    universe.add(candidate("spring-boot", "2.9.0", &[("jvm", "^1.0")]));
    universe.add(candidate("java", "1.6.0", &[]));
    let mut request = root("spring-boot", "*");
    request.roots.push((id("jvm"), req("^1.0")));

    let resolution = resolve(&universe, &env(), &request).expect("resolve");
    assert_eq!(resolution.versions[&id("spring-boot")], v("2.9.0"));
    assert_eq!(resolution.versions[&id("jvm")], v("1.0.0"));
}

#[test]
fn respects_platform_api_incompatibility_and_installed_preferences() {
    let mut universe = Universe::new();
    let mut future = candidate("lombok", "2.0.0", &[]);
    future.platform = Some(req(">=2.0.0"));
    universe.add(future);
    let mut needs_api = candidate("lombok", "1.9.0", &[]);
    needs_api
        .api
        .insert("devforge:platform".into(), req("^1.5"));
    universe.add(needs_api);
    universe.add(candidate("lombok", "1.8.0", &[]));
    universe.add(candidate("lombok", "1.7.0", &[]));
    let resolution = resolve(&universe, &env(), &root("lombok", "*")).expect("resolve");
    assert_eq!(resolution.versions[&id("lombok")], v("1.8.0"));

    let mut request = root("lombok", "*");
    request.installed.insert(id("lombok"), v("1.7.0"));
    assert_eq!(
        resolve(&universe, &env(), &request).expect("keep").versions[&id("lombok")],
        v("1.7.0"),
        "installed version is kept"
    );
    request.upgrade.insert(id("lombok"));
    assert_eq!(
        resolve(&universe, &env(), &request)
            .expect("upgrade")
            .versions[&id("lombok")],
        v("1.8.0")
    );
    request.upgrade.clear();
    request.pinned.insert(id("lombok"));
    request.roots[0].1 = req(">=1.8");
    assert_eq!(
        resolve(&universe, &env(), &request)
            .expect_err("pinned")
            .code(),
        "resolver.no-solution"
    );

    let mut helper = candidate("old-helper", "1.0.0", &[]);
    helper.incompatible.insert(id("lombok"), req("*"));
    universe.add(helper);
    let mut both = root("lombok", "*");
    both.roots.push((id("old-helper"), req("*")));
    let error = resolve(&universe, &env(), &both).expect_err("incompatible");
    assert_eq!(error.code(), "resolver.no-solution");
}

#[test]
fn reports_missing_plugins_and_cycles() {
    let mut universe = Universe::new();
    universe.add(candidate("maven", "1.0.0", &[("jvm", "^1.0")]));
    let error = resolve(&universe, &env(), &root("maven", "*")).expect_err("missing");
    assert_eq!(error.code(), "resolver.no-solution");
    let json = serde_json::to_value(&error).expect("json");
    assert_eq!(json["params"]["plugin"], "org.devlive.devforge.jvm");

    let mut cyclic = Universe::new();
    cyclic.add(candidate("a", "1.0.0", &[("b", "*")]));
    cyclic.add(candidate("b", "1.0.0", &[("a", "*")]));
    assert_eq!(
        resolve(&cyclic, &env(), &root("a", "*"))
            .expect_err("cycle")
            .code(),
        "resolver.cycle"
    );
}
