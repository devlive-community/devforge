use super::*;

#[test]
fn the_size_goes_through_the_steps_and_stops_at_the_ends() {
    assert_eq!(Zoom::In.from(100), 110);
    assert_eq!(Zoom::Out.from(100), 90);
    assert_eq!(Zoom::In.from(200), 200);
    assert_eq!(Zoom::Out.from(50), 50);
    assert_eq!(Zoom::Reset.from(175), 100);
    // A size typed in the settings.
    assert_eq!(Zoom::In.from(103), 110);
    assert_eq!(Zoom::Out.from(103), 100);
}
