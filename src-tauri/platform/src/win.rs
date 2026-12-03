//! Windows: virtual desktops, windows, and setup checks.
//!
//! Which desktop a window is on, and switching desktops, go through the `winvd` crate.
//! It wraps Windows' internal virtual-desktop interfaces, which Microsoft does not document
//! and can change in a Windows update; winvd 0.0.49 needs Windows 11 24H2 (26100.2605) or newer.
//! Windows positions are read with standard Win32 calls and need no special permission.

use super::*;
use anyhow::{Result, anyhow, bail};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

pub const OS: &str = "windows";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn vd<T>(r: std::result::Result<T, winvd::Error>) -> Result<T> {
    r.map_err(|e| anyhow!("Windows desktops: {e:?}"))
}

pub fn desktops() -> Desktops {
    let count = winvd::get_desktop_count().map(|c| c as usize).unwrap_or(0);
    let current = winvd::get_current_desktop().and_then(|d| d.get_index()).ok().map(|i| i as usize + 1);
    Desktops { count, current }
}

pub fn can_switch_desktops(needed: usize) -> bool {
    desktops().count >= needed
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
    list.push(match winvd::get_desktop_count() {
        Err(_) => Check::problem(
            "desktops",
            "GENIQ can't read your desktops",
            "Desktop switching needs Windows 11 version 24H2 or newer. Until then, all browsers open on the desktop you're on.",
            None,
        ),
        Ok(count) if count as usize >= needed => Check::ok("desktops", &format!("You have {count} desktops")),
        Ok(_) => Check::problem(
            "desktops",
            &format!("Add Desktop {needed}"),
            "Your layout uses more desktops than you have. GENIQ can add them, or press Windows+Ctrl+D.",
            Some(("createDesktops", "Add them for me")),
        ),
    });
    list
}

pub fn switch_to_desktop(n: usize) -> Result<()> {
    if n == 0 {
        bail!("Desktops are numbered from 1.");
    }
    let d = desktops();
    if d.current == Some(n) {
        return Ok(());
    }
    if n > d.count {
        bail!("Desktop {n} doesn't exist yet. Press Windows+Ctrl+D to add one.");
    }
    vd(winvd::switch_desktop((n - 1) as u32))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2500) {
        sleep(Duration::from_millis(50));
        if desktops().current == Some(n) {
            sleep(Duration::from_millis(300));
            return Ok(());
        }
    }
    bail!("Windows didn't switch to Desktop {n}.")
}

struct EnumState {
    pid: u32,
    found: Vec<HWND>,
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut EnumState) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == state.pid && unsafe { IsWindowVisible(hwnd) }.as_bool() {
        let mut class = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
        if String::from_utf16_lossy(&class[..len]) == "Chrome_WidgetWin_1" {
            state.found.push(hwnd);
        }
    }
    BOOL(1)
}

pub fn windows_of(pid: u32) -> Vec<NativeWindow> {
    let mut state = EnumState { pid, found: vec![] };
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut state as *mut EnumState as isize));
    }
    let mut out = vec![];
    for hwnd in state.found {
        let mut r = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
            continue;
        }
        // GetWindowRect is in physical pixels; Chrome reports device-independent pixels.
        let scale = (unsafe { GetDpiForWindow(hwnd) } as f64 / 96.0).max(1.0);
        let bounds = Rect {
            x: r.left as f64 / scale,
            y: r.top as f64 / scale,
            width: (r.right - r.left) as f64 / scale,
            height: (r.bottom - r.top) as f64 / scale,
        };
        if bounds.width < 150.0 || bounds.height < 100.0 {
            continue;
        }
        let desktop = winvd::get_desktop_by_window(hwnd).and_then(|d| d.get_index()).ok().map(|i| i as usize + 1);
        let on_current_desktop = winvd::is_window_on_current_desktop(hwnd).unwrap_or(true);
        out.push(NativeWindow { id: hwnd.0 as usize as u64, bounds, desktop, on_current_desktop });
    }
    out
}

pub fn focus() -> Focus {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let idle_seconds = if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        (unsafe { GetTickCount() }.wrapping_sub(info.dwTime)) as f64 / 1000.0
    } else {
        0.0
    };
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return Focus { front_pid: None, front_window: None, idle_seconds };
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    Focus { front_pid: Some(pid), front_window: Some(hwnd.0 as usize as u64), idle_seconds }
}

pub fn main_screen() -> Rect {
    let mut r = RECT::default();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if !ok {
        return Rect { x: 0.0, y: 0.0, width: 1280.0, height: 720.0 };
    }
    let scale = (unsafe { GetDpiForSystem() } as f64 / 96.0).max(1.0);
    Rect {
        x: r.left as f64 / scale,
        y: r.top as f64 / scale,
        width: (r.right - r.left) as f64 / scale,
        height: (r.bottom - r.top) as f64 / scale,
    }
}

pub fn run_fix(action: &str, needed: usize) -> Result<()> {
    match action {
        "createDesktops" => {
            while (vd(winvd::get_desktop_count())? as usize) < needed {
                vd(winvd::create_desktop())?;
            }
            Ok(())
        }
        "installChrome" => open_external("https://www.google.com/chrome/"),
        other => bail!("Unknown fix: {other}"),
    }
}

/// The command that says `text`. Windows voices differ per computer, so the voice name is used
/// as a hint for a female or male voice.
pub fn tts_command(text: &str, voice: Option<&str>) -> Option<Command> {
    let gender = match voice {
        Some("Daniel") | Some("Rishi") => "Male",
        _ => "Female",
    };
    let script = format!(
        "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
         try {{ $s.SelectVoiceByHints([System.Speech.Synthesis.VoiceGender]::{gender}) }} catch {{}}; $s.Speak('{}')",
        text.replace('\'', "''")
    );
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(c)
}

pub fn chrome_path() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .map(|base| PathBuf::from(base).join("Google\\Chrome\\Application\\chrome.exe"))
        .find(|p| p.exists())
}

pub fn launch_chrome(args: &[String]) -> Result<()> {
    let exe = chrome_path().ok_or_else(|| anyhow!("Google Chrome is not installed."))?;
    Command::new(exe).args(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

pub fn screenshot(path: &std::path::Path) -> Result<()> {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b = [System.Windows.Forms.SystemInformation]::VirtualScreen; \
         $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height; $g = [System.Drawing.Graphics]::FromImage($bmp); \
         $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size); $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png)",
        path.display().to_string().replace('\'', "''")
    );
    let ok = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?
        .success();
    if !ok || !path.exists() {
        bail!("Windows didn't take the screenshot.");
    }
    Ok(())
}

pub fn open_external(target: &str) -> Result<()> {
    Command::new("cmd").args(["/C", "start", "", target]).creation_flags(CREATE_NO_WINDOW).spawn()?;
    Ok(())
}
