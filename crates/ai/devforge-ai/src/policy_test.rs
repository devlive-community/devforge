use crate::Sandbox;
use std::collections::BTreeMap;

use crate::provider::Route;

use super::{AgentMode, Layer, Policy, Source};

fn route(model: &str) -> Route {
    Route {
        provider: "p.cloud".into(),
        model: model.into(),
        effort: None,
    }
}

#[test]
fn layers_only_narrow_what_the_ones_below_allow() {
    let user = Layer {
        providers: Some(vec!["a.x".into(), "b.y".into()]),
        web: Some(true),
        agent_mode: Some(AgentMode::Auto),
        terminal: Some(vec!["git status".into()]),
        roles: BTreeMap::from([("chat".into(), route("big"))]),
        ..Layer::default()
    };
    let project = Layer {
        enabled: Some(true),
        providers: Some(vec!["b.y".into(), "c.z".into()]),
        agent_mode: Some(AgentMode::Ask),
        terminal: Some(vec!["cargo test".into()]),
        roles: BTreeMap::from([("chat".into(), route("small"))]),
        ..Layer::default()
    };
    let layers = [(Source::Project, project), (Source::User, user)];
    let policy = Policy::resolve(&layers, false);
    assert!(policy.enabled);
    assert_eq!(policy.providers, Some(vec!["b.y".to_string()]));
    assert!(policy.web, "the user turned it on and the project left it");
    assert_eq!(policy.agent_mode, AgentMode::Ask, "the project lowered it");
    assert_eq!(
        policy.terminal,
        vec!["git status".to_string()],
        "untrusted projects add none"
    );
    assert_eq!(policy.roles["chat"].model, "small");
    assert!(policy.locked.is_empty());
    assert_eq!(
        Policy::resolve(&layers, true).terminal,
        vec!["cargo test".to_string(), "git status".to_string()]
    );
    assert!(policy.allows("b.y").is_ok());
    assert_eq!(
        policy.allows("a.x").expect_err("narrowed").code(),
        "ai.provider-not-allowed"
    );
}

#[test]
fn an_organization_locks_what_it_sets() {
    let organization = Layer {
        enabled: Some(false),
        terminal: Some(vec!["ls".into()]),
        ..Layer::default()
    };
    let user = Layer {
        enabled: Some(true),
        terminal: Some(vec!["rm".into()]),
        ..Layer::default()
    };
    let policy = Policy::resolve(
        &[(Source::User, user), (Source::Organization, organization)],
        true,
    );
    assert!(!policy.enabled);
    assert_eq!(policy.terminal, vec!["ls".to_string()]);
    assert!(policy.locked.contains("enabled") && policy.locked.contains("terminal"));
    assert_eq!(policy.allows("any").expect_err("off").code(), "ai.disabled");
    assert!(
        !Policy::default().web,
        "web is off until someone turns it on"
    );
}

#[test]
fn commands_are_allowed_by_their_start() {
    let policy = Policy {
        terminal: vec!["git status".into(), "cargo".into()],
        ..Policy::default()
    };
    assert!(policy.allows_command(" git status "));
    assert!(policy.allows_command("cargo test -p x"));
    assert!(!policy.allows_command("cargo-evil"));
    assert!(!policy.allows_command("git push"));
}

#[test]
fn layers_are_read_strictly() {
    let layer: Layer =
        serde_json::from_value(serde_json::json!({ "agentMode": "plan", "web": false }))
            .expect("layer");
    assert_eq!(layer.agent_mode, Some(AgentMode::Plan));
    assert!(serde_json::from_value::<Layer>(serde_json::json!({ "mystery": 1 })).is_err());
}

#[test]
fn provider_hosts_narrow_to_a_gateway() {
    let project = Layer {
        hosts: Some(vec!["gw.corp.com".into(), "api.example.com".into()]),
        ..Layer::default()
    };
    let organization = Layer {
        hosts: Some(vec!["gw.corp.com".into()]),
        ..Layer::default()
    };
    assert_eq!(Policy::resolve(&[], false).hosts, None);
    let policy = Policy::resolve(
        &[
            (Source::Organization, organization),
            (Source::Project, project),
        ],
        true,
    );
    assert_eq!(policy.hosts, Some(vec!["gw.corp.com".to_string()]));
    assert!(policy.locked.contains("hosts"));
}

#[test]
fn commands_are_confined_as_the_strictest_layer_says() {
    let with = |sandbox| Layer {
        sandbox: Some(sandbox),
        ..Layer::default()
    };
    let of = |layers: &[(Source, Layer)]| Policy::resolve(layers, true);
    assert_eq!(of(&[]).sandbox, None);
    let user = (Source::User, with(Sandbox::Offline));
    let project = (Source::Project, with(Sandbox::Off));
    assert_eq!(of(&[user, project]).sandbox, Some(Sandbox::Offline));
    let organization = of(&[
        (Source::Organization, with(Sandbox::Project)),
        (Source::User, with(Sandbox::Off)),
    ]);
    assert_eq!(organization.sandbox, Some(Sandbox::Project));
    assert!(organization.locked.contains("sandbox"));
}

#[test]
fn an_agent_left_to_itself_is_confined_unless_the_user_chose() {
    let mut policy = Policy::default();
    assert_eq!(
        policy.confined(AgentMode::Auto, || true).level,
        Sandbox::Project
    );
    assert_eq!(
        policy.confined(AgentMode::Auto, || false).level,
        Sandbox::Off
    );
    assert_eq!(
        policy.confined(AgentMode::Edit, || true).level,
        Sandbox::Off
    );
    policy.sandbox = Some(Sandbox::Off);
    assert_eq!(
        policy.confined(AgentMode::Auto, || true).level,
        Sandbox::Off
    );
    policy.sandbox = Some(Sandbox::Offline);
    assert_eq!(
        policy.confined(AgentMode::Ask, || false).level,
        Sandbox::Offline
    );
}

#[test]
fn a_project_only_shortens_the_list_of_hosts() {
    let with = |hosts: &[&str]| Layer {
        sandbox: Some(Sandbox::Hosts),
        sandbox_hosts: Some(hosts.iter().map(ToString::to_string).collect()),
        ..Layer::default()
    };
    let of = |layers: &[(Source, Layer)]| {
        Policy::resolve(layers, true).confined(AgentMode::Edit, || true)
    };
    let user = (Source::User, with(&["a.test", "b.test"]));
    let project = (Source::Project, with(&["b.test", "c.test"]));
    assert_eq!(of(&[user, project.clone()]).hosts, ["b.test"]);
    // One the user left open is limited to what the project lists.
    assert_eq!(of(&[project]).hosts, ["b.test", "c.test"]);
}
