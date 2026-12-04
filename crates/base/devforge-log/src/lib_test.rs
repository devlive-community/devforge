use std::sync::{Arc, Mutex};

use devforge_base::PluginId;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

use super::{plugin_span, resolve_filter};

#[test]
fn environment_filter_overrides_the_configured_default() {
    let filter = resolve_filter("info", Some("warn,devforge_vfs=debug")).expect("valid");
    let rendered = filter.to_string();
    assert!(rendered.contains("devforge_vfs=debug"), "{rendered}");
    assert!(rendered.split(',').any(|part| part == "warn"), "{rendered}");
    let fallback = resolve_filter("info", Some("  ")).expect("valid");
    assert_eq!(fallback.to_string(), "info");
}

#[test]
fn rejects_invalid_filters_with_an_error_code() {
    let error = resolve_filter("info,[", None).expect_err("invalid");
    assert_eq!(error.code(), "log.filter.invalid");
}

#[derive(Default, Clone)]
struct Captured(Arc<Mutex<Vec<(String, String)>>>);

struct FieldVisitor<'a>(&'a mut Vec<(String, String)>);

impl Visit for FieldVisitor<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0
            .push((field.name().to_string(), format!("{value:?}")));
    }
}

impl<S: tracing::Subscriber> Layer<S> for Captured {
    fn on_new_span(&self, attrs: &Attributes<'_>, _id: &Id, _ctx: Context<'_, S>) {
        let mut spans = self.0.lock().expect("lock");
        let mut fields = Vec::new();
        attrs.record(&mut FieldVisitor(&mut fields));
        for (name, value) in fields {
            spans.push((format!("{}.{name}", attrs.metadata().name()), value));
        }
    }
}

#[test]
fn plugin_span_carries_the_plugin_id() {
    let captured = Captured::default();
    let subscriber = tracing_subscriber::registry().with(captured.clone());
    tracing::subscriber::with_default(subscriber, || {
        let plugin = PluginId::parse("org.devlive.devforge.maven").expect("valid");
        let _entered = plugin_span(&plugin).entered();
    });
    let spans = captured.0.lock().expect("lock").clone();
    assert_eq!(
        spans,
        vec![(
            "plugin.id".to_string(),
            "org.devlive.devforge.maven".to_string()
        )]
    );
}
