//! Read-only check of the platform layer: `cargo run --example probe [pid]`.
fn main() {
    println!("os: {}", deskmind_platform::os_name());
    println!("desktops: {:?}", deskmind_platform::desktops());
    println!("main screen: {:?}", deskmind_platform::main_screen());
    println!("chrome: {:?}", deskmind_platform::chrome_path());
    println!("can switch for 2 desktops: {}", deskmind_platform::can_switch_desktops(2));
    for c in deskmind_platform::checks(2) {
        println!("  [{}] {} {}", if c.ok { "ok" } else { "!!" }, c.title, c.fix_label.unwrap_or_default());
    }
    if let Some(pid) = std::env::args().nth(1).and_then(|a| a.parse().ok()) {
        for w in deskmind_platform::windows_of(pid) {
            println!("  window {:?}", w);
        }
    }
}
