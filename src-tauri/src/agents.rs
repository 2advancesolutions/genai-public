//! GENIQ's agents. Each one learns something different and has its own tools:
//!   GENIQ     — the main agent you talk to; can use every tool
//!   Observer  — watches how the person works, ranks routines, suggests automations
//!   Navigator — browsers and the web: open, search, read
//!   Scribe    — screenshots and notes in the GENIQ folder
//!   Analyst   — answers questions about behaviour and remembers facts
//!
//! The model never touches the computer directly. It replies with what it wants to do
//! ({"reply", "actions"}); GENIQ checks each action against the profile's security level,
//! runs the allowed ones, asks the person about the rest, and feeds the results back.

use crate::db::now;
use crate::layout::AppState;
use crate::routines::{self, Routine};
use crate::tools::{self, Outcome};
use crate::learn;
use anyhow::{Result, anyhow, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;
use tauri::AppHandle;

pub struct AgentDef {
    pub id: &'static str,
    pub name: &'static str,
    pub role: &'static str,
    pub color: &'static str,
    pub tools: &'static [&'static str],
    pub instructions: &'static str,
}

pub const AGENTS: &[AgentDef] = &[
    AgentDef {
        id: "geniq",
        name: "GENIQ",
        role: "The team lead. The only one you talk to: it answers, or brings in the right teammate and sums up.",
        color: "#7c8cff",
        tools: &["open_url", "search_web", "read_page", "open_browsers", "screenshot", "save_note", "list_files", "remember"],
        instructions: "You are GENIQ, the person's own agent on their computer. You know how they work from the data below, and you can act for them with the tools. Be warm, brief and practical. Do simple tasks directly; ask one short question when a request is unclear.",
    },
    AgentDef {
        id: "observer",
        name: "Observer",
        role: "Watches how you work, finds routines and suggests what to automate.",
        color: "#00a888",
        tools: &["remember"],
        instructions: "You are the Observer. You watch how the person works: which sites are in front, what they open after logging in, their habits and routines. Explain what you've noticed with real numbers, and suggest routines that could be automated. You never act on your own; you suggest and remember.",
    },
    AgentDef {
        id: "navigator",
        name: "Navigator",
        role: "Works the browsers and the web: opens, searches and reads pages.",
        color: "#338ced",
        tools: &["open_url", "search_web", "read_page", "open_browsers"],
        instructions: "You are the Navigator. You work the person's browsers and the web for them: open pages, search, read pages and sum them up. Prefer the sites they already use. When you open something, say which browser.",
    },
    AgentDef {
        id: "scribe",
        name: "Scribe",
        role: "Captures and keeps things: screenshots and notes in your GENIQ folder.",
        color: "#e76624",
        tools: &["screenshot", "save_note", "list_files", "read_page"],
        instructions: "You are the Scribe. You capture and keep things for the person: screenshots of their browsers or screen, and notes or summaries saved as files in their GENIQ folder. Give notes clear titles. Write notes in Markdown.",
    },
    AgentDef {
        id: "analyst",
        name: "Analyst",
        role: "Answers questions about how people work, and remembers what matters.",
        color: "#b79bff",
        tools: &["remember"],
        instructions: "You are the Analyst. You answer questions about how the people on this computer work, using only the data. Give real numbers. When you learn something lasting about the person, remember it.",
    },
];

pub fn def(id: &str) -> Result<&'static AgentDef> {
    AGENTS.iter().find(|a| a.id == id).ok_or_else(|| anyhow!("Unknown agent: {id}"))
}

fn agent_name(id: &str) -> &'static str {
    def(id).map(|a| a.name).unwrap_or("Agent")
}

// ---------------- actions ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionView {
    pub id: i64,
    pub agent: String,
    pub agent_name: String,
    pub tool: String,
    pub args: Value,
    pub why: Option<String>,
    pub status: String,
    pub result: Option<String>,
    pub image: Option<String>,
    pub path: Option<String>,
    pub routine_id: Option<i64>,
    pub created_at: i64,
    pub can_always: bool,
}

fn action(state: &AppState, id: i64) -> Result<ActionView> {
    let db = state.db()?;
    let row = db.conn().query_row(
        "SELECT id, agent, tool, args, why, status, result, image, path, routine_id, created_at, profile_id FROM agent_actions WHERE id = ?1",
        [id],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<i64>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, Option<i64>>(11)?,
            ))
        },
    )?;
    let level = row.11.map(|p| db.security_level(p)).unwrap_or(2);
    Ok(ActionView {
        id: row.0,
        agent_name: agent_name(&row.1).to_string(),
        agent: row.1,
        tool: row.2,
        args: serde_json::from_str(&row.3).unwrap_or(Value::Null),
        why: row.4,
        status: row.5,
        result: row.6,
        image: row.7,
        path: row.8,
        routine_id: row.9,
        created_at: row.10,
        can_always: level >= 3,
    })
}

fn record(state: &AppState, profile: i64, agent: &str, tool: &str, args: &Value, why: Option<&str>, status: &str, thread: Option<&str>, routine: Option<i64>) -> Result<i64> {
    let db = state.db()?;
    db.conn().execute(
        "INSERT INTO agent_actions (profile_id, agent, tool, args, why, status, thread, routine_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![profile, agent, tool, args.to_string(), why, status, thread, routine, now()],
    )?;
    Ok(db.conn().last_insert_rowid())
}

fn finish(state: &AppState, id: i64, result: &Result<Outcome>) -> Result<()> {
    let db = state.db()?;
    match result {
        Ok(o) => db.conn().execute(
            "UPDATE agent_actions SET status = 'done', result = ?2, image = ?3, path = ?4, decided_at = ?5 WHERE id = ?1",
            params![id, o.text, o.image, o.path, now()],
        )?,
        Err(e) => db.conn().execute(
            "UPDATE agent_actions SET status = 'failed', result = ?2, decided_at = ?3 WHERE id = ?1",
            params![id, format!("{e:#}"), now()],
        )?,
    };
    Ok(())
}

async fn execute(app: &AppHandle, state: &AppState, id: i64, profile: i64, tool: &str, args: &Value) -> (bool, String) {
    {
        let _ = state.db().map(|db| db.conn().execute("UPDATE agent_actions SET status = 'running' WHERE id = ?1", [id]));
    }
    let out = tools::run(app, state, profile, tool, args).await;
    let _ = finish(state, id, &out);
    match out {
        Ok(o) => (true, o.text),
        Err(e) => (false, format!("{e:#}")),
    }
}

// ---------------- chat with tools ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatReply {
    pub reply: String,
    pub agent: String,
    pub actions: Vec<ActionView>,
}

fn tool_list(state: &AppState, agent: &AgentDef, actor: Option<i64>) -> Vec<Value> {
    let Some(p) = actor else { return vec![] };
    let Ok(db) = state.db() else { return vec![] };
    agent
        .tools
        .iter()
        .filter_map(|t| tools::spec(t))
        .filter_map(|s| {
            let pol = tools::policy(&db, p, s.name);
            (pol != "blocked").then(|| json!({ "name": s.name, "description": s.description, "args": s.args, "asks_first": pol == "ask" }))
        })
        .collect()
}

/// Ask an agent. `scope` is who the question is about (None = everyone); `actor` is the person the
/// agent acts for (the active profile).
pub async fn chat(app: &AppHandle, state: &AppState, agent_id: &str, question: &str, scope: Option<i64>, actor: Option<i64>, thread: &str, context: String) -> Result<ChatReply> {
    let agent = def(agent_id)?;
    let tools_json = tool_list(state, agent, actor);
    let agent_json = json!({ "id": agent.id, "name": agent.name, "instructions": agent.instructions });
    let mut payload = json!({ "thread": thread, "agent": agent_json, "question": question, "context": context, "tools": tools_json });
    let mut reply = String::new();
    let mut out: Vec<ActionView> = vec![];
    for _round in 0..3 {
        let r = state.brain.call("agent", payload.clone(), Duration::from_secs(240)).await?;
        if let Some(t) = r["reply"].as_str().filter(|t| !t.trim().is_empty()) {
            reply = t.to_string();
        }
        let wanted = r["actions"].as_array().cloned().unwrap_or_default();
        if wanted.is_empty() || actor.is_none() {
            break;
        }
        let profile = actor.unwrap_or_default();
        let mut results: Vec<String> = vec![];
        for a in wanted.iter().take(4) {
            let tool = a["tool"].as_str().unwrap_or("");
            let args = a["args"].clone();
            let why = a["why"].as_str();
            if !agent.tools.contains(&tool) {
                results.push(format!("- {tool}: not one of your tools"));
                continue;
            }
            let pol = { tools::policy(&*state.db()?, profile, tool) };
            match pol {
                "blocked" => {
                    let id = record(state, profile, agent.id, tool, &args, why, "blocked", Some(thread), None)?;
                    out.push(action(state, id)?);
                    results.push(format!("- {tool}: blocked by this profile's security level"));
                }
                "ask" => {
                    let id = record(state, profile, agent.id, tool, &args, why, "proposed", Some(thread), None)?;
                    out.push(action(state, id)?);
                }
                _ => {
                    progress(app, thread, "tool", agent.id, &tool_line(agent.name, tool, &args));
                    let id = record(state, profile, agent.id, tool, &args, why, "running", Some(thread), None)?;
                    let (ok, text) = execute(app, state, id, profile, tool, &args).await;
                    out.push(action(state, id)?);
                    let text: String = text.chars().take(5000).collect();
                    results.push(format!("- {tool} {}: {text}", if ok { "worked" } else { "failed" }));
                }
            }
        }
        if results.is_empty() {
            break; // only waiting for the person's OK
        }
        payload = json!({
            "thread": thread, "agent": agent_json, "context": payload["context"], "tools": payload["tools"],
            "question": format!("Tool results:\n{}", results.join("\n")),
        });
    }
    let _ = state.db().map(|db| db.log(actor.or(scope), "agent_chat", json!({ "agent": agent.id, "actions": out.len() })));
    Ok(ChatReply { reply, agent: agent.id.into(), actions: out })
}

/// Tell the chat what the team is doing right now ("Navigator is searching the web…").
fn progress(app: &AppHandle, thread: &str, stage: &str, agent: &str, text: &str) {
    use tauri::Emitter;
    let _ = app.emit("team-progress", json!({ "thread": thread, "stage": stage, "agent": agent, "text": text }));
}

fn tool_line(who: &str, tool: &str, args: &Value) -> String {
    let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
    match tool {
        "open_url" => format!("{who} is opening {}", crate::track::host_of(&s("url"))),
        "search_web" => format!("{who} is searching the web for “{}”", s("query")),
        "read_page" => format!("{who} is reading a page"),
        "open_browsers" => format!("{who} is opening your browsers"),
        "screenshot" => format!("{who} is taking a screenshot"),
        "save_note" => format!("{who} is saving “{}”", s("title")),
        "list_files" => format!("{who} is looking through your files"),
        "remember" => format!("{who} is remembering that"),
        _ => format!("{who} is working"),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamStep {
    pub agent: String,
    pub agent_name: String,
    pub task: String,
    pub reply: String,
    pub actions: Vec<ActionView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamReply {
    pub reply: String,
    pub steps: Vec<TeamStep>,
    pub actions: Vec<ActionView>,
}

/// The chat talks to GENIQ only. GENIQ answers from the data itself or hands jobs to specialists
/// behind the scenes; each specialist runs its own agent flow with its tools. With one specialist,
/// its answer is the answer; with two, GENIQ combines their reports.
pub async fn team_chat(app: &AppHandle, state: &AppState, question: &str, scope: Option<i64>, actor: Option<i64>, thread: &str, context: String) -> Result<TeamReply> {
    let team: Vec<Value> = AGENTS
        .iter()
        .filter(|a| a.id != "geniq")
        .map(|a| json!({ "id": a.id, "name": a.name, "role": a.role, "tools": a.tools }))
        .collect();
    progress(app, thread, "thinking", "geniq", "GENIQ is thinking");
    let lead = state
        .brain
        .call(
            "lead",
            json!({ "thread": thread, "question": question, "context": context, "team": team, "canAct": actor.is_some() }),
            Duration::from_secs(240),
        )
        .await?;
    let first = lead["reply"].as_str().unwrap_or("").to_string();
    let jobs: Vec<(String, String)> = lead["delegate"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|d| Some((d["agent"].as_str()?.to_string(), d["task"].as_str()?.to_string())))
        .filter(|(a, _)| def(a).is_ok() && a != "geniq")
        .take(2)
        .collect();
    if jobs.is_empty() {
        progress(app, thread, "done", "geniq", "");
        let _ = state.db().map(|db| db.log(actor.or(scope), "agent_chat", json!({ "agent": "geniq", "delegated": 0 })));
        return Ok(TeamReply { reply: first, steps: vec![], actions: vec![] });
    }

    let mut steps = vec![];
    for (agent_id, task) in jobs {
        let agent = def(&agent_id)?;
        progress(app, thread, "delegate", agent.id, &format!("GENIQ asked the {} to {}", agent.name, lowercase_first(&task)));
        let sub_thread = format!("{thread}-{}", agent.id);
        match chat(app, state, agent.id, &task, scope, actor, &sub_thread, context.clone()).await {
            Ok(r) => steps.push(TeamStep { agent: agent.id.into(), agent_name: agent.name.into(), task, reply: r.reply, actions: r.actions }),
            Err(e) => steps.push(TeamStep {
                agent: agent.id.into(),
                agent_name: agent.name.into(),
                task,
                reply: format!("Couldn't finish: {e:#}"),
                actions: vec![],
            }),
        }
    }

    let reply = if steps.len() == 1 {
        steps[0].reply.clone()
    } else {
        progress(app, thread, "thinking", "geniq", "GENIQ is putting it together");
        let reports = steps.iter().map(|s| format!("- {} (task: {}): {}", s.agent_name, s.task, s.reply)).collect::<Vec<_>>().join("\n");
        let r = state
            .brain
            .call(
                "lead",
                json!({ "thread": thread, "question": format!("Team reports:\n{reports}"), "context": context, "team": team, "canAct": actor.is_some() }),
                Duration::from_secs(240),
            )
            .await;
        r.ok().and_then(|v| v["reply"].as_str().map(String::from)).unwrap_or_else(|| steps.iter().map(|s| s.reply.clone()).collect::<Vec<_>>().join(" "))
    };
    if steps.len() == 1 {
        // Keep GENIQ's side of the conversation complete for follow-up questions.
        let _ = state.brain.call("note", json!({ "thread": thread, "text": reply }), Duration::from_secs(20)).await;
    }
    progress(app, thread, "done", "geniq", "");
    let actions: Vec<ActionView> = steps.iter().flat_map(|s| s.actions.clone()).collect();
    let _ = state.db().map(|db| db.log(actor.or(scope), "agent_chat", json!({ "agent": "geniq", "delegated": steps.len() })));
    Ok(TeamReply { reply, steps, actions })
}

fn lowercase_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The person's answer to a proposed action: "allow", "always" (allow this tool from now on), or "deny".
pub async fn decide(app: &AppHandle, state: &AppState, id: i64, decision: &str, context: String) -> Result<Value> {
    let (profile, agent_id, tool, args, status, thread): (i64, String, String, String, String, Option<String>) = state.db()?.conn().query_row(
        "SELECT profile_id, agent, tool, args, status, thread FROM agent_actions WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )?;
    if status != "proposed" {
        bail!("That action was already handled.");
    }
    if decision == "deny" {
        let db = state.db()?;
        db.conn().execute("UPDATE agent_actions SET status = 'declined', decided_at = ?2 WHERE id = ?1", params![id, now()])?;
        return Ok(json!({ "action": action(state, id)?, "reply": null }));
    }
    if decision == "always" {
        tools::set_always(&*state.db()?, profile, &tool, true)?;
    }
    let args: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
    let (ok, text) = execute(app, state, id, profile, &tool, &args).await;
    // Tell the agent what happened so it can finish its answer.
    let mut reply = None;
    if let Some(thread) = thread {
        let agent = def(&agent_id)?;
        let payload = json!({
            "thread": thread,
            "agent": { "id": agent.id, "name": agent.name, "instructions": agent.instructions },
            "context": context,
            "tools": [],
            "question": format!("Tool results:\n- {tool} {}: {}", if ok { "worked" } else { "failed" }, text.chars().take(5000).collect::<String>()),
        });
        if let Ok(r) = state.brain.call("agent", payload, Duration::from_secs(180)).await {
            reply = r["reply"].as_str().map(String::from);
        }
    }
    Ok(json!({ "action": action(state, id)?, "reply": reply }))
}

// ---------------- login: the Observer's briefing ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Briefing {
    pub greeting: String,
    pub done: Vec<ActionView>,
    pub proposals: Vec<Routine>,
    pub watching: Vec<Routine>,
    pub threshold: i64,
}

async fn run_routine(app: &AppHandle, state: &AppState, profile: i64, r: &Routine) -> Result<ActionView> {
    let args = json!({ "url": r.url, "browser": r.browser });
    let why = format!("Routine: you open {} after logging in", r.key);
    let id = record(state, profile, "navigator", "open_url", &args, Some(&why), "running", None, Some(r.id))?;
    let (ok, _) = execute(app, state, id, profile, "open_url", &args).await;
    if ok {
        routines::count_run(&*state.db()?, r.id)?;
    }
    action(state, id)
}

/// Called once the person's browsers are open after logging in.
pub async fn login(app: &AppHandle, state: &AppState, profile: i64) -> Result<Briefing> {
    let session = state.active.lock().ok().and_then(|a| a.session);
    let (active, proposals, all, need, level) = {
        let db = state.db()?;
        let _ = learn::import_history(&db, profile, &state.profile_dir(profile).join("chrome"));
        let all = routines::detect(&db, profile, session)?;
        (routines::active(&db, profile)?, routines::to_propose(&db, profile)?, all, routines::threshold(&db), db.security_level(profile))
    };
    let mut done = vec![];
    if level >= 2 {
        for r in active.iter().take(3) {
            done.push(run_routine(app, state, profile, r).await?);
        }
    }
    let watching: Vec<Routine> = all.into_iter().filter(|r| r.status == "watching" && r.support >= 2).take(3).collect();
    let mut parts: Vec<String> = vec![];
    let opened: Vec<String> = done.iter().filter(|a| a.status == "done").filter_map(|a| a.args["url"].as_str().map(|u| crate::track::host_of(u))).collect();
    if !opened.is_empty() {
        parts.push(format!("I opened {} for you, like every time.", join_and(&opened)));
    }
    if let Some(p) = proposals.first() {
        parts.push(format!(
            "I noticed you open {} right after you log in: {} of your last {} logins. Want me to do that for you every time?",
            p.key, p.support, p.sessions
        ));
    } else if let Some(w) = watching.first() {
        parts.push(format!("I'm learning your routine: {} so far on {} of {} logins.", w.key, w.support, need.max(w.support)));
    }
    if parts.is_empty() {
        parts.push("I'm watching how you work. When I spot a routine, I'll ask before doing it for you.".into());
    }
    Ok(Briefing { greeting: parts.join(" "), done, proposals, watching, threshold: need })
}

fn join_and(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        _ => format!("{} and {}", items[..items.len() - 1].join(", "), items[items.len() - 1]),
    }
}

/// The person's answer to a routine suggestion. "always" and "once" also do it right now.
pub async fn decide_routine(app: &AppHandle, state: &AppState, id: i64, decision: &str) -> Result<Value> {
    let (r, profile) = {
        let db = state.db()?;
        let r = routines::decide(&db, id, decision)?;
        let profile: i64 = db.conn().query_row("SELECT profile_id FROM routines WHERE id = ?1", [id], |row| row.get(0))?;
        (r, profile)
    };
    let mut done = None;
    if decision == "always" || decision == "once" {
        done = Some(run_routine(app, state, profile, &r).await?);
    }
    Ok(json!({ "routine": r, "action": done }))
}

// ---------------- the Agents screen ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolView {
    pub name: String,
    pub description: String,
    pub acts: bool,
    pub policy: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentView {
    pub id: String,
    pub name: String,
    pub role: String,
    pub color: String,
    pub tools: Vec<ToolView>,
    pub learns: Vec<String>,
    pub done: i64,
    pub waiting: i64,
    pub declined: i64,
    pub level: i64,
    pub xp: i64,
    pub next_xp: i64,
}

pub fn overview(state: &AppState, profile: i64) -> Result<Value> {
    let current = state.active.lock().ok().and_then(|a| a.session);
    let db = state.db()?;
    let p = db.profile(profile)?;
    let card = learn::card(&db, profile, current)?;
    let insights = learn::insights(&db, profile, current)?;
    let routines_list = routines::list(&db, profile)?;
    let count = |sql: &str| -> i64 { db.conn().query_row(sql, [profile], |r| r.get(0)).unwrap_or(0) };
    let by = |agent: &str, status: &str| -> i64 {
        db.conn()
            .query_row("SELECT COUNT(*) FROM agent_actions WHERE profile_id = ?1 AND agent = ?2 AND status = ?3", params![profile, agent, status], |r| r.get(0))
            .unwrap_or(0)
    };
    let tool_count = |tool: &str| -> i64 {
        db.conn()
            .query_row("SELECT COUNT(*) FROM agent_actions WHERE profile_id = ?1 AND tool = ?2 AND status = 'done'", params![profile, tool], |r| r.get(0))
            .unwrap_or(0)
    };
    let questions = count("SELECT COUNT(*) FROM events WHERE profile_id = ?1 AND kind IN ('chat_question', 'agent_chat')");
    let facts = count("SELECT COUNT(*) FROM memories WHERE profile_id = ?1 AND kind = 'fact'");
    let reflected = count("SELECT COUNT(*) FROM sessions WHERE profile_id = ?1 AND reflected_at IS NOT NULL");
    let active_routines = routines_list.iter().filter(|r| r.status == "active").count() as i64;
    let top = routines_list.iter().find(|r| r.rank == Some(1));
    let folder = tools::folder(&p.name);

    let mut views = vec![];
    for a in AGENTS {
        let learns: Vec<String> = match a.id {
            "geniq" => vec![
                format!("{questions} questions answered"),
                format!("Knows {} memories about {}", card.memories, p.name),
                "Hands work to the other agents' tools".into(),
            ],
            "observer" => vec![
                format!("{} activity samples, {} logins watched", card.samples, card.sessions),
                match top {
                    Some(r) => format!("Top routine: {} ({} of {} logins)", r.key, r.support, r.sessions),
                    None => "No routine yet; needs a few logins".into(),
                },
                format!("{} habit steps · {} automations on", insights.transitions_seen, active_routines),
            ],
            "navigator" => vec![
                format!("{} sites known, favourite {}", insights.sites.len(), card.top_site.clone().unwrap_or_else(|| "—".into())),
                format!("{} pages opened · {} searches · {} pages read", tool_count("open_url"), tool_count("search_web"), tool_count("read_page")),
            ],
            "scribe" => vec![
                format!("{} notes · {} screenshots saved", tool_count("save_note"), tool_count("screenshot")),
                format!("Folder: Documents/GENIQ/{}", folder.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()),
            ],
            _ => vec![
                format!("{facts} facts · {reflected} sessions reflected"),
                insights.persona.clone().map(|s| s.chars().take(90).collect::<String>() + "…").unwrap_or_else(|| "No persona yet".into()),
            ],
        };
        let done = by(a.id, "done");
        let bonus = match a.id {
            "observer" => card.samples / 100 + 25 * active_routines + 5 * routines_list.len() as i64,
            "analyst" => 5 * facts + 10 * reflected,
            "navigator" => 2 * insights.sites.len() as i64,
            "geniq" => 3 * questions,
            _ => 0,
        };
        let xp = 10 * done + bonus;
        let level = 1 + ((xp as f64 / 25.0).sqrt().floor() as i64);
        views.push(AgentView {
            id: a.id.into(),
            name: a.name.into(),
            role: a.role.into(),
            color: a.color.into(),
            tools: a
                .tools
                .iter()
                .filter_map(|t| tools::spec(t))
                .map(|s| ToolView { name: s.name.into(), description: s.description.into(), acts: s.acts, policy: tools::policy(&db, profile, s.name).into() })
                .collect(),
            learns,
            done,
            waiting: by(a.id, "proposed"),
            declined: by(a.id, "declined"),
            level,
            xp,
            next_xp: 25 * level * level,
        });
    }

    let mut st = db.conn().prepare("SELECT id FROM agent_actions WHERE profile_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 40")?;
    let ids: Vec<i64> = st.query_map([profile], |r| r.get(0))?.filter_map(|r| r.ok()).collect();
    drop(st);
    drop(db);
    let feed: Vec<ActionView> = ids.into_iter().filter_map(|id| action(state, id).ok()).collect();
    let db = state.db()?;
    Ok(json!({
        "agents": views,
        "routines": routines_list,
        "threshold": routines::threshold(&db),
        "feed": feed,
        "securityLevel": db.security_level(profile),
        "securityLabel": learn::security_label(db.security_level(profile)),
        "folder": folder.display().to_string(),
    }))
}

/// Live numbers for the Diagram screen.
pub fn system(state: &AppState) -> Result<Value> {
    let db = state.db()?;
    let one = |sql: &str| -> i64 { db.conn().query_row(sql, [], |r| r.get(0)).unwrap_or(0) };
    let kinds: Vec<(String, i64)> = {
        let mut st = db.conn().prepare("SELECT kind, COUNT(*) FROM memories GROUP BY kind")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|r| r.ok()).collect()
    };
    let db_bytes: u64 = ["deskmind.db", "deskmind.db-wal"]
        .iter()
        .filter_map(|f| std::fs::metadata(state.data_dir.join(f)).ok())
        .map(|m| m.len())
        .sum();
    let last_action: Option<String> = db
        .conn()
        .query_row("SELECT agent || ' · ' || tool FROM agent_actions ORDER BY created_at DESC LIMIT 1", [], |r| r.get(0))
        .optional()?;
    Ok(json!({
        "profiles": one("SELECT COUNT(*) FROM profiles"),
        "sessions": one("SELECT COUNT(*) FROM sessions"),
        "samples": one("SELECT COUNT(*) FROM activity"),
        "visits": one("SELECT COUNT(*) FROM history"),
        "memories": one("SELECT COUNT(*) FROM memories"),
        "memoryKinds": kinds,
        "facts": one("SELECT COUNT(*) FROM memories WHERE kind = 'fact'"),
        "routines": one("SELECT COUNT(*) FROM routines WHERE rank IS NOT NULL OR status = 'active'"),
        "automations": one("SELECT COUNT(*) FROM routines WHERE status = 'active'"),
        "actions": one("SELECT COUNT(*) FROM agent_actions WHERE status = 'done'"),
        "waiting": one("SELECT COUNT(*) FROM agent_actions WHERE status = 'proposed'"),
        "events": one("SELECT COUNT(*) FROM events"),
        "dbBytes": db_bytes,
        "dims": learn::DIM,
        "voiceModel": crate::voice::model_ready(&state.data_dir),
        "claudeCode": crate::brain::claude_cli().is_some(),
        "apiKey": crate::brain::api_key().is_some(),
        "lastAction": last_action,
        "agents": AGENTS.iter().map(|a| json!({ "id": a.id, "name": a.name, "color": a.color, "tools": a.tools })).collect::<Vec<_>>(),
        "tools": tools::TOOLS.iter().map(|t| json!({ "name": t.name, "agent": t.agent, "acts": t.acts })).collect::<Vec<_>>(),
    }))
}
