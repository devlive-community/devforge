use std::sync::Arc;

use devforge_store::Store;

use super::*;

const SCREEN: Area = Area {
    x: 0.0,
    y: 0.0,
    width: 1440.0,
    height: 900.0,
};

fn bounds(x: f64, y: f64, width: f64, height: f64) -> Bounds {
    Bounds {
        x,
        y,
        width,
        height,
        maximized: false,
    }
}

fn states() -> WindowStates {
    WindowStates::new(Arc::new(Store::in_memory().expect("store"))).expect("states")
}

#[test]
fn a_window_without_a_saved_place_is_centered_at_its_default_size() {
    let placement = Placement::of(None, &[SCREEN], (1280.0, 800.0), (800.0, 560.0));
    assert_eq!(
        placement,
        Placement {
            width: 1280.0,
            height: 800.0,
            position: None,
            maximized: false
        }
    );
}

#[test]
fn a_saved_place_on_a_screen_is_used() {
    let saved = Bounds {
        maximized: true,
        ..bounds(100.0, 50.0, 1000.0, 700.0)
    };
    let placement = Placement::of(Some(&saved), &[SCREEN], (1280.0, 800.0), (800.0, 560.0));
    assert_eq!(placement.position, Some((100.0, 50.0)));
    assert_eq!((placement.width, placement.height), (1000.0, 700.0));
    assert!(placement.maximized);
}

#[test]
fn a_place_no_screen_shows_is_centered_with_its_size() {
    // On a monitor that was to the right and is gone.
    let saved = bounds(1600.0, 100.0, 1000.0, 700.0);
    let placement = Placement::of(Some(&saved), &[SCREEN], (1280.0, 800.0), (800.0, 560.0));
    assert_eq!(placement.position, None);
    assert_eq!((placement.width, placement.height), (1000.0, 700.0));
}

#[test]
fn a_title_bar_above_the_screen_is_not_reachable() {
    let saved = bounds(100.0, -200.0, 1000.0, 700.0);
    let placement = Placement::of(Some(&saved), &[SCREEN], (1280.0, 800.0), (800.0, 560.0));
    assert_eq!(placement.position, None);
}

#[test]
fn a_place_on_a_second_screen_is_used() {
    let second = Area {
        x: 1440.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };
    let saved = bounds(1600.0, 100.0, 1000.0, 700.0);
    let placement = Placement::of(
        Some(&saved),
        &[SCREEN, second],
        (1280.0, 800.0),
        (800.0, 560.0),
    );
    assert_eq!(placement.position, Some((1600.0, 100.0)));
}

#[test]
fn sizes_fit_the_largest_screen_and_the_minimum() {
    let huge = bounds(0.0, 0.0, 5000.0, 3000.0);
    let placement = Placement::of(Some(&huge), &[SCREEN], (1280.0, 800.0), (800.0, 560.0));
    assert_eq!((placement.width, placement.height), (1440.0, 900.0));
    let tiny = bounds(0.0, 0.0, 10.0, 10.0);
    let placement = Placement::of(Some(&tiny), &[SCREEN], (1280.0, 800.0), (800.0, 560.0));
    assert_eq!((placement.width, placement.height), (800.0, 560.0));
}

#[test]
fn places_are_written_on_flush() {
    let store = Arc::new(Store::in_memory().expect("store"));
    let states = WindowStates::new(Arc::clone(&store)).expect("states");
    let key = project_key("/work/app");
    states.track(&key, bounds(10.0, 20.0, 900.0, 600.0));
    assert_eq!(states.get(&key), Some(bounds(10.0, 20.0, 900.0, 600.0)));
    states.flush().expect("flush");

    let reopened = WindowStates::new(store).expect("states");
    assert_eq!(reopened.get(&key), Some(bounds(10.0, 20.0, 900.0, 600.0)));
    assert_eq!(reopened.get(WELCOME_KEY), None);
}

#[test]
fn maximizing_keeps_the_place() {
    let states = states();
    states.track(WELCOME_KEY, bounds(10.0, 20.0, 900.0, 600.0));
    states.track_maximized(WELCOME_KEY, true);
    assert_eq!(
        states.get(WELCOME_KEY),
        Some(Bounds {
            maximized: true,
            ..bounds(10.0, 20.0, 900.0, 600.0)
        })
    );
    // A window never placed has nothing to keep.
    states.track_maximized("other", true);
    assert_eq!(states.get("other"), None);
}

#[test]
fn open_projects_keep_their_order_and_window() {
    let states = states();
    assert!(states.open_windows().is_empty());
    let windows = [vec!["/b".to_string(), "/c".into()], vec!["/a".into()]];
    states.set_open_windows(&windows).expect("set");
    assert_eq!(states.open_windows(), windows);
    states.set_open_windows(&[]).expect("clear");
    assert!(states.open_windows().is_empty());
}
