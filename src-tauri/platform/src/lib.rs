//! GENIQ's platform layer.
//!
//! Everything that is different between macOS and Windows lives here, behind one small API:
//! desktops (macOS "Spaces" / Windows virtual desktops), the windows a process owns, the usable
//! screen area, setup checks, and a few system helpers. The rest of the app never uses `cfg`.
//!
//! Desktops are numbered from 1, the way people say them: "Desktop 1", "Desktop 2".

use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// How far apart two rectangles are (sum of edge differences). Used to match the windows
    /// Chrome reports with the windows the operating system reports.
    pub fn distance(&self, other: &Rect) -> f64 {
        (self.x - other.x).abs()
            + (self.y - other.y).abs()
            + (self.width - other.width).abs()
            + (self.height - other.height).abs()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Desktops {
    /// How many desktops exist.
    pub count: usize,
    /// The desktop the user is on now, if it can be told.
    pub current: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeWindow {
    pub id: u64,
    pub bounds: Rect,
    pub desktop: Option<usize>,
    pub on_current_desktop: bool,
}

/// What the person is looking at right now, and how long since they last touched the keyboard or mouse.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Focus {
    /// Process that owns the front window.
    pub front_pid: Option<u32>,
    /// The front window's id (same id space as `NativeWindow::id`).
    pub front_window: Option<u64>,
    pub idle_seconds: f64,
}

/// One item on the setup checklist.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub ok: bool,
    pub title: String,
    pub detail: String,
    /// Action id for `run_fix`, when the app can fix it or open the right settings page.
    pub fix: Option<String>,
    pub fix_label: Option<String>,
}

impl Check {
    pub fn ok(id: &str, title: &str) -> Self {
        Check { id: id.into(), ok: true, title: title.into(), detail: String::new(), fix: None, fix_label: None }
    }
    pub fn problem(id: &str, title: &str, detail: &str, fix: Option<(&str, &str)>) -> Self {
        Check {
            id: id.into(),
            ok: false,
            title: title.into(),
            detail: detail.into(),
            fix: fix.map(|f| f.0.into()),
            fix_label: fix.map(|f| f.1.into()),
        }
    }
}

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as imp;

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as imp;

#[cfg(not(any(target_os = "macos", windows)))]
mod other;
#[cfg(not(any(target_os = "macos", windows)))]
use other as imp;

/// "macos", "windows" or "other".
pub fn os_name() -> &'static str {
    imp::OS
}

/// Setup checklist. `desktops_needed` is the highest desktop number the layout uses.
pub fn checks(desktops_needed: usize) -> Vec<Check> {
    imp::checks(desktops_needed)
}

/// True when the app is allowed and able to switch desktops for a layout that needs this many.
pub fn can_switch_desktops(desktops_needed: usize) -> bool {
    imp::can_switch_desktops(desktops_needed)
}

pub fn desktops() -> Desktops {
    imp::desktops()
}

/// Switch to desktop `n` (1-based) and wait until the switch has finished. Blocking.
pub fn switch_to_desktop(n: usize) -> anyhow::Result<()> {
    imp::switch_to_desktop(n)
}

/// Normal-size windows owned by process `pid`, with the desktop each one is on.
pub fn windows_of(pid: u32) -> Vec<NativeWindow> {
    imp::windows_of(pid)
}

/// The front window and the idle time, for time tracking.
pub fn focus() -> Focus {
    imp::focus()
}

/// The area of the main screen that windows should use, in the same units Chrome uses.
pub fn main_screen() -> Rect {
    imp::main_screen()
}

/// Run a fix from the setup checklist (opens settings, or changes the setting when that is safe).
pub fn run_fix(action: &str, desktops_needed: usize) -> anyhow::Result<()> {
    imp::run_fix(action, desktops_needed)
}

/// Say something out loud with the system voice, interrupting anything being said. Returns at once.
pub fn speak(text: &str) {
    speak_as(text, None, true)
}

/// Say something in a given voice. `interrupt` stops what's being said now; otherwise it waits
/// its turn, so a team of voices can take turns.
pub fn speak_as(text: &str, voice: Option<&str>, interrupt: bool) {
    speech::say(text, voice, interrupt)
}

/// True while something is being said (or waiting to be said).
pub fn is_speaking() -> bool {
    speech::busy()
}

pub fn stop_speaking() {
    speech::stop()
}

/// One voice at a time: a queue and a worker thread that runs the system's speech command.
mod speech {
    use std::collections::VecDeque;
    use std::process::Child;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    use std::time::Duration;

    struct Speech {
        queue: Mutex<VecDeque<(String, Option<String>)>>,
        ready: Condvar,
        current: Mutex<Option<Child>>,
        talking: AtomicBool,
    }

    fn speech() -> &'static Speech {
        static S: OnceLock<&'static Speech> = OnceLock::new();
        S.get_or_init(|| {
            let s: &'static Speech = Box::leak(Box::new(Speech {
                queue: Mutex::new(VecDeque::new()),
                ready: Condvar::new(),
                current: Mutex::new(None),
                talking: AtomicBool::new(false),
            }));
            std::thread::spawn(move || loop {
                let job = {
                    let mut q = s.queue.lock().unwrap();
                    while q.is_empty() {
                        s.talking.store(false, Ordering::SeqCst);
                        q = s.ready.wait(q).unwrap();
                    }
                    s.talking.store(true, Ordering::SeqCst);
                    q.pop_front().unwrap()
                };
                let child = super::imp::tts_command(&job.0, job.1.as_deref()).and_then(|mut c| c.spawn().ok());
                *s.current.lock().unwrap() = child;
                loop {
                    std::thread::sleep(Duration::from_millis(60));
                    let mut cur = s.current.lock().unwrap();
                    match cur.as_mut() {
                        Some(c) => {
                            if !matches!(c.try_wait(), Ok(None)) {
                                *cur = None;
                                break;
                            }
                        }
                        None => break,
                    }
                }
            });
            s
        })
    }

    pub fn say(text: &str, voice: Option<&str>, interrupt: bool) {
        let s = speech();
        if interrupt {
            stop();
        }
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        s.talking.store(true, Ordering::SeqCst);
        s.queue.lock().unwrap().push_back((text.to_string(), voice.map(String::from)));
        s.ready.notify_one();
    }

    pub fn stop() {
        let s = speech();
        s.queue.lock().unwrap().clear();
        if let Some(mut c) = s.current.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn busy() -> bool {
        let s = speech();
        s.talking.load(Ordering::SeqCst) || !s.queue.lock().unwrap().is_empty()
    }
}

/// Where Google Chrome is installed, if it is.
pub fn chrome_path() -> Option<PathBuf> {
    imp::chrome_path()
}

/// Start Google Chrome with these arguments, as its own app (it keeps running if GENIQ quits).
pub fn launch_chrome(args: &[String]) -> anyhow::Result<()> {
    imp::launch_chrome(args)
}

/// Save a picture of the whole screen as PNG. On macOS this needs Screen Recording permission
/// (macOS asks the first time).
pub fn screenshot(path: &std::path::Path) -> anyhow::Result<()> {
    imp::screenshot(path)
}

/// Open a web address or a file with the system's default handler.
pub fn open_external(target: &str) -> anyhow::Result<()> {
    imp::open_external(target)
}
