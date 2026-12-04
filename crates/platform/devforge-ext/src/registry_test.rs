use serde_json::json;

use devforge_base::PluginId;

use super::{Extension, ExtensionPointDescriptor, ExtensionRegistry};
use crate::Order;

const FILE_TYPE: &str = "org.devlive.devforge.platform.fileType";
const FORMATTER: &str = "org.devlive.devforge.platform.formatter";

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("valid")
}

fn point(id: &str, dynamic: bool, declarative: bool) -> ExtensionPointDescriptor {
    ExtensionPointDescriptor {
        id: id.into(),
        owner: PluginId::platform(),
        dynamic,
        declarative,
    }
}

trait Formatter: Send + Sync {
    fn name(&self) -> &'static str;
}

struct JavaFormatter;
impl Formatter for JavaFormatter {
    fn name(&self) -> &'static str {
        "java"
    }
}

#[test]
fn readers_get_ordered_snapshots_that_survive_later_writes() {
    let registry = ExtensionRegistry::new();
    registry
        .declare(point(FILE_TYPE, true, true))
        .expect("declare");
    registry
        .register(
            FILE_TYPE,
            Extension::declared(plugin("java"), json!({"ext": "java"})).with_id("java"),
        )
        .expect("register");
    registry
        .register(
            FILE_TYPE,
            Extension::declared(plugin("maven"), json!({"name": "pom.xml"}))
                .with_id("pom")
                .with_order(Order::Before("java".into())),
        )
        .expect("register");

    let snapshot = registry.extensions(FILE_TYPE);
    let ids: Vec<_> = snapshot.iter().filter_map(|e| e.id.clone()).collect();
    assert_eq!(ids, ["pom", "java"]);

    registry.unregister_plugin(&plugin("maven"));
    assert_eq!(snapshot.len(), 2, "existing snapshot is immutable");
    assert_eq!(registry.extensions(FILE_TYPE).len(), 1);
    assert_eq!(registry.generation(FILE_TYPE), 4);
}

#[test]
fn downcasts_live_instances() {
    let registry = ExtensionRegistry::new();
    registry
        .declare(point(FORMATTER, true, false))
        .expect("declare");
    registry
        .register(
            FORMATTER,
            Extension::instance::<Box<dyn Formatter>>(plugin("java"), Box::new(JavaFormatter)),
        )
        .expect("register");
    let formatters = registry.instances::<Box<dyn Formatter>>(FORMATTER);
    assert_eq!(formatters.len(), 1);
    assert_eq!(formatters[0].name(), "java");
    assert!(registry.instances::<String>(FORMATTER).is_empty());

    let error = registry
        .register(FORMATTER, Extension::declared(plugin("x"), json!({})))
        .expect_err("not declarative");
    assert_eq!(error.code(), "ext.point.not-declarative");
}

#[test]
fn holds_extensions_until_their_point_is_declared() {
    let registry = ExtensionRegistry::new();
    registry
        .register(FILE_TYPE, Extension::declared(plugin("java"), json!({})))
        .expect("pending");
    assert!(registry.extensions(FILE_TYPE).is_empty());
    let change = registry
        .declare(point(FILE_TYPE, true, true))
        .expect("declare");
    assert_eq!(change.changed_points, [FILE_TYPE]);
    assert_eq!(registry.extensions(FILE_TYPE).len(), 1);
}

#[test]
fn removing_the_owner_parks_other_plugins_extensions() {
    let registry = ExtensionRegistry::new();
    let java = plugin("java");
    let point_id = "org.devlive.devforge.java.augmentProvider";
    registry
        .declare(ExtensionPointDescriptor {
            id: point_id.into(),
            owner: java.clone(),
            dynamic: true,
            declarative: true,
        })
        .expect("declare");
    registry
        .register(point_id, Extension::declared(plugin("lombok"), json!({})))
        .expect("register");

    let change = registry.unregister_plugin(&java);
    assert_eq!(change.removed_points, [point_id]);
    assert!(registry.descriptor(point_id).is_none());

    registry
        .declare(ExtensionPointDescriptor {
            id: point_id.into(),
            owner: java,
            dynamic: true,
            declarative: true,
        })
        .expect("redeclare");
    assert_eq!(registry.extensions(point_id).len(), 1, "lombok reattached");
}

#[test]
fn static_points_are_closed_after_startup() {
    let registry = ExtensionRegistry::new();
    let parser = "org.devlive.devforge.platform.parserDefinition";
    registry
        .declare(point(parser, false, false))
        .expect("declare");
    registry
        .register(parser, Extension::instance(plugin("java"), 1_u8))
        .expect("before freeze");
    assert!(!registry.can_unload(&plugin("java")));
    assert!(registry.can_unload(&plugin("maven")));

    registry.freeze_static();
    let error = registry
        .register(parser, Extension::instance(plugin("kotlin"), 2_u8))
        .expect_err("frozen");
    assert_eq!(error.code(), "ext.point.not-dynamic");
}

#[test]
fn validates_declarations_and_ids() {
    let registry = ExtensionRegistry::new();
    let foreign = ExtensionPointDescriptor {
        id: "org.devlive.devforge.java.thing".into(),
        owner: PluginId::platform(),
        dynamic: true,
        declarative: true,
    };
    assert_eq!(
        registry.declare(foreign).expect_err("prefix").code(),
        "ext.point.invalid-id"
    );

    registry
        .declare(point(FILE_TYPE, true, true))
        .expect("declare");
    assert_eq!(
        registry
            .declare(point(FILE_TYPE, true, true))
            .expect_err("dup")
            .code(),
        "ext.point.duplicate"
    );
    registry
        .register(
            FILE_TYPE,
            Extension::declared(plugin("a"), json!({})).with_id("x"),
        )
        .expect("first");
    assert_eq!(
        registry
            .register(
                FILE_TYPE,
                Extension::declared(plugin("b"), json!({})).with_id("x")
            )
            .expect_err("dup id")
            .code(),
        "ext.extension.duplicate-id"
    );
}

#[test]
fn removes_single_extensions() {
    let registry = ExtensionRegistry::new();
    let owner = PluginId::platform();
    let plugin = PluginId::parse("org.devlive.devforge.maven").expect("id");
    registry
        .declare(ExtensionPointDescriptor {
            id: "org.devlive.devforge.platform.things".into(),
            owner,
            dynamic: true,
            declarative: false,
        })
        .expect("declare");
    let point = "org.devlive.devforge.platform.things";
    registry
        .register(
            point,
            Extension::instance(plugin.clone(), 1_u32).with_id("a"),
        )
        .expect("a");
    registry
        .register(
            point,
            Extension::instance(plugin.clone(), 2_u32).with_id("b"),
        )
        .expect("b");
    registry
        .register(
            "org.devlive.devforge.later.point",
            Extension::instance(plugin.clone(), 3_u32),
        )
        .expect("pending");

    assert!(registry.unregister_extension(point, &plugin, Some("a")));
    assert!(!registry.unregister_extension(point, &plugin, Some("a")));
    assert_eq!(*registry.instances::<u32>(point)[0], 2);
    assert!(registry.unregister_extension("org.devlive.devforge.later.point", &plugin, None));
}
