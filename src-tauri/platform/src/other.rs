//! Other systems (Linux): no desktop switching yet; browsers open on the current desktop.

use super::*;
use anyhow::{Result, anyhow, bail};
use std::process::{Command, Stdio};

pub const OS: &str = "other";

pub fn desktops() -> Desktops {
    Desktops { count: 1, current: Some(1) }
}

pub fn can_switch_desktops(needed: usize) -> bool {
    needed <= 1
}

pub fn checks(_needed: usize) -> Vec<Check> {
    vec![Check::problem(
        "desktops",
        "Desktops aren't supported on this system yet",
        "All browsers open on the desktop you're on.",
        None,
    )]
}

pub fn switch_to_desktop(n: usize) -> Result<()> {
    if n == 1 { Ok(()) } else { bail!("Switching desktops isn't supported on this system yet.") }
}

pub fn windows_of(_pid: u32) -> Vec<NativeWindow> {
    vec![]
}

pub fn focus() -> Focus {
    Focus::default()
}

pub fn main_screen() -> Rect {
    Rect { x: 0.0, y: 0.0, width: 1600.0, height: 900.0 }
}

pub fn run_fix(action: &str, _needed: usize) -> Result<()> {
    bail!("Unknown fix: {action}")
}

pub fn tts_command(_text: &str, _voice: Option<&str>) -> Option<Command> {
    None
}

pub fn chrome_path() -> Option<PathBuf> {
    ["/usr/bin/google-chrome", "/usr/bin/google-chrome-stable", "/usr/bin/chromium"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

pub fn launch_chrome(args: &[String]) -> Result<()> {
    let exe = chrome_path().ok_or_else(|| anyhow!("Google Chrome is not installed."))?;
    Command::new(exe).args(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

pub fn screenshot(_path: &std::path::Path) -> Result<()> {
    bail!("Screen screenshots aren't supported on this system yet.")
}

pub fn open_external(target: &str) -> Result<()> {
    Command::new("xdg-open").arg(target).spawn()?;
    Ok(())
}
