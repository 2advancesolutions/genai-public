//! Commands for the Learning screen, the chat, voice, and the welcome-back summary.

use crate::layout::AppState;
use crate::learn;
use serde_json::{Value, json};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

type CmdResult<T> = Result<T, String>;

fn fail(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn current_session(state: &AppState) -> Option<i64> {
    state.active.lock().ok().and_then(|a| a.session)
}

/// Pull in new Chrome history and rebuild memories for one profile.
fn refresh(state: &AppState, profile: i64) -> anyhow::Result<(usize, usize)> {
    let db = state.db()?;
    let imported = learn::import_history(&db, profile, &state.profile_dir(profile).join("chrome")).unwrap_or(0);
    let memories = learn::rebuild_memories(&db, profile)?;
    Ok((imported, memories))
}

#[tauri::command]
pub async fn learning_overview(state: State<'_, AppState>) -> CmdResult<Value> {
    let current = current_session(&state);
    let ids: Vec<i64> = state.db().and_then(|db| db.profiles()).map_err(fail)?.into_iter().map(|p| p.id).collect();
    for id in &ids {
        let _ = refresh(&state, *id);
    }
    let db = state.db().map_err(fail)?;
    let cards: Vec<learn::Card> = ids.iter().filter_map(|id| learn::card(&db, *id, current).ok()).collect();
    let samples: i64 = cards.iter().map(|c| c.samples).sum();
    let memories: i64 = cards.iter().map(|c| c.memories).sum();
    let visits: i64 = cards.iter().map(|c| c.visits).sum();
    let observed: f64 = cards.iter().map(|c| c.open_seconds).sum();
    Ok(json!({
        "cards": cards,
        "totals": { "profiles": cards.len(), "samples": samples, "memories": memories, "visits": visits, "observedSeconds": observed }
    }))
}

#[tauri::command]
pub async fn learning_profile(state: State<'_, AppState>, profile_id: i64) -> CmdResult<learn::Insights> {
    let _ = refresh(&state, profile_id);
    let db = state.db().map_err(fail)?;
    learn::insights(&db, profile_id, current_session(&state)).map_err(fail)
}

#[tauri::command]
pub async fn vector_map(state: State<'_, AppState>, profile_id: i64) -> CmdResult<learn::VectorMap> {
    let db = state.db().map_err(fail)?;
    learn::vector_map(&db, profile_id).map_err(fail)
}

#[tauri::command]
pub fn set_security_level(state: State<'_, AppState>, profile_id: i64, level: i64) -> CmdResult<()> {
    state.db().and_then(|db| db.set_security_level(profile_id, level)).map_err(fail)
}

// ---------------- Claude ----------------

#[tauri::command]
pub async fn brain_status(state: State<'_, AppState>) -> CmdResult<Value> {
    let has_key = crate::brain::api_key().is_some();
    let cli = crate::brain::claude_cli().is_some();
    let status = state.brain.call("status", json!({}), Duration::from_secs(20)).await;
    Ok(match status {
        Ok(v) => json!({ "ok": v["engine"] != "none", "engine": v["engine"], "model": v["model"], "detail": v["detail"], "hasApiKey": has_key, "claudeCode": cli }),
        Err(e) => json!({ "ok": false, "engine": "none", "model": null, "detail": format!("{e:#}"), "hasApiKey": has_key, "claudeCode": cli }),
    })
}

#[tauri::command]
pub async fn set_api_key(state: State<'_, AppState>, key: Option<String>) -> CmdResult<Value> {
    crate::brain::save_api_key(key.as_deref()).map_err(fail)?;
    state.brain.restart().await;
    brain_status(state).await
}

/// Ask Claude about one person or everyone. GENIQ sends a short summary of the people asked
/// about plus the memories closest to the question; Claude answers from that.
#[tauri::command]
pub async fn chat_ask(state: State<'_, AppState>, question: String, profile_id: Option<i64>, thread: String) -> CmdResult<Value> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("Type or say a question first.".into());
    }
    let context = {
        let current = current_session(&state);
        let db = state.db().map_err(fail)?;
        let profiles = db.profiles().map_err(fail)?;
        let ids: Vec<i64> = match profile_id {
            Some(p) => vec![p],
            None => profiles.iter().map(|p| p.id).collect(),
        };
        let names: Vec<String> = profiles.iter().map(|p| format!("{} ({})", p.name, p.role)).collect();
        let mut ctx = format!("Now: {}. Profiles on this computer: {}.\n\n", learn::now_text(&db), names.join(", "));
        for id in &ids {
            if let Ok(d) = learn::profile_digest(&db, *id, current) {
                ctx.push_str(&d);
                ctx.push('\n');
            }
        }
        let by_id: std::collections::HashMap<i64, String> = profiles.iter().map(|p| (p.id, p.name.clone())).collect();
        let hits = learn::search(&db, &ids, &question, 8).unwrap_or_default();
        if !hits.is_empty() {
            ctx.push_str("Memories closest to the question (vector search):\n");
            for (p, kind, text, score) in hits {
                ctx.push_str(&format!("- [{}, {kind}, similarity {:.2}] {text}\n", by_id.get(&p).cloned().unwrap_or_default(), score));
            }
        }
        let _ = db.log(profile_id, "chat_question", json!({ "chars": question.len() }));
        ctx
    };
    let r = state
        .brain
        .call("chat", json!({ "thread": thread, "question": question, "context": context }), Duration::from_secs(240))
        .await
        .map_err(fail)?;
    Ok(r)
}

/// Claude reads one session and writes a summary, facts and a persona. This is how a session
/// "trains" the profile: the facts become memories (vectors) and feed the next answers.
#[tauri::command]
pub async fn reflect_session(app: AppHandle, state: State<'_, AppState>, profile_id: i64, session_id: Option<i64>) -> CmdResult<Value> {
    let session = match session_id {
        Some(s) => s,
        None => {
            let db = state.db().map_err(fail)?;
            learn::session_to_reflect(&db, profile_id, current_session(&state)).ok_or("There's no finished session with browsing to learn from yet.")?
        }
    };
    reflect(&app, &state, profile_id, session).await.map_err(fail)
}

async fn reflect(app: &AppHandle, state: &AppState, profile: i64, session: i64) -> anyhow::Result<Value> {
    let (digest, persona) = {
        let db = state.db()?;
        (learn::session_digest(&db, profile, session)?, db.setting(&format!("persona:{profile}")))
    };
    let r = state
        .brain
        .call("reflect", json!({ "digest": digest, "persona": persona }), Duration::from_secs(300))
        .await?;
    let summary = r["summary"].as_str().unwrap_or("").to_string();
    let facts: Vec<String> = r["facts"].as_array().map(|a| a.iter().filter_map(|f| f.as_str().map(String::from)).collect()).unwrap_or_default();
    let persona = r["persona"].as_str().map(String::from);
    {
        let db = state.db()?;
        learn::save_reflection(&db, profile, session, &summary, &facts, persona.as_deref())?;
        learn::rebuild_memories(&db, profile)?;
    }
    let _ = app.emit("learning-updated", json!({ "profileId": profile }));
    Ok(json!({ "session": session, "summary": summary, "facts": facts, "persona": persona }))
}

/// After a profile opens: Claude polishes the welcome-back text, then reflects on the last
/// session if it hasn't yet. Both run in the background and report through events.
pub fn after_select(app: AppHandle, profile: i64, recap: Option<learn::Recap>) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        if let Some(r) = recap {
            let context = {
                let Ok(db) = state.db() else { return };
                let name = db.profile(profile).map(|p| p.name).unwrap_or_default();
                let digest = learn::session_digest(&db, profile, r.session_id).unwrap_or_default();
                format!("Person: {name}\nPlain summary: {}\n\nDetails:\n{digest}", r.text)
            };
            if let Ok(v) = state.brain.call("recap", json!({ "context": context }), Duration::from_secs(150)).await {
                if let Some(text) = v["text"].as_str().filter(|t| !t.trim().is_empty()) {
                    let _ = app.emit("recap-ready", json!({ "profileId": profile, "text": text, "engine": v["engine"] }));
                }
            }
        }
        let todo = state.db().ok().and_then(|db| learn::session_to_reflect(&db, profile, current_session(&state)));
        if let Some(session) = todo {
            let _ = reflect(&app, &state, profile, session).await;
        }
    });
}

// ---------------- voice ----------------

#[tauri::command]
pub fn voice_status(state: State<'_, AppState>) -> Value {
    json!({ "ready": crate::voice::model_ready(&state.data_dir), "recording": state.voice.is_recording(), "handsFree": state.voice.is_hands_free() })
}

#[tauri::command]
pub async fn voice_prepare(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    crate::voice::download_model(&app, &state.data_dir).await.map_err(fail)
}

#[tauri::command]
pub fn voice_start(state: State<'_, AppState>) -> CmdResult<()> {
    if !crate::voice::model_ready(&state.data_dir) {
        return Err("The voice model isn't downloaded yet.".into());
    }
    state.voice.start().map_err(fail)
}

#[tauri::command]
pub async fn voice_stop(app: AppHandle) -> CmdResult<Value> {
    let audio = app.state::<AppState>().voice.stop().map_err(fail)?;
    let seconds = audio.len() as f64 / 16_000.0;
    let app2 = app.clone();
    let text = tokio::task::spawn_blocking(move || {
        let state = app2.state::<AppState>();
        state.voice.transcribe(&state.data_dir, &audio)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(fail)?;
    Ok(json!({ "text": text, "seconds": seconds }))
}

// ---------------- agents ----------------

fn active_profile(state: &AppState) -> Option<i64> {
    state.active.lock().ok().and_then(|a| a.profile)
}

/// What an agent knows before it answers: the people asked about, the memories closest to the
/// question, and what its own job needs (open browsers, routines, files).
async fn agent_context(state: &AppState, scope: Option<i64>, actor: Option<i64>, question: &str, agent: &str) -> Result<String, String> {
    let mut ctx = {
        let current = current_session(state);
        let db = state.db().map_err(fail)?;
        let profiles = db.profiles().map_err(fail)?;
        let ids: Vec<i64> = match scope {
            Some(p) => vec![p],
            None => profiles.iter().map(|p| p.id).collect(),
        };
        let names: Vec<String> = profiles.iter().map(|p| format!("{} ({}, {})", p.name, p.role, learn::security_label(db.security_level(p.id)))).collect();
        let acting_for = actor.and_then(|a| profiles.iter().find(|p| p.id == a)).map(|p| p.name.clone()).unwrap_or_else(|| "nobody (no profile open)".into());
        let mut ctx = format!("Now: {}. Profiles: {}. You are acting for: {acting_for}.\n\n", learn::now_text(&db), names.join(", "));
        for id in &ids {
            if let Ok(d) = learn::profile_digest(&db, *id, current) {
                ctx.push_str(&d);
                ctx.push('\n');
            }
        }
        let by_id: std::collections::HashMap<i64, String> = profiles.iter().map(|p| (p.id, p.name.clone())).collect();
        let hits = learn::search(&db, &ids, question, 8).unwrap_or_default();
        if !hits.is_empty() {
            ctx.push_str("Memories closest to the question (vector search):\n");
            for (p, kind, text, score) in hits {
                ctx.push_str(&format!("- [{}, {kind}, similarity {:.2}] {text}\n", by_id.get(&p).cloned().unwrap_or_default(), score));
            }
        }
        if let Some(a) = actor {
            let rs = crate::routines::list(&db, a).unwrap_or_default();
            if !rs.is_empty() {
                ctx.push_str(&format!("Login routines (ranked; threshold {} logins):\n", crate::routines::threshold(&db)));
                for r in rs {
                    ctx.push_str(&format!(
                        "- #{} {}: {} of {} logins, {:.0}% , status {}\n",
                        r.rank.unwrap_or(0), r.key, r.support, r.sessions, r.confidence * 100.0, r.status
                    ));
                }
            }
        }
        ctx
    };
    if let (Some(a), true) = (actor, matches!(agent, "geniq" | "navigator" | "scribe")) {
        if let Ok(Some(chrome)) = state.chrome(a, false).await {
            if let Ok(live) = crate::layout::live_browsers(&chrome).await {
                ctx.push_str("Browsers open now:\n");
                for (b, _) in live {
                    ctx.push_str(&format!("- Browser {} (Desktop {}): {} — {}\n", b.number, b.desktop.map(|d| d.to_string()).unwrap_or("?".into()), b.title, b.url));
                }
            }
        }
    }
    Ok(ctx)
}

#[tauri::command]
pub async fn agent_chat(app: AppHandle, state: State<'_, AppState>, question: String, agent: String, profile_id: Option<i64>, thread: String) -> CmdResult<crate::agents::ChatReply> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("Type or say a question first.".into());
    }
    let actor = active_profile(&state);
    let context = agent_context(&state, profile_id, actor, &question, &agent).await?;
    crate::agents::chat(&app, &state, &agent, &question, profile_id, actor, &thread, context).await.map_err(fail)
}

#[tauri::command]
pub async fn agent_decide(app: AppHandle, state: State<'_, AppState>, action_id: i64, decision: String) -> CmdResult<Value> {
    let actor = active_profile(&state);
    let context = agent_context(&state, actor, actor, "", "geniq").await.unwrap_or_default();
    crate::agents::decide(&app, &state, action_id, &decision, context).await.map_err(fail)
}

#[tauri::command]
pub async fn agents_login(app: AppHandle, state: State<'_, AppState>, profile_id: i64) -> CmdResult<crate::agents::Briefing> {
    crate::agents::login(&app, &state, profile_id).await.map_err(fail)
}

#[tauri::command]
pub async fn routine_decide(app: AppHandle, state: State<'_, AppState>, routine_id: i64, decision: String) -> CmdResult<Value> {
    crate::agents::decide_routine(&app, &state, routine_id, &decision).await.map_err(fail)
}

#[tauri::command]
pub async fn agents_overview(state: State<'_, AppState>, profile_id: i64) -> CmdResult<Value> {
    {
        let current = current_session(&state);
        let db = state.db().map_err(fail)?;
        let _ = crate::routines::detect(&db, profile_id, current);
    }
    crate::agents::overview(&state, profile_id).map_err(fail)
}

#[tauri::command]
pub fn set_routine_threshold(state: State<'_, AppState>, logins: i64) -> CmdResult<()> {
    state.db().and_then(|db| crate::routines::set_threshold(&db, logins)).map_err(fail)
}

#[tauri::command]
pub fn set_tool_always(state: State<'_, AppState>, profile_id: i64, tool: String, on: bool) -> CmdResult<()> {
    state.db().and_then(|db| crate::tools::set_always(&db, profile_id, &tool, on)).map_err(fail)
}

#[tauri::command]
pub fn reveal_file(path: String) -> CmdResult<()> {
    crate::tools::reveal(&path).map_err(fail)
}

#[tauri::command]
pub async fn system_overview(state: State<'_, AppState>) -> CmdResult<Value> {
    crate::agents::system(&state).map_err(fail)
}

/// The chat: always talks to GENIQ, which works with the other agents behind the scenes.
#[tauri::command]
pub async fn team_chat(app: AppHandle, state: State<'_, AppState>, question: String, profile_id: Option<i64>, thread: String) -> CmdResult<crate::agents::TeamReply> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("Type or say a question first.".into());
    }
    let actor = active_profile(&state);
    let context = agent_context(&state, profile_id, actor, &question, "geniq").await?;
    crate::agents::team_chat(&app, &state, &question, profile_id, actor, &thread, context).await.map_err(fail)
}

/// Hands-free listening on or off.
#[tauri::command]
pub fn voice_hands_free(app: AppHandle, state: State<'_, AppState>, on: bool) -> CmdResult<()> {
    if on {
        state.voice.hands_free_start(app.clone(), state.data_dir.clone()).map_err(fail)
    } else {
        state.voice.hands_free_stop();
        Ok(())
    }
}

/// GENIQ says hello like a person: by name, for the time of day, and asks how they are.
/// No summary: what they did last time comes up later, only if it fits the conversation.
#[tauri::command]
pub async fn greet(state: State<'_, AppState>, profile_id: i64) -> CmdResult<Value> {
    let (name, now_text, persona, last) = {
        let db = state.db().map_err(fail)?;
        let p = db.profile(profile_id).map_err(fail)?;
        let last: Option<i64> = db
            .conn()
            .query_row(
                "SELECT MAX(ended_at) FROM sessions WHERE profile_id = ?1 AND id <> COALESCE(?2, -1)",
                rusqlite::params![profile_id, current_session(&state)],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        let offset = learn::utc_offset(&db);
        (p.name, learn::now_text(&db), db.setting(&format!("persona:{profile_id}")), last.map(|t| learn::when(t, offset)))
    };
    let payload = json!({ "name": name, "now": now_text, "persona": persona, "lastSeen": last });
    match state.brain.call("greet", payload, Duration::from_secs(90)).await {
        Ok(v) if v["text"].as_str().is_some_and(|t| !t.trim().is_empty()) => Ok(json!({ "text": v["text"], "byClaude": true })),
        _ => {
            let hour: i64 = now_text.split_whitespace().nth(2).and_then(|t| t.split(':').next()).and_then(|h| h.parse().ok()).unwrap_or(12);
            let pm = now_text.ends_with("PM");
            let h24 = if pm && hour != 12 { hour + 12 } else if !pm && hour == 12 { 0 } else { hour };
            let part = if h24 < 12 { "Good morning" } else if h24 < 18 { "Good afternoon" } else { "Good evening" };
            Ok(json!({ "text": format!("{part}, {name}! It's good to see you. How are you feeling today?"), "byClaude": false }))
        }
    }
}

/// The chat with a note for GENIQ (for example: the person just logged in and was greeted).
#[tauri::command]
pub async fn team_chat_with_note(app: AppHandle, state: State<'_, AppState>, question: String, profile_id: Option<i64>, thread: String, note: Option<String>) -> CmdResult<crate::agents::TeamReply> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("Type or say a question first.".into());
    }
    let actor = active_profile(&state);
    let mut context = agent_context(&state, profile_id, actor, &question, "geniq").await?;
    if let Some(n) = note.filter(|n| !n.trim().is_empty()) {
        context.push_str(&format!("\nNote for GENIQ: {n}\n"));
    }
    crate::agents::team_chat(&app, &state, &question, profile_id, actor, &thread, context).await.map_err(fail)
}
