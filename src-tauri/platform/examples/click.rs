//! Click once at screen point (x, y): `cargo run --example click -- 640 25`. Used for UI checks.
#[cfg(target_os = "macos")]
fn main() {
    use core_graphics::event::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    use core_graphics::geometry::CGPoint;
    let args: Vec<f64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let (x, y) = (args[0], args[1]);
    let p = CGPoint::new(x, y);
    let src = || CGEventSource::new(CGEventSourceStateID::HIDSystemState).unwrap();
    for t in [CGEventType::MouseMoved, CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
        CGEvent::new_mouse_event(src(), t, p, CGMouseButton::Left).unwrap().post(CGEventTapLocation::HID);
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
