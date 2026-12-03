//! GENIQ: pick a profile and your browsers open on the right desktops, the way you left them.
//!
//! Layers: `platform` (desktops and windows, per OS) → `chrome` (Chrome over CDP) →
//! `layout` (save, open, number, images) → the commands below → the Angular UI.

mod agents;
mod ai;
mod brain;
mod chrome;
mod db;
mod layout;
mod learn;
mod pages;
mod routines;
mod tools;
#[cfg(test)]
mod realdata;
#[cfg(test)]
mod selftest;
mod track;
mod voice;

use db::{Db, Profile, Slot};
use deskmind_platform as platform;
use layout::{AppState, LiveBrowser, RestoreReport};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Listener, Manager, State};

type CmdResult<T> = Result<T, String>;

fn fail(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SlotView {
    #[serde(flatten)]
    slot: Slot,
    thumb: Option<String>,
}

fn slot_views(state: &AppState, profile: i64) -> anyhow::Result<Vec<SlotView>> {
    let slots = state.db()?.slots(profile)?;
    Ok(slots
        .into_iter()
        .map(|slot| {
            let thumb = slot.image.as_deref().and_then(|sha| layout::thumb_data_url(state, profile, sha));
            SlotView { slot, thumb }
        })
        .collect())
}

#[tauri::command]
fn app_info(app: AppHandle, state: State<'_, AppState>) -> Value {
    let voice = state.db().ok().and_then(|db| db.setting("voice")).map(|v| v != "off").unwrap_or(true);
    json!({
        "version": app.package_info().version.to_string(),
        "os": platform::os_name(),
        "dataDir": state.data_dir.display().to_string(),
        "voice": voice,
    })
}

#[tauri::command]
async fn setup_checks(state: State<'_, AppState>, profile_id: Option<i64>) -> CmdResult<Vec<platform::Check>> {
    let needed = profile_id.map(|p| state.desktops_needed(p)).unwrap_or(2);
    tokio::task::spawn_blocking(move || platform::checks(needed)).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_fix(state: State<'_, AppState>, action: String, profile_id: Option<i64>) -> CmdResult<Vec<platform::Check>> {
    let needed = profile_id.map(|p| state.desktops_needed(p)).unwrap_or(2);
    let a = action.clone();
    tokio::task::spawn_blocking(move || platform::run_fix(&a, needed)).await.map_err(|e| e.to_string())?.map_err(fail)?;
    tokio::time::sleep(Duration::from_millis(700)).await;
    tokio::task::spawn_blocking(move || platform::checks(needed)).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn list_profiles(state: State<'_, AppState>) -> CmdResult<Vec<Profile>> {
    state.db().and_then(|db| db.profiles()).map_err(fail)
}

#[tauri::command]
fn create_profile(state: State<'_, AppState>, name: String, role: String) -> CmdResult<Profile> {
    state.db().and_then(|db| db.create_profile(&name, &role)).map_err(fail)
}

#[tauri::command]
async fn delete_profile(state: State<'_, AppState>, profile_id: i64) -> CmdResult<()> {
    if state.chrome(profile_id, false).await.ok().flatten().is_some() {
        return Err("Close this profile's browsers first (quit its Chrome), then delete it.".into());
    }
    state.db().and_then(|db| db.delete_profile(profile_id)).map_err(fail)?;
    let _ = std::fs::remove_dir_all(state.profile_dir(profile_id));
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Selected {
    profile: Profile,
    browsers_open: usize,
    /// "Welcome back" summary of the last session, if there was one.
    recap: Option<learn::Recap>,
}

#[tauri::command]
async fn select_profile(app: AppHandle, state: State<'_, AppState>, profile_id: i64) -> CmdResult<Selected> {
    let profile = {
        let db = state.db().map_err(fail)?;
        db.touch_profile(profile_id).map_err(fail)?;
        db.profile(profile_id).map_err(fail)?
    };
    let generation = {
        let mut active = state.active.lock().map_err(|_| "busy".to_string())?;
        if let Some(old) = active.session.take() {
            let _ = state.db().map(|db| db.end_session(old));
        }
        active.profile = Some(profile_id);
        active.generation += 1;
        active.session = state.db().ok().and_then(|db| db.start_session(profile_id).ok());
        active.generation
    };
    let _ = state.db().map(|db| db.log(Some(profile_id), "profile_selected", json!({})));
    layout::start_autosave(app.clone(), profile_id, generation);
    let browsers_open = match state.chrome(profile_id, false).await {
        Ok(Some(c)) => c.windows().await.map(|w| w.len()).unwrap_or(0),
        _ => 0,
    };
    let session = state.active.lock().ok().and_then(|a| a.session);
    let recap = state.db().ok().and_then(|db| {
        // Read the newest Chrome history first, so "where you left off" includes it.
        let _ = learn::import_history(&db, profile_id, &state.profile_dir(profile_id).join("chrome"));
        learn::recap(&db, profile_id, session).ok().flatten()
    });
    ai::after_select(app.clone(), profile_id, recap.clone());
    Ok(Selected { profile, browsers_open, recap })
}

#[tauri::command]
fn get_slots(state: State<'_, AppState>, profile_id: i64) -> CmdResult<Vec<SlotView>> {
    slot_views(&state, profile_id).map_err(fail)
}

/// Save layout edits from the app (addresses, desktops, adding or removing browsers).
#[tauri::command]
fn save_slots(state: State<'_, AppState>, profile_id: i64, slots: Vec<Slot>) -> CmdResult<Vec<SlotView>> {
    let mut slots = slots;
    for s in slots.iter_mut() {
        s.desktop = s.desktop.clamp(1, 16);
        s.urls = s.urls.iter().map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).map(|u| normalize_url(&u)).collect();
        s.image = s.urls.iter().find_map(|u| pages::image_sha_from_url(u));
    }
    slots.sort_by(|a, b| a.desktop.cmp(&b.desktop).then(a.number.cmp(&b.number)));
    for (i, s) in slots.iter_mut().enumerate() {
        s.number = i as i64 + 1;
    }
    state.db().and_then(|db| db.replace_slots(profile_id, &slots)).map_err(fail)?;
    slot_views(&state, profile_id).map_err(fail)
}

fn normalize_url(u: &str) -> String {
    let has_scheme = u.contains("://") || u.starts_with("about:") || u.starts_with("chrome:") || u.starts_with("data:");
    if has_scheme { u.to_string() } else { format!("https://{u}") }
}

#[tauri::command]
async fn open_browsers(app: AppHandle, state: State<'_, AppState>, profile_id: i64, replace: bool) -> CmdResult<RestoreReport> {
    layout::open_layout(&app, &state, profile_id, replace).await.map_err(fail)
}

#[tauri::command]
async fn save_layout(state: State<'_, AppState>, profile_id: i64) -> CmdResult<Value> {
    let saved = layout::save_now(&state, profile_id, false).await.map_err(fail)?;
    Ok(json!({ "saved": saved, "slots": slot_views(&state, profile_id).map_err(fail)? }))
}

#[tauri::command]
async fn list_browsers(state: State<'_, AppState>, profile_id: i64, flash: bool, announce: bool) -> CmdResult<Vec<LiveBrowser>> {
    let Some(chrome) = state.chrome(profile_id, false).await.map_err(fail)? else { return Ok(vec![]) };
    let list = layout::live_browsers(&chrome).await.map_err(fail)?;
    if announce && voice_on(&state) {
        let desktops: std::collections::BTreeSet<_> = list.iter().filter_map(|(b, _)| b.desktop).collect();
        let n = list.len();
        let text = match (n, desktops.len()) {
            (0, _) => "No browsers are open.".to_string(),
            (1, _) => "You have 1 browser open. Want the image on it?".to_string(),
            (n, d) if d > 1 => format!("You have {n} browsers open across {d} desktops. Which one gets the image?"),
            (n, _) => format!("You have {n} browsers open. Which one gets the image?"),
        };
        platform::speak(&text);
    }
    if flash {
        let chrome = chrome.clone();
        let list2 = list.clone();
        tauri::async_runtime::spawn(async move { layout::flash_numbers(&chrome, &list2).await });
    }
    Ok(list.into_iter().map(|(b, _)| b).collect())
}

fn voice_on(state: &AppState) -> bool {
    state.db().ok().and_then(|db| db.setting("voice")).map(|v| v != "off").unwrap_or(true)
}

#[tauri::command]
async fn apply_image(
    state: State<'_, AppState>,
    profile_id: i64,
    window_id: Option<i64>,
    slot_number: Option<i64>,
    file_name: String,
    data_base64: String,
) -> CmdResult<Value> {
    let image = layout::store_image(&state, profile_id, &file_name, &data_base64).map_err(fail)?;
    let message = if let Some(window_id) = window_id {
        let number = layout::show_image_in_window(&state, profile_id, window_id, &image).await.map_err(fail)?;
        // Save right away so the image comes back next time.
        let _ = layout::save_now(&state, profile_id, false).await;
        format!("Browser {number} now shows your image.")
    } else if let Some(number) = slot_number {
        layout::set_slot_image(&state, profile_id, number, &image).map_err(fail)?;
        format!("Browser {number} will show your image when your browsers open.")
    } else {
        return Err("Pick a browser for the image.".into());
    };
    if voice_on(&state) {
        platform::speak(&message);
    }
    Ok(json!({ "message": message, "slots": slot_views(&state, profile_id).map_err(fail)? }))
}

#[tauri::command]
fn set_voice(state: State<'_, AppState>, on: bool) -> CmdResult<()> {
    state.db().and_then(|db| db.set_setting("voice", if on { "on" } else { "off" })).map_err(fail)
}

/// Each agent has its own voice, so the team sounds like a team.
fn agent_voice(agent: Option<&str>) -> Option<&'static str> {
    match agent? {
        "geniq" => Some("Samantha"),
        "observer" => Some("Moira"),
        "navigator" => Some("Daniel"),
        "scribe" => Some("Karen"),
        "analyst" => Some("Tessa"),
        _ => None,
    }
}

/// Speak (when voice is on). `agent` picks the voice; `queue` waits for whoever is talking.
#[tauri::command]
fn speak(state: State<'_, AppState>, text: String, agent: Option<String>, queue: Option<bool>) {
    if voice_on(&state) {
        let voice = agent_voice(agent.as_deref()).or(Some("Samantha"));
        platform::speak_as(&text, voice, !queue.unwrap_or(false));
    }
}

#[tauri::command]
fn stop_speaking() {
    platform::stop_speaking();
}

#[tauri::command]
fn open_external(target: String) -> CmdResult<()> {
    if !(target.starts_with("https://") || target.starts_with("x-apple.systempreferences:")) {
        return Err("Only web pages and system settings can be opened.".into());
    }
    platform::open_external(&target).map_err(fail)
}

/// The splash screen stays up while the app gets ready (at least ~2.6 s, so it reads as a splash, not a flicker).
fn run_splash(app: AppHandle) {
    // The splash page says when it has drawn; the countdown starts then, so the logo animation
    // always plays in full even when the first window is slow to appear.
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<()>();
    let ready_tx = std::sync::Mutex::new(Some(ready_tx));
    app.once("splash-ready", move |_| {
        if let Some(tx) = ready_tx.lock().ok().and_then(|mut t| t.take()) {
            let _ = tx.send(());
        }
    });
    tauri::async_runtime::spawn(async move {
        let _ = tokio::time::timeout(Duration::from_secs(5), ready_rx).await;
        let started = Instant::now();
        let status = |text: &str| {
            let _ = app.emit_to("splash", "splash-status", text);
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
        status("Loading your profiles");
        tokio::time::sleep(Duration::from_millis(500)).await;
        status("Checking Chrome and your desktops");
        let checks = tokio::task::spawn_blocking(|| platform::checks(2)).await.unwrap_or_default();
        let issues = checks.iter().filter(|c| !c.ok).count();
        status(if issues == 0 { "Everything's ready" } else { "Almost ready" });
        let min = Duration::from_millis(2600);
        if started.elapsed() < min {
            tokio::time::sleep(min - started.elapsed()).await;
        }
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.show();
            let _ = main.set_focus();
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Some(splash) = app.get_webview_window("splash") {
            let _ = splash.close();
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(tauri_plugin_log::Builder::default().level(log::LevelFilter::Info).build())?;
            }
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            pages::ensure_static(&data_dir)?;
            let db = Db::open(&data_dir.join("deskmind.db"))?;
            app.manage(AppState::new(db, data_dir));
            run_splash(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            setup_checks,
            run_fix,
            list_profiles,
            create_profile,
            delete_profile,
            select_profile,
            get_slots,
            save_slots,
            open_browsers,
            save_layout,
            list_browsers,
            apply_image,
            set_voice,
            speak,
            stop_speaking,
            open_external,
            ai::learning_overview,
            ai::learning_profile,
            ai::vector_map,
            ai::set_security_level,
            ai::brain_status,
            ai::set_api_key,
            ai::chat_ask,
            ai::reflect_session,
            ai::voice_status,
            ai::voice_prepare,
            ai::voice_start,
            ai::voice_stop,
            ai::agent_chat,
            ai::team_chat,
            ai::team_chat_with_note,
            ai::voice_hands_free,
            ai::greet,
            ai::agent_decide,
            ai::agents_login,
            ai::routine_decide,
            ai::agents_overview,
            ai::set_routine_threshold,
            ai::set_tool_always,
            ai::reveal_file,
            ai::system_overview,
        ])
        .build(tauri::generate_context!())
        .expect("error while building GENIQ")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // Close the open session so time tracking knows when GENIQ stopped.
                let state = app.state::<AppState>();
                let session = state.active.lock().ok().and_then(|mut a| a.session.take());
                if let Some(id) = session {
                    let _ = state.db().map(|db| db.end_session(id));
                }
            }
        });
}
