//! macOS: Spaces ("Desktop 1", "Desktop 2"), windows, permissions and setup checks.
//!
//! Public APIs are used wherever they exist. macOS has no public API for Spaces, so two
//! things use SkyLight (the private window-server library) and only ever *read*:
//! the list of desktops, the active desktop, and which desktop a window is on.
//! Switching desktops is done the way a person does it: by pressing the
//! "Switch to Desktop N" shortcut (Control+N), which needs Accessibility permission.
//! If SkyLight cannot be loaded, the app still works; it just can't tell desktops apart.

use super::*;
use anyhow::{Result, anyhow, bail};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::CGDisplay;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::window::{
    copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements, kCGWindowListOptionAll,
};
use std::ffi::c_void;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const OS: &str = "macos";

/// macOS menu bar height; windows are placed below it.
const MENU_BAR: f64 = 25.0;
/// Default key codes for the number keys 1..9 (used when turning the desktop shortcuts on).
const NUMBER_KEYS: [i64; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
const CONTROL: i64 = 0x40000;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
}

const HID_SYSTEM_STATE: i32 = 1;
const ANY_INPUT_EVENT: u32 = u32::MAX;
const ON_SCREEN_ONLY: u32 = 1;

pub fn focus() -> Focus {
    let idle_seconds = unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT_EVENT) };
    let mut f = Focus { front_pid: None, front_window: None, idle_seconds: idle_seconds.max(0.0) };
    // On-screen windows come back front to back; the first normal-layer window is the one in front.
    let Some(info) = copy_window_info(ON_SCREEN_ONLY | kCGWindowListExcludeDesktopElements, kCGNullWindowID) else {
        return f;
    };
    for item in info.iter() {
        let w = dict(*item);
        if number(&w, "kCGWindowLayer").unwrap_or(1.0) as i64 != 0 {
            continue;
        }
        let small = value(&w, "kCGWindowBounds")
            .and_then(|v| v.downcast::<CFDictionary>())
            .map(|b| {
                let b: Dict = unsafe { Dict::wrap_under_get_rule(b.as_concrete_TypeRef()) };
                number(&b, "Width").unwrap_or(0.0) < 150.0 || number(&b, "Height").unwrap_or(0.0) < 100.0
            })
            .unwrap_or(true);
        if small {
            continue;
        }
        f.front_pid = number(&w, "kCGWindowOwnerPID").map(|p| p as u32);
        f.front_window = number(&w, "kCGWindowNumber").map(|n| n as u64);
        break;
    }
    f
}

// ---------- SkyLight (read-only) ----------

type MainConnectionFn = unsafe extern "C" fn() -> i32;
type GetActiveSpaceFn = unsafe extern "C" fn(i32) -> u64;
type CopyManagedDisplaySpacesFn = unsafe extern "C" fn(i32) -> CFArrayRef;
type CopySpacesForWindowsFn = unsafe extern "C" fn(i32, i32, CFArrayRef) -> CFArrayRef;

struct Sky {
    conn: i32,
    active_space: GetActiveSpaceFn,
    display_spaces: CopyManagedDisplaySpacesFn,
    spaces_for_windows: CopySpacesForWindowsFn,
}

fn sky() -> Option<&'static Sky> {
    static SKY: OnceLock<Option<Sky>> = OnceLock::new();
    SKY.get_or_init(|| unsafe {
        let lib = libc::dlopen(
            c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(),
            libc::RTLD_LAZY,
        );
        if lib.is_null() {
            return None;
        }
        let sym = |name: &std::ffi::CStr| {
            let p = libc::dlsym(lib, name.as_ptr());
            if p.is_null() { None } else { Some(p) }
        };
        let main_conn: MainConnectionFn = std::mem::transmute(sym(c"SLSMainConnectionID")?);
        Some(Sky {
            conn: main_conn(),
            active_space: std::mem::transmute::<*mut c_void, GetActiveSpaceFn>(sym(c"SLSGetActiveSpace")?),
            display_spaces: std::mem::transmute::<*mut c_void, CopyManagedDisplaySpacesFn>(sym(
                c"SLSCopyManagedDisplaySpaces",
            )?),
            spaces_for_windows: std::mem::transmute::<*mut c_void, CopySpacesForWindowsFn>(sym(
                c"SLSCopySpacesForWindows",
            )?),
        })
    })
    .as_ref()
}

type Dict = CFDictionary<CFString, CFType>;

fn dict(ptr: *const c_void) -> Dict {
    unsafe { Dict::wrap_under_get_rule(ptr as CFDictionaryRef) }
}

fn value(d: &Dict, key: &str) -> Option<CFType> {
    d.find(CFString::new(key)).map(|v| (*v).clone())
}

fn number(d: &Dict, key: &str) -> Option<f64> {
    value(d, key)?.downcast::<CFNumber>()?.to_f64()
}

/// Every user desktop in Mission Control order (all displays, full-screen apps left out),
/// as SkyLight space ids. Desktop N is `list[N - 1]`.
fn user_spaces() -> Vec<u64> {
    let Some(s) = sky() else { return vec![] };
    let raw = unsafe { (s.display_spaces)(s.conn) };
    if raw.is_null() {
        return vec![];
    }
    let displays: CFArray<*const c_void> = unsafe { CFArray::wrap_under_create_rule(raw) };
    let mut out = vec![];
    for d in displays.iter() {
        let display = dict(*d);
        let Some(spaces) = value(&display, "Spaces").and_then(|v| v.downcast::<CFArray>()) else {
            continue;
        };
        for sp in spaces.iter() {
            let space = dict(*sp);
            // type 0 = a normal desktop, 4 = a full-screen app
            if number(&space, "type").unwrap_or(0.0) as i64 != 0 {
                continue;
            }
            if let Some(id) = number(&space, "ManagedSpaceID").or_else(|| number(&space, "id64")) {
                out.push(id as u64);
            }
        }
    }
    out
}

fn active_space() -> Option<u64> {
    let s = sky()?;
    let id = unsafe { (s.active_space)(s.conn) };
    (id != 0).then_some(id)
}

fn space_of_window(window_id: u64) -> Option<u64> {
    let s = sky()?;
    let ids = CFArray::from_CFTypes(&[CFNumber::from(window_id as i64)]);
    let raw = unsafe { (s.spaces_for_windows)(s.conn, 0x7, ids.as_concrete_TypeRef()) };
    if raw.is_null() {
        return None;
    }
    let spaces: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(raw) };
    let first = spaces.iter().next()?;
    first.downcast::<CFNumber>()?.to_i64().map(|v| v as u64)
}

pub fn desktops() -> Desktops {
    let spaces = user_spaces();
    let current = active_space().and_then(|a| spaces.iter().position(|s| *s == a)).map(|i| i + 1);
    Desktops { count: spaces.len(), current }
}

// ---------- settings that GENIQ depends on ----------

fn defaults_export(domain: &str) -> Option<plist::Value> {
    let out = Command::new("/usr/bin/defaults").args(["export", domain, "-"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    plist::Value::from_reader_xml(&out.stdout[..]).ok()
}

struct HotKey {
    keycode: u16,
    flags: u64,
}

/// The "Switch to Desktop n" shortcut, if it is turned on. Ids 118.. are Desktop 1..
fn desktop_hotkeys(upto: usize) -> Vec<Option<HotKey>> {
    let prefs = defaults_export("com.apple.symbolichotkeys");
    let keys = prefs
        .as_ref()
        .and_then(|p| p.as_dictionary())
        .and_then(|d| d.get("AppleSymbolicHotKeys"))
        .and_then(|v| v.as_dictionary());
    (1..=upto)
        .map(|n| {
            let entry = keys?.get(&(117 + n).to_string())?.as_dictionary()?;
            let enabled = entry.get("enabled").and_then(|e| {
                e.as_boolean().or_else(|| e.as_signed_integer().map(|i| i != 0))
            })?;
            if !enabled {
                return None;
            }
            let params = entry.get("value")?.as_dictionary()?.get("parameters")?.as_array()?;
            Some(HotKey {
                keycode: params.get(1)?.as_signed_integer()? as u16,
                flags: params.get(2)?.as_signed_integer()? as u64,
            })
        })
        .collect()
}

fn rearranges_spaces() -> bool {
    let out = Command::new("/usr/bin/defaults").args(["read", "com.apple.dock", "mru-spaces"]).output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim() != "0",
        _ => true, // not set means the macOS default, which is "on"
    }
}

fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn can_switch_desktops(needed: usize) -> bool {
    trusted()
        && sky().is_some()
        && desktops().count >= needed
        && desktop_hotkeys(needed).iter().all(|k| k.is_some())
}

pub fn checks(needed: usize) -> Vec<Check> {
    let needed = needed.max(1);
    let mut list = vec![];

    list.push(match chrome_path() {
        Some(_) => Check::ok("chrome", "Google Chrome is installed"),
        None => Check::problem(
            "chrome",
            "Install Google Chrome",
            "GENIQ opens your browsers in Google Chrome, with a separate Chrome data folder for each profile.",
            Some(("installChrome", "Get Chrome")),
        ),
    });

    list.push(if trusted() {
        Check::ok("accessibility", "GENIQ can switch desktops")
    } else {
        Check::problem(
            "accessibility",
            "Let GENIQ switch desktops",
            "macOS needs your OK before GENIQ can press the Switch to Desktop keys for you. Click the button, turn GENIQ on in the list, then come back.",
            Some(("accessibility", "Open Accessibility settings")),
        )
    });

    let d = desktops();
    list.push(if sky().is_none() {
        Check::problem(
            "desktops",
            "GENIQ can't read your desktops",
            "This version of macOS doesn't let GENIQ see your desktops, so all browsers will open on the desktop you're on.",
            None,
        )
    } else if d.count >= needed {
        Check::ok("desktops", &format!("You have {} desktops", d.count))
    } else {
        Check::problem(
            "desktops",
            &format!("Add Desktop {needed}"),
            "Your layout uses more desktops than you have. Open Mission Control and click + at the top right to add one.",
            Some(("missionControl", "Open Mission Control")),
        )
    });

    let missing: Vec<String> = desktop_hotkeys(needed)
        .iter()
        .enumerate()
        .filter(|(_, k)| k.is_none())
        .map(|(i, _)| (i + 1).to_string())
        .collect();
    list.push(if missing.is_empty() {
        Check::ok("shortcuts", "The Switch to Desktop shortcuts are on")
    } else {
        Check::problem(
            "shortcuts",
            "Turn on the desktop shortcuts",
            &format!(
                "GENIQ moves between desktops with Control+1, Control+2 and so on. These are off now: Desktop {}. GENIQ can turn them on (the same as ticking them in Keyboard Shortcuts, Mission Control).",
                missing.join(", Desktop ")
            ),
            Some(("enableShortcuts", "Turn them on for me")),
        )
    });

    list.push(if rearranges_spaces() {
        Check::problem(
            "rearrange",
            "Keep your desktops in order",
            "macOS is set to rearrange desktops by most recent use, so Desktop 2 can swap places. GENIQ can turn that off; the Dock restarts for a second.",
            Some(("rearrangeOff", "Turn it off for me")),
        )
    } else {
        Check::ok("rearrange", "Your desktops stay in order")
    });

    list
}

// ---------- switching desktops ----------

fn post_key(source: &CGEventSource, keycode: u16, down: bool, flags: CGEventFlags) -> Result<()> {
    let event = CGEvent::new_keyboard_event(source.clone(), keycode, down)
        .map_err(|_| anyhow!("macOS refused to create a key event"))?;
    event.set_flags(flags);
    event.post(CGEventTapLocation::HID);
    Ok(())
}

/// Press a shortcut the way a person would: modifier keys down, the key, modifier keys up.
fn press(hotkey: &HotKey) -> Result<()> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| anyhow!("macOS refused to create a keyboard source"))?;
    let flags = CGEventFlags::from_bits_truncate(hotkey.flags);
    let modifiers: Vec<u16> = [
        (CGEventFlags::CGEventFlagControl, 59u16),
        (CGEventFlags::CGEventFlagShift, 56),
        (CGEventFlags::CGEventFlagAlternate, 58),
        (CGEventFlags::CGEventFlagCommand, 55),
    ]
    .iter()
    .filter(|(f, _)| flags.contains(*f))
    .map(|(_, k)| *k)
    .collect();
    for m in &modifiers {
        post_key(&source, *m, true, flags)?;
    }
    post_key(&source, hotkey.keycode, true, flags)?;
    sleep(Duration::from_millis(15));
    post_key(&source, hotkey.keycode, false, flags)?;
    for m in modifiers.iter().rev() {
        post_key(&source, *m, false, CGEventFlags::empty())?;
    }
    Ok(())
}

pub fn switch_to_desktop(n: usize) -> Result<()> {
    if n == 0 {
        bail!("Desktops are numbered from 1.");
    }
    if sky().is_none() {
        bail!("This version of macOS doesn't let GENIQ see your desktops.");
    }
    let spaces = user_spaces();
    let Some(&target) = spaces.get(n - 1) else {
        bail!("Desktop {n} doesn't exist yet. Open Mission Control and click + to add it.");
    };
    if active_space() == Some(target) {
        return Ok(());
    }
    if !trusted() {
        bail!("GENIQ needs Accessibility permission to switch desktops.");
    }
    let Some(Some(hotkey)) = desktop_hotkeys(n).pop() else {
        bail!("The Switch to Desktop {n} shortcut is turned off.");
    };
    press(&hotkey)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(3000) {
        sleep(Duration::from_millis(60));
        if active_space() == Some(target) {
            // let the slide animation finish so new windows land on the new desktop
            sleep(Duration::from_millis(450));
            return Ok(());
        }
    }
    bail!("macOS didn't switch to Desktop {n}.")
}

// ---------- windows and screen ----------

pub fn windows_of(pid: u32) -> Vec<NativeWindow> {
    let Some(info) = copy_window_info(kCGWindowListOptionAll | kCGWindowListExcludeDesktopElements, kCGNullWindowID)
    else {
        return vec![];
    };
    let spaces = user_spaces();
    let mut out = vec![];
    for item in info.iter() {
        let w = dict(*item);
        if number(&w, "kCGWindowOwnerPID").map(|p| p as u32) != Some(pid) {
            continue;
        }
        if number(&w, "kCGWindowLayer").unwrap_or(1.0) as i64 != 0 {
            continue;
        }
        let Some(b) = value(&w, "kCGWindowBounds").and_then(|v| v.downcast::<CFDictionary>()) else {
            continue;
        };
        let b: Dict = unsafe { Dict::wrap_under_get_rule(b.as_concrete_TypeRef()) };
        let bounds = Rect {
            x: number(&b, "X").unwrap_or(0.0),
            y: number(&b, "Y").unwrap_or(0.0),
            width: number(&b, "Width").unwrap_or(0.0),
            height: number(&b, "Height").unwrap_or(0.0),
        };
        if bounds.width < 150.0 || bounds.height < 100.0 {
            continue;
        }
        let Some(id) = number(&w, "kCGWindowNumber").map(|v| v as u64) else { continue };
        let on_screen = value(&w, "kCGWindowIsOnscreen")
            .and_then(|v| v.downcast::<CFBoolean>())
            .map(bool::from)
            .unwrap_or(false);
        let desktop = space_of_window(id).and_then(|s| spaces.iter().position(|x| *x == s)).map(|i| i + 1);
        out.push(NativeWindow { id, bounds, desktop, on_current_desktop: on_screen });
    }
    out
}

pub fn main_screen() -> Rect {
    let b = CGDisplay::main().bounds();
    Rect {
        x: b.origin.x,
        y: b.origin.y + MENU_BAR,
        width: b.size.width,
        height: (b.size.height - MENU_BAR).max(200.0),
    }
}

// ---------- fixes and helpers ----------

fn run(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !status.success() {
        bail!("{program} failed");
    }
    Ok(())
}

pub fn run_fix(action: &str, needed: usize) -> Result<()> {
    match action {
        "accessibility" => {
            let key = CFString::new("AXTrustedCheckOptionPrompt");
            let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
            unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) };
            open_external("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        }
        "missionControl" => run("/usr/bin/open", &["-a", "Mission Control"]),
        "keyboardShortcuts" => open_external("x-apple.systempreferences:com.apple.Keyboard-Settings.extension"),
        "enableShortcuts" => {
            let current = desktop_hotkeys(needed.clamp(2, 9));
            for (i, key) in current.iter().enumerate() {
                if key.is_some() {
                    continue; // already on; keep whatever keys the user chose
                }
                let entry = format!(
                    "<dict><key>enabled</key><true/><key>value</key><dict><key>parameters</key><array><integer>65535</integer><integer>{}</integer><integer>{CONTROL}</integer></array><key>type</key><string>standard</string></dict></dict>",
                    NUMBER_KEYS[i]
                );
                run(
                    "/usr/bin/defaults",
                    &["write", "com.apple.symbolichotkeys", "AppleSymbolicHotKeys", "-dict-add", &(118 + i).to_string(), &entry],
                )?;
            }
            // Tell macOS to reload keyboard shortcuts without logging out.
            run("/System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings", &["-u"])
        }
        "rearrangeOff" => {
            run("/usr/bin/defaults", &["write", "com.apple.dock", "mru-spaces", "-bool", "false"])?;
            run("/usr/bin/killall", &["Dock"])
        }
        "installChrome" => open_external("https://www.google.com/chrome/"),
        other => bail!("Unknown fix: {other}"),
    }
}

/// The voices installed on this Mac (read once).
fn installed_voices() -> &'static Vec<String> {
    static V: OnceLock<Vec<String>> = OnceLock::new();
    V.get_or_init(|| {
        Command::new("/usr/bin/say")
            .args(["-v", "?"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split("  ").next().map(|s| s.trim().to_string())).collect())
            .unwrap_or_default()
    })
}

/// The command that says `text`, in `voice` when that voice is installed.
pub fn tts_command(text: &str, voice: Option<&str>) -> Option<Command> {
    let mut c = Command::new("/usr/bin/say");
    if let Some(v) = voice.filter(|v| installed_voices().iter().any(|i| i == v)) {
        c.args(["-v", v]);
    }
    c.arg(text).stdout(Stdio::null()).stderr(Stdio::null());
    Some(c)
}

pub fn chrome_path() -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")];
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(PathBuf::from(home).join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"));
    }
    candidates.into_iter().find(|p| p.exists())
}

/// Start Chrome as its own app (not as a child of GENIQ), so it keeps running if GENIQ quits.
pub fn launch_chrome(args: &[String]) -> Result<()> {
    let binary = chrome_path().ok_or_else(|| anyhow!("Google Chrome is not installed."))?;
    // .../Google Chrome.app/Contents/MacOS/Google Chrome -> .../Google Chrome.app
    let bundle = binary
        .ancestors()
        .nth(3)
        .ok_or_else(|| anyhow!("Unexpected Chrome location"))?
        .to_path_buf();
    let mut cmd = Command::new("/usr/bin/open");
    cmd.arg("-n").arg("-a").arg(bundle).arg("--args").args(args);
    let status = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !status.success() {
        bail!("macOS couldn't start Chrome.");
    }
    Ok(())
}

pub fn screenshot(path: &std::path::Path) -> Result<()> {
    let ok = Command::new("/usr/sbin/screencapture").arg("-x").arg(path).status()?.success();
    if !ok || !path.exists() {
        bail!("macOS didn't take the screenshot. Allow GENIQ under Privacy & Security → Screen Recording, then reopen GENIQ.");
    }
    Ok(())
}

pub fn open_external(target: &str) -> Result<()> {
    run("/usr/bin/open", &[target])
}
