//! Layouts: reading what's open, saving it, opening it again across desktops, numbering the
//! browsers ("Browser 4"), and putting an image on one of them.

use crate::chrome::{self, Chrome, ChromeWindow};
use crate::db::{Db, Slot};
use crate::pages;
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use deskmind_platform::{self as platform, Rect};
use futures_util::future::join_all;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub struct Active {
    pub profile: Option<i64>,
    pub generation: u64,
    pub session: Option<i64>,
}

pub struct AppState {
    db: Mutex<Db>,
    pub data_dir: PathBuf,
    pub brain: crate::brain::Brain,
    pub voice: crate::voice::Voice,
    chromes: tokio::sync::Mutex<HashMap<i64, Arc<Chrome>>>,
    /// Set while GENIQ itself is opening or changing windows, so autosave doesn't save a half-done layout.
    pub busy: AtomicBool,
    pub active: Mutex<Active>,
}

struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl AppState {
    pub fn new(db: Db, data_dir: PathBuf) -> Self {
        AppState {
            db: Mutex::new(db),
            data_dir,
            brain: Default::default(),
            voice: Default::default(),
            chromes: tokio::sync::Mutex::new(HashMap::new()),
            busy: AtomicBool::new(false),
            active: Mutex::new(Active { profile: None, generation: 0, session: None }),
        }
    }

    pub fn db(&self) -> Result<MutexGuard<'_, Db>> {
        self.db.lock().map_err(|_| anyhow!("The database is busy"))
    }

    pub fn profile_dir(&self, profile: i64) -> PathBuf {
        self.data_dir.join("profiles").join(profile.to_string())
    }

    fn busy(&self) -> BusyGuard<'_> {
        self.busy.store(true, Ordering::SeqCst);
        BusyGuard(&self.busy)
    }

    /// This profile's Chrome. With `launch`, starts it when it isn't running.
    pub async fn chrome(&self, profile: i64, launch: bool) -> Result<Option<Arc<Chrome>>> {
        let mut map = self.chromes.lock().await;
        if let Some(c) = map.get(&profile) {
            if !c.cdp.is_closed() {
                return Ok(Some(c.clone()));
            }
            map.remove(&profile);
        }
        let dir = self.profile_dir(profile).join("chrome");
        Ok(chrome::connect(&dir, launch).await?.map(|c| {
            let c = Arc::new(c);
            map.insert(profile, c.clone());
            c
        }))
    }

    pub fn desktops_needed(&self, profile: i64) -> usize {
        self.db()
            .and_then(|db| db.slots(profile))
            .ok()
            .and_then(|s| s.iter().map(|s| s.desktop).max())
            .unwrap_or(2)
            .max(1) as usize
    }
}

// ---------- what's open now ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBrowser {
    pub number: usize,
    pub window_id: i64,
    pub desktop: Option<usize>,
    pub on_current_desktop: bool,
    pub bounds: Rect,
    pub title: String,
    pub url: String,
    pub image: Option<String>,
    pub tabs: usize,
    pub minimized: bool,
    /// The operating system's id for this window (to tell which window is in front).
    pub native_id: Option<u64>,
}

/// Every browser window, numbered the way people count them: Desktop 1 left to right,
/// then Desktop 2 left to right, and so on.
pub async fn live_browsers(chrome: &Chrome) -> Result<Vec<(LiveBrowser, ChromeWindow)>> {
    let windows = chrome.windows().await?;
    let pid = chrome.pid;
    let natives = tokio::task::spawn_blocking(move || platform::windows_of(pid)).await.unwrap_or_default();
    let mut used = vec![false; natives.len()];
    let mut list: Vec<(LiveBrowser, ChromeWindow)> = windows
        .into_iter()
        .map(|w| {
            let best = natives
                .iter()
                .enumerate()
                .filter(|(i, _)| !used[*i])
                .map(|(i, n)| (i, n.bounds.distance(&w.bounds)))
                .filter(|(_, d)| *d < 120.0)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let native = best.map(|(i, _)| {
                used[i] = true;
                &natives[i]
            });
            let first = w.tabs.first();
            let browser = LiveBrowser {
                number: 0,
                window_id: w.window_id,
                desktop: native.and_then(|n| n.desktop),
                on_current_desktop: native.map(|n| n.on_current_desktop).unwrap_or(false),
                bounds: w.bounds,
                title: first.map(|t| t.title.clone()).unwrap_or_default(),
                url: first.map(|t| t.url.clone()).unwrap_or_default(),
                image: w.tabs.iter().find_map(|t| pages::image_sha_from_url(&t.url)),
                tabs: w.tabs.len(),
                minimized: w.state == "minimized",
                native_id: native.map(|n| n.id),
            };
            (browser, w)
        })
        .collect();
    list.sort_by(|a, b| {
        let key = |x: &LiveBrowser| (x.desktop.unwrap_or(usize::MAX), x.bounds.x, x.bounds.y);
        let (ka, kb) = (key(&a.0), key(&b.0));
        ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1)).then(ka.2.total_cmp(&kb.2))
    });
    for (i, (b, _)) in list.iter_mut().enumerate() {
        b.number = i + 1;
    }
    Ok(list)
}

fn to_fraction(b: &Rect, s: &Rect) -> (f64, f64, f64, f64) {
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    (
        r(((b.x - s.x) / s.width).clamp(-3.0, 3.0)),
        r(((b.y - s.y) / s.height).clamp(-3.0, 3.0)),
        r((b.width / s.width).clamp(0.05, 3.0)),
        r((b.height / s.height).clamp(0.05, 3.0)),
    )
}

fn from_fraction(slot: &Slot, s: &Rect) -> Rect {
    Rect { x: s.x + slot.x * s.width, y: s.y + slot.y * s.height, width: slot.w * s.width, height: slot.h * s.height }
}

/// The layout as it is on screen now, or None when this profile has no browsers open.
pub async fn snapshot(state: &AppState, profile: i64) -> Result<Option<(Vec<Slot>, Option<usize>)>> {
    let Some(chrome) = state.chrome(profile, false).await? else { return Ok(None) };
    let live = live_browsers(&chrome).await?;
    Ok(snapshot_of(&live))
}

fn snapshot_of(live: &[(LiveBrowser, ChromeWindow)]) -> Option<(Vec<Slot>, Option<usize>)> {
    if live.is_empty() {
        return None;
    }
    let screen = platform::main_screen();
    let current = platform::desktops().current;
    let slots = live
        .iter()
        .map(|(b, w)| {
            let (x, y, ww, hh) = to_fraction(&b.bounds, &screen);
            // Image pages go first: the image is the window's first, visible tab.
            let mut urls: Vec<String> =
                w.tabs.iter().map(|t| t.url.clone()).filter(|u| !u.is_empty() && !pages::is_slot_page(u)).collect();
            urls.sort_by_key(|u| pages::image_sha_from_url(u).is_none());
            Slot {
                number: b.number as i64,
                desktop: b.desktop.or(current).unwrap_or(1) as i64,
                x,
                y,
                w: ww,
                h: hh,
                urls,
                image: b.image.clone(),
            }
        })
        .collect();
    Some((slots, current))
}

pub fn same_layout(a: &[Slot], b: &[Slot]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same_as(y))
}

/// Save what's open now. Returns false when nothing is open (the saved layout is kept).
pub async fn save_now(state: &AppState, profile: i64, auto: bool) -> Result<bool> {
    let Some((slots, current)) = snapshot(state, profile).await? else { return Ok(false) };
    let db = state.db()?;
    db.set_last_desktop(profile, current)?;
    if same_layout(&db.slots(profile)?, &slots) {
        return Ok(true);
    }
    db.replace_slots(profile, &slots)?;
    db.log(Some(profile), "layout_saved", json!({ "browsers": slots.len(), "auto": auto }))?;
    Ok(true)
}

/// Background loop while a profile is active, every few seconds:
/// 1. tracking — what each browser shows, which is in front, whether the person is active;
/// 2. autosave — a layout change is saved only after it has been the same on two checks in a row,
///    so a half-closed Chrome is never saved;
/// 3. learning — every few minutes, read new Chrome history and rebuild the person's memories.
pub fn start_autosave(app: AppHandle, profile: i64, generation: u64) {
    tauri::async_runtime::spawn(async move {
        use tauri::Manager;
        let mut previous: Option<Vec<Slot>> = None;
        let mut last_tick = std::time::Instant::now();
        // Learn shortly after the profile opens, then every 5 minutes.
        let mut last_learn = std::time::Instant::now() - Duration::from_secs(240);
        loop {
            tokio::time::sleep(Duration::from_secs(crate::track::TICK_SECONDS)).await;
            let state = app.state::<AppState>();
            let s = state.inner();
            let (still_active, session) =
                s.active.lock().map(|a| (a.generation == generation, a.session)).unwrap_or((false, None));
            if !still_active {
                break;
            }
            let elapsed = last_tick.elapsed().as_secs_f64().min(crate::track::TICK_SECONDS as f64 * 3.0);
            last_tick = std::time::Instant::now();

            let chrome = s.chrome(profile, false).await.ok().flatten();
            let live = match &chrome {
                Some(c) => live_browsers(c).await.unwrap_or_default(),
                None => vec![],
            };
            let _ = app.emit("live-status", json!({ "profileId": profile, "open": live.len() }));

            if let Some(c) = &chrome {
                if !live.is_empty() {
                    let focus = tokio::task::spawn_blocking(platform::focus).await.unwrap_or_default();
                    let samples = crate::track::sample(c, &live, &focus).await;
                    if let Ok(db) = s.db() {
                        let _ = crate::track::record(&db, profile, session, elapsed, &samples);
                    }
                }
            }

            if last_learn.elapsed() > Duration::from_secs(300) {
                last_learn = std::time::Instant::now();
                let dir = s.profile_dir(profile).join("chrome");
                if let Ok(db) = s.db() {
                    let _ = crate::learn::import_history(&db, profile, &dir);
                    let _ = crate::learn::rebuild_memories(&db, profile);
                }
                let _ = app.emit("learning-updated", json!({ "profileId": profile }));
            }

            if s.busy.load(Ordering::SeqCst) {
                previous = None;
                continue;
            }
            let Some((slots, current)) = snapshot_of(&live) else {
                previous = None;
                continue;
            };
            let stable = previous.as_ref().is_some_and(|p| same_layout(p, &slots));
            previous = Some(slots.clone());
            if !stable || s.busy.load(Ordering::SeqCst) {
                continue;
            }
            let changed = match s.db() {
                Ok(db) => {
                    let _ = db.set_last_desktop(profile, current);
                    let differs = db.slots(profile).map(|saved| !same_layout(&saved, &slots)).unwrap_or(false);
                    if differs {
                        let _ = db.replace_slots(profile, &slots);
                        let _ = db.log(Some(profile), "layout_saved", json!({ "browsers": slots.len(), "auto": true }));
                    }
                    differs
                }
                Err(_) => false,
            };
            if changed {
                let _ = app.emit("layout-changed", json!({ "profileId": profile }));
            }
        }
    });
}

// ---------- opening a layout ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreItem {
    pub number: i64,
    pub desktop: i64,
    pub landed_on: Option<usize>,
    pub ok: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub already_open: usize,
    pub opened: usize,
    pub total: usize,
    pub switched_desktops: bool,
    pub items: Vec<RestoreItem>,
    pub notes: Vec<String>,
}

fn progress(app: &AppHandle, done: usize, total: usize, message: &str) {
    let _ = app.emit("restore-progress", json!({ "done": done, "total": total, "message": message }));
}

pub async fn open_layout(app: &AppHandle, state: &AppState, profile: i64, replace: bool) -> Result<RestoreReport> {
    let _busy = state.busy();
    let (slots, profile_name, last_desktop) = {
        let db = state.db()?;
        let p = db.profile(profile)?;
        (db.slots(profile)?, p.name, db.last_desktop(profile))
    };
    let mut report = RestoreReport { total: slots.len(), ..Default::default() };
    if slots.is_empty() {
        report.notes.push("This profile has no browsers in its layout yet.".into());
        return Ok(report);
    }

    progress(app, 0, slots.len(), "Starting Chrome");
    let chrome = state.chrome(profile, true).await?.ok_or_else(|| anyhow!("Chrome didn't start"))?;
    let existing = chrome.windows().await?;
    if !existing.is_empty() {
        if !replace {
            report.already_open = existing.len();
            return Ok(report);
        }
        progress(app, 0, slots.len(), "Closing the browsers that are open");
        for w in &existing {
            for t in &w.tabs {
                let _ = chrome.close_tab(&t.target_id).await;
            }
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
    }

    let needed = slots.iter().map(|s| s.desktop).max().unwrap_or(1).max(1) as usize;
    let can_switch = tokio::task::spawn_blocking(move || platform::can_switch_desktops(needed)).await.unwrap_or(false);
    if !can_switch && needed > 1 {
        report.notes.push(
            "GENIQ can't switch desktops yet, so every browser opened on this desktop. Finish the setup checklist to fix it."
                .into(),
        );
    }
    report.switched_desktops = can_switch && needed > 1;

    let screen = platform::main_screen();
    let mut by_desktop: BTreeMap<i64, Vec<&Slot>> = BTreeMap::new();
    for s in &slots {
        by_desktop.entry(s.desktop).or_default().push(s);
    }

    let mut opened: Vec<(i64, i64, i64)> = vec![]; // (slot number, desktop, window id)
    let mut done = 0;
    for (desktop, group) in by_desktop {
        if can_switch {
            progress(app, done, slots.len(), &format!("Going to Desktop {desktop}"));
            let d = desktop as usize;
            if let Err(e) = tokio::task::spawn_blocking(move || platform::switch_to_desktop(d)).await? {
                report.notes.push(format!("{e}"));
            }
        }
        for slot in group {
            progress(app, done, slots.len(), &format!("Opening Browser {} on Desktop {}", slot.number, slot.desktop));
            let urls = if slot.urls.is_empty() {
                vec![pages::slot_page_url(&state.data_dir, slot.number, slot.desktop, &profile_name)?]
            } else {
                slot.urls.clone()
            };
            match chrome.open_window(&urls).await {
                Ok(window_id) => {
                    if let Err(e) = chrome.set_bounds(window_id, from_fraction(slot, &screen)).await {
                        log::warn!("bounds for browser {}: {e:#}", slot.number);
                    }
                    opened.push((slot.number, slot.desktop, window_id));
                }
                Err(e) => report.items.push(RestoreItem {
                    number: slot.number,
                    desktop: slot.desktop,
                    landed_on: None,
                    ok: false,
                    note: Some(format!("Couldn't open it: {e}")),
                }),
            }
            done += 1;
        }
    }

    if can_switch {
        let back = last_desktop.unwrap_or(1).clamp(1, needed as i64) as usize;
        progress(app, done, slots.len(), &format!("Back to Desktop {back}"));
        let _ = tokio::task::spawn_blocking(move || platform::switch_to_desktop(back)).await;
    }

    // Check where every window really landed.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let live = live_browsers(&chrome).await.unwrap_or_default();
    for (number, desktop, window_id) in opened {
        let landed_on = live.iter().find(|(b, _)| b.window_id == window_id).and_then(|(b, _)| b.desktop);
        let ok = !report.switched_desktops || landed_on.is_none_or(|d| d as i64 == desktop);
        report.items.push(RestoreItem {
            number,
            desktop,
            landed_on,
            ok,
            note: (!ok).then(|| format!("Landed on Desktop {}", landed_on.unwrap_or(0))),
        });
    }
    report.items.sort_by_key(|i| i.number);
    report.opened = report.items.iter().filter(|i| i.note.as_deref().is_none_or(|n| !n.starts_with("Couldn't"))).count();
    progress(app, slots.len(), slots.len(), "Done");
    state.db()?.log(
        Some(profile),
        "layout_opened",
        json!({ "opened": report.opened, "total": report.total, "switched": report.switched_desktops }),
    )?;
    Ok(report)
}

// ---------- numbering and images ----------

fn flash_script(number: usize, desktop: Option<usize>) -> String {
    let sub = match desktop {
        Some(d) => format!("Browser {number} · Desktop {d}"),
        None => format!("Browser {number}"),
    };
    format!(
        r#"(() => {{
  const id = '__deskmind_flash';
  document.getElementById(id)?.remove();
  const box = document.createElement('div');
  box.id = id;
  const big = document.createElement('div');
  big.textContent = '{number}';
  big.style.cssText = 'font: 800 min(34vw, 42vh)/0.9 -apple-system, "Segoe UI", sans-serif; letter-spacing: -0.04em;';
  const sub = document.createElement('div');
  sub.textContent = '{sub}';
  sub.style.cssText = 'font: 600 22px -apple-system, "Segoe UI", sans-serif; margin-top: 18px; opacity: .85;';
  box.append(big, sub);
  box.style.cssText = 'position:fixed;inset:0;z-index:2147483647;display:flex;flex-direction:column;align-items:center;justify-content:center;background:rgba(0,0,0,.74);color:#fff;pointer-events:none;transition:opacity .45s;';
  (document.body || document.documentElement).appendChild(box);
  setTimeout(() => {{ box.style.opacity = '0'; setTimeout(() => box.remove(), 500); }}, 3200);
}})()"#
    )
}

/// Show each browser's number in big type for a few seconds.
pub async fn flash_numbers(chrome: &Chrome, list: &[(LiveBrowser, ChromeWindow)]) {
    let jobs = list.iter().flat_map(|(b, w)| {
        let script = flash_script(b.number, b.desktop);
        w.tabs.iter().map(move |t| {
            let script = script.clone();
            async move {
                let _ = tokio::time::timeout(Duration::from_secs(3), chrome.evaluate(&t.target_id, &script)).await;
            }
        })
    });
    join_all(jobs).await;
}

pub struct StoredImage {
    pub sha: String,
    pub page_url: String,
}

/// Keep an uploaded image (once, named by its SHA-256), make a thumbnail and its full-window page.
pub fn store_image(state: &AppState, profile: i64, file_name: &str, data_base64: &str) -> Result<StoredImage> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.split_once(',').map(|(_, b)| b).unwrap_or(data_base64))
        .map_err(|_| anyhow!("That file didn't arrive in one piece. Try again."))?;
    if bytes.len() > 60 * 1024 * 1024 {
        bail!("That image is larger than 60 MB.");
    }
    let format = image::guess_format(&bytes).map_err(|_| anyhow!("That file isn't an image GENIQ can show."))?;
    let ext = match format {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::WebP => "webp",
        image::ImageFormat::Gif => "gif",
        _ => bail!("Use a PNG, JPG, WebP or GIF image."),
    };
    let img = image::load_from_memory(&bytes).map_err(|_| anyhow!("That image seems to be damaged."))?;
    let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();

    let dir = state.profile_dir(profile);
    std::fs::create_dir_all(dir.join("images"))?;
    std::fs::create_dir_all(dir.join("thumbs"))?;
    let path = dir.join("images").join(format!("{sha}.{ext}"));
    if !path.exists() {
        std::fs::write(&path, &bytes)?;
    }
    let thumb = img.thumbnail(480, 300).to_rgb8();
    thumb.save_with_format(dir.join("thumbs").join(format!("{sha}.jpg")), image::ImageFormat::Jpeg)?;
    let title = if file_name.trim().is_empty() { "Image" } else { file_name.trim() };
    let page = pages::image_page(&dir, &sha, ext, title)?;
    state.db()?.add_image(profile, &sha, title, ext, img.width(), img.height())?;
    Ok(StoredImage { sha, page_url: pages::file_url(&page)?.to_string() })
}

pub fn thumb_data_url(state: &AppState, profile: i64, sha: &str) -> Option<String> {
    let bytes = std::fs::read(state.profile_dir(profile).join("thumbs").join(format!("{sha}.jpg"))).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Show the image in an open browser window: its first tab goes to the image page and comes to the front.
pub async fn show_image_in_window(state: &AppState, profile: i64, window_id: i64, image: &StoredImage) -> Result<usize> {
    let _busy = state.busy();
    let chrome = state.chrome(profile, false).await?.ok_or_else(|| anyhow!("This profile's browsers aren't open."))?;
    let live = live_browsers(&chrome).await?;
    let (browser, window) = live
        .iter()
        .find(|(b, _)| b.window_id == window_id)
        .ok_or_else(|| anyhow!("That browser was closed. Pick another one."))?;
    let tab = window.tabs.first().ok_or_else(|| anyhow!("That browser has no tabs."))?;
    chrome.navigate(&tab.target_id, &image.page_url).await?;
    let _ = chrome.activate(&tab.target_id).await;
    state.db()?.log(
        Some(profile),
        "image_applied",
        json!({ "browser": browser.number, "desktop": browser.desktop, "image": image.sha }),
    )?;
    Ok(browser.number)
}

/// Put the image on a browser in the saved layout (used when the browsers aren't open).
pub fn set_slot_image(state: &AppState, profile: i64, number: i64, image: &StoredImage) -> Result<()> {
    let db = state.db()?;
    let mut slots = db.slots(profile)?;
    let slot = slots
        .iter_mut()
        .find(|s| s.number == number)
        .ok_or_else(|| anyhow!("Browser {number} isn't in this layout."))?;
    slot.urls.retain(|u| pages::image_sha_from_url(u).is_none());
    slot.urls.insert(0, image.page_url.clone());
    slot.image = Some(image.sha.clone());
    db.replace_slots(profile, &slots)?;
    db.log(Some(profile), "image_applied", json!({ "browser": number, "image": image.sha, "saved": true }))?;
    Ok(())
}
