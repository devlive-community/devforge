use std::collections::HashMap;

use devforge_base::PluginId;
use devforge_ext::{Order, Scope};
use serde_json::{Value, json};

use super::{ActionDef, GroupDef, MenuNode, MenuRegistry, Placement};
use crate::commands::CommandRegistry;
use crate::when::WhenExpr;

fn platform() -> PluginId {
    PluginId::parse("org.devlive.devforge.platform").expect("id")
}

fn placements(list: &[&str]) -> Vec<Placement> {
    list.iter()
        .map(|p| Placement::parse(p).expect("placement"))
        .collect()
}

fn action(id: &str, command: &str, groups: &[&str]) -> ActionDef {
    ActionDef {
        id: id.into(),
        plugin: platform(),
        command: command.into(),
        text: format!("action.{id}"),
        role: None,
        when: None,
        keybinding: None,
        icon: None,
        placements: placements(groups),
    }
}

fn group(id: &str, popup: bool, groups: &[&str]) -> GroupDef {
    GroupDef {
        id: id.into(),
        plugin: platform(),
        text: popup.then(|| format!("menu.{id}")),
        popup,
        when: None,
        placements: placements(groups),
    }
}

/// A compact picture of a menu: `name`, `(name)` when disabled, `-` for separators and
/// `name[…]` for submenus.
fn shape(nodes: &[MenuNode]) -> String {
    nodes
        .iter()
        .map(|node| match node {
            MenuNode::Action { id, enabled, .. } if *enabled => id.clone(),
            MenuNode::Action { id, .. } => format!("({id})"),
            MenuNode::Separator => "-".into(),
            MenuNode::Submenu { id, children, .. } => format!("{id}[{}]", shape(children)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn commands(ids: &[&str]) -> (std::sync::Arc<CommandRegistry>, std::sync::Arc<Scope>) {
    let registry = CommandRegistry::new();
    let scope = Scope::root("test");
    for id in ids {
        registry
            .register(id, &platform(), &scope, Some("!busy"), |_, _| {
                Ok(Value::Null)
            })
            .expect("register");
    }
    (registry, scope)
}

#[test]
fn parses_placements() {
    assert_eq!(Placement::parse("Main").expect("plain").order, Order::Any);
    assert_eq!(
        Placement::parse("Main@first").expect("first").order,
        Order::First
    );
    assert_eq!(
        Placement::parse("Main@last").expect("last").order,
        Order::Last
    );
    assert_eq!(
        Placement::parse("Main@before:x").expect("before").order,
        Order::Before("x".into())
    );
    let after = Placement::parse("Main.File@after:open").expect("after");
    assert_eq!(after.group, "Main.File");
    assert_eq!(after.order, Order::After("open".into()));
    for bad in [
        "",
        "@first",
        "Main@middle",
        "Main@after:",
        "Main@sideways:x",
        "a b",
    ] {
        assert_eq!(
            Placement::parse(bad).expect_err(bad).code(),
            "menu.placement.invalid",
            "{bad}"
        );
    }
}

#[test]
fn builds_submenus_and_separated_sections_in_order() {
    let menus = MenuRegistry::new();
    menus.add_group(group("file", true, &["Main"]));
    menus.add_group(group("edit", true, &["Main"]));
    menus.add_group(group("file.open", false, &["file"]));
    menus.add_group(group("file.close", false, &["file"]));
    menus.add_action(action("open", "open", &["file.open"]));
    menus.add_action(action("recent", "recent", &["file.open@first"]));
    menus.add_action(action("close", "close", &["file.close"]));
    menus.add_action(action("settings", "settings", &["file@after:file.open"]));
    let mut copy = action("copy", "", &["edit"]);
    copy.role = Some("copy".into());
    menus.add_action(copy);
    let (commands, _scope) = commands(&["open", "recent", "close", "settings"]);

    let menu = menus.resolve("Main", &HashMap::new(), &commands);
    assert_eq!(
        shape(&menu),
        "file[recent open - settings - close] edit[copy]"
    );
}

#[test]
fn hides_by_when_and_disables_by_command_state() {
    let menus = MenuRegistry::new();
    menus.add_group(group("file", true, &["Main"]));
    menus.add_group(group("empty", true, &["Main"]));
    menus.add_action(action("open", "open", &["file"]));
    menus.add_action(action("missing", "not.registered", &["file"]));
    let mut quit = action("quit", "", &["file"]);
    quit.role = Some("quit".into());
    quit.when = Some(WhenExpr::parse("os != 'macos'").expect("when"));
    menus.add_action(quit);
    let (commands, _scope) = commands(&["open"]);

    let mac: HashMap<String, Value> = HashMap::from([("os".into(), json!("macos"))]);
    assert_eq!(
        shape(&menus.resolve("Main", &mac, &commands)),
        "file[open (missing)]"
    );
    let busy: HashMap<String, Value> =
        HashMap::from([("os".into(), json!("linux")), ("busy".into(), json!(true))]);
    assert_eq!(
        shape(&menus.resolve("Main", &busy, &commands)),
        "file[(open) (missing) quit]"
    );
}

#[test]
fn drops_empty_sections_and_survives_cycles() {
    let menus = MenuRegistry::new();
    menus.add_group(group("file", true, &["Main"]));
    menus.add_group(group("a", false, &["file"]));
    menus.add_group(group("b", false, &["file"]));
    menus.add_group(group("c", false, &["file"]));
    menus.add_action(action("one", "one", &["a"]));
    menus.add_action(action("two", "two", &["c"]));
    // A group placed inside itself never loops.
    menus.add_group(group("loop", true, &["file", "loop"]));
    menus.add_action(action("deep", "deep", &["loop"]));
    let (commands, _scope) = commands(&["one", "two", "deep"]);
    assert_eq!(
        shape(&menus.resolve("Main", &HashMap::new(), &commands)),
        "file[one - two - loop[deep]]"
    );
}

#[test]
fn replaces_by_id_and_removes_a_plugin() {
    let menus = MenuRegistry::new();
    menus.add_group(group("file", true, &["Main"]));
    menus.add_action(action("open", "open", &["file"]));
    menus.add_action(action("open", "open", &["file"]));
    let (commands, _scope) = commands(&["open"]);
    assert_eq!(
        shape(&menus.resolve("Main", &HashMap::new(), &commands)),
        "file[open]"
    );
    assert_eq!(menus.action("open").expect("action").command, "open");
    menus.remove_plugin(&platform());
    assert!(menus.resolve("Main", &HashMap::new(), &commands).is_empty());
}

#[test]
fn a_command_of_the_plugin_s_ui_is_on() {
    let menus = MenuRegistry::new();
    let (commands, _scope) = commands(&[]);
    menus.add_group(group("Vcs", false, &["Main"]));
    let plugin = PluginId::parse("com.example.git").expect("id");
    for (id, command) in [
        ("fetch", "com.example.git.commit.fetch"),
        ("other", "com.example.gitlab.fetch"),
        ("gone", "com.example.java.run"),
    ] {
        menus.add_action(ActionDef {
            plugin: plugin.clone(),
            ..action(id, command, &["Vcs"])
        });
    }
    let context: HashMap<String, Value> = HashMap::new();
    assert_eq!(
        shape(&menus.resolve("Main", &context, &commands)),
        "fetch (other) (gone)"
    );
}

#[test]
fn an_action_says_where_it_sits_shown_or_not() {
    let menus = MenuRegistry::new();
    menus.add_group(group("New", true, &["Tree"]));
    menus.add_group(group("New.Languages", false, &["New"]));
    menus.add_group(group("New.Java", true, &["New.Languages"]));
    menus.add_group(group("File", true, &["Bar"]));
    menus.add_group(group("Loop", true, &["Loop"]));
    let mut hidden = action("java", "x", &["New.Java"]);
    hidden.when = Some(WhenExpr::parse("never == 'so'").expect("when"));
    menus.add_action(hidden);
    menus.add_action(action("both", "x", &["Tree", "File"]));
    menus.add_action(action("nowhere", "x", &[]));
    menus.add_action(action("loop", "x", &["Loop"]));

    let shown = |id: &str| {
        menus.place(id, "Bar").map(|place| {
            let names: Vec<String> = place.submenus.into_iter().map(|(_, text)| text).collect();
            (place.menu, names.join(" "))
        })
    };
    assert_eq!(
        shown("java"),
        Some(("Tree".into(), "menu.New menu.New.Java".into())),
        "groups without a name are left out"
    );
    assert_eq!(shown("both"), Some(("Bar".into(), "menu.File".into())));
    assert_eq!(shown("nowhere"), None);
    assert_eq!(shown("loop"), None);
    assert_eq!(shown("unknown"), None);
}
