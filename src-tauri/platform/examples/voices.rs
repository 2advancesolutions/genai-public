//! Checks the speech queue: two voices take turns, and `is_speaking` follows along.
//! Run: cargo run --example voices
use std::time::{Duration, Instant};

fn main() {
    let start = Instant::now();
    deskmind_platform::speak_as("Hi, GENIQ here.", Some("Samantha"), true);
    deskmind_platform::speak_as("And Navigator here.", Some("Daniel"), false);
    std::thread::sleep(Duration::from_millis(200));
    println!("speaking right after queueing: {}", deskmind_platform::is_speaking());
    while deskmind_platform::is_speaking() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let both = start.elapsed();
    println!("both lines finished after {:.1} s", both.as_secs_f32());
    deskmind_platform::speak_as("This gets cut off.", Some("Moira"), true);
    std::thread::sleep(Duration::from_millis(300));
    deskmind_platform::stop_speaking();
    std::thread::sleep(Duration::from_millis(200));
    println!("speaking after stop: {}", deskmind_platform::is_speaking());
}
