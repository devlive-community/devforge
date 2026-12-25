use std::time::Duration;

use devforge_base::PluginId;
use devforge_protocol::{Frame, Message, decode, in_proc_pair};

use super::{
    Alignment, Anchor, CHANGED, Layout, MAX_PANEL, MIN_PANEL, Panel, StatusBarWidget, ToolWindow,
    Workbench,
};

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn window(name: &str, anchor: Anchor) -> ToolWindow {
    ToolWindow {
        id: format!("org.devlive.devforge.{name}.main"),
        plugin: plugin(name),
        title: format!("toolwindow.{name}.title"),
        icon: None,
        anchor,
        has_view: false,
        module: None,
        webview: None,
        version: "1.0.0".into(),
        builtin: None,
        order: 0,
        button: true,
    }
}

fn widget(name: &str, order: i32) -> StatusBarWidget {
    StatusBarWidget {
        id: format!("org.devlive.devforge.{name}.widget"),
        plugin: plugin(name),
        alignment: Alignment::Right,
        text: format!("widget.{name}"),
        tooltip: None,
        order,
        module: None,
        version: "1.0.0".into(),
    }
}

fn layout(left: Option<&str>, left_size: u32) -> Layout {
    Layout {
        left: Panel {
            open: left.map(ToString::to_string),
            size: left_size,
        },
        ..Layout::default()
    }
}

#[test]
fn starts_empty_with_every_panel_closed() {
    let state = Workbench::new().state("w");
    assert!(state.tool_windows.is_empty());
    assert!(state.status_bar_widgets.is_empty());
    assert_eq!(state.layout, Layout::default());
    assert_eq!(state.layout.left.open, None);
}

#[test]
fn contributions_replace_by_id_and_leave_with_their_plugin() {
    let workbench = Workbench::new();
    workbench.add_tool_window(window("maven", Anchor::Right));
    let mut moved = window("maven", Anchor::Left);
    moved.title = "renamed".into();
    workbench.add_tool_window(moved.clone());
    workbench.add_tool_window(window("project", Anchor::Left));
    workbench.add_status_bar_widget(widget("git", 20));
    workbench.add_status_bar_widget(widget("maven", 10));
    let state = workbench.state("w");
    assert_eq!(state.tool_windows.len(), 2);
    assert!(state.tool_windows.contains(&moved));
    let order: Vec<_> = state.status_bar_widgets.iter().map(|w| w.order).collect();
    assert_eq!(order, vec![10, 20]);

    workbench.remove_plugin(&plugin("maven"));
    let state = workbench.state("w");
    assert_eq!(state.tool_windows, vec![window("project", Anchor::Left)]);
    assert_eq!(state.status_bar_widgets, vec![widget("git", 20)]);
}

#[test]
fn keeps_only_layouts_that_fit_the_contributions() {
    let workbench = Workbench::new();
    let project = window("project", Anchor::Left);
    let maven = window("maven", Anchor::Right);
    workbench.add_tool_window(project.clone());
    workbench.add_tool_window(maven.clone());

    let state = workbench.set_layout("w", layout(Some(&project.id), 300));
    assert_eq!(state.layout.left.open.as_deref(), Some(project.id.as_str()));
    assert_eq!(state.layout.left.size, 300);

    // A window on another anchor, or one nobody contributed, closes the panel.
    let state = workbench.set_layout("w", layout(Some(&maven.id), 300));
    assert_eq!(state.layout.left.open, None);
    let state = workbench.set_layout("w", layout(Some("org.devlive.devforge.gone.main"), 300));
    assert_eq!(state.layout.left.open, None);

    assert_eq!(
        workbench.set_layout("w", layout(None, 1)).layout.left.size,
        MIN_PANEL
    );
    assert_eq!(
        workbench
            .set_layout("w", layout(None, u32::MAX))
            .layout
            .left
            .size,
        MAX_PANEL
    );
}

#[test]
fn closes_the_panel_of_a_removed_tool_window() {
    let workbench = Workbench::new();
    let project = window("project", Anchor::Left);
    workbench.add_tool_window(project.clone());
    workbench.set_layout("w", layout(Some(&project.id), 300));
    workbench.remove_plugin(&project.plugin);
    assert_eq!(workbench.state("w").layout.left.open, None);
}

#[test]
fn tells_listening_sessions_about_changes() {
    let workbench = Workbench::new();
    let (page, core) = in_proc_pair();
    workbench.listen(core);
    workbench.add_tool_window(window("project", Anchor::Left));
    let frame = page
        .recv_frame(Some(Duration::from_secs(5)))
        .expect("receive")
        .expect("frame");
    let Frame::Text(text) = frame else {
        panic!("expected a text frame");
    };
    match decode(&text).expect("decode") {
        Message::Notification { method, .. } => assert_eq!(method, CHANGED),
        other => panic!("expected a notification, got {other:?}"),
    }
}

#[test]
fn every_window_has_its_own_layout() {
    let workbench = Workbench::new();
    let project = window("project", Anchor::Left);
    workbench.add_tool_window(project.clone());
    workbench.set_layout("project-1", layout(Some(&project.id), 300));
    assert_eq!(
        workbench.state("project-1").layout.left.open.as_deref(),
        Some(project.id.as_str())
    );
    // A window the user has not arranged opens the first tool window on the left.
    assert_eq!(
        workbench.state("project-2").layout.left.open.as_deref(),
        Some(project.id.as_str())
    );
    workbench.set_layout("project-2", Layout::default());
    assert_eq!(workbench.state("project-2").layout, Layout::default());
    workbench.forget("project-1");
    assert_eq!(
        workbench.state("project-1").layout.left.open.as_deref(),
        Some(project.id.as_str())
    );
}

#[test]
fn tool_windows_come_in_their_order_then_by_id() {
    let workbench = Workbench::new();
    let mut project = window("project", Anchor::Left);
    project.order = -100;
    workbench.add_tool_window(window("git", Anchor::Left));
    workbench.add_tool_window(window("ant", Anchor::Left));
    workbench.add_tool_window(project);
    let ids: Vec<String> = workbench
        .state("w")
        .tool_windows
        .into_iter()
        .map(|w| w.id)
        .collect();
    assert_eq!(
        ids,
        [
            "org.devlive.devforge.project.main",
            "org.devlive.devforge.ant.main",
            "org.devlive.devforge.git.main",
        ]
    );
}
