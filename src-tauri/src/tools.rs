//! What agents can do. Every tool is listed here with the agent it belongs to and whether it
//! acts on the person's behalf. Read-only tools run right away; acting tools follow the
//! profile's security level:
//!   Level 3 (admin):      asks first, unless the person chose "always allow" for that tool
//!   Level 2 (standard):   always asks first
//!   Level 1 (restricted): acting tools are blocked
//! Files only ever go into Documents/GENIQ/<profile>.

use crate::db::{Db, now};
use crate::layout::{self, AppState};
use crate::learn;
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;
use tauri::AppHandle;

pub struct ToolSpec {
    pub name: &'static str,
    pub agent: &'static str,
    pub acts: bool,
    pub description: &'static str,
    pub args: &'static str,
}

pub const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "open_url",
        agent: "navigator",
        acts: true,
        description: "Open a web page for the person in a new tab (in one of their browsers if a number is given).",
        args: r#"{"url": "https://…", "browser": 1}  (browser is optional)"#,
    },
    ToolSpec {
        name: "search_web",
        agent: "navigator",
        acts: false,
        description: "Search the web and read the top results (runs in a background tab).",
        args: r#"{"query": "…"}"#,
    },
    ToolSpec {
        name: "read_page",
        agent: "navigator",
        acts: false,
        description: "Read the text of the page one of the person's browsers is showing, or of a web address (read in a background tab).",
        args: r#"{"browser": 2}  or  {"url": "https://…"}"#,
    },
    ToolSpec {
        name: "open_browsers",
        agent: "navigator",
        acts: true,
        description: "Open the person's saved browser layout on their desktops.",
        args: "{}",
    },
    ToolSpec {
        name: "screenshot",
        agent: "scribe",
        acts: true,
        description: "Take a screenshot of one browser (or of the whole screen) and save it in the person's GENIQ folder.",
        args: r#"{"browser": 1}  or  {"screen": true}"#,
    },
    ToolSpec {
        name: "save_note",
        agent: "scribe",
        acts: true,
        description: "Save a note (plain text or Markdown) in the person's GENIQ folder.",
        args: r#"{"title": "…", "content": "…"}"#,
    },
    ToolSpec {
        name: "list_files",
        agent: "scribe",
        acts: false,
        description: "List the notes and screenshots in the person's GENIQ folder.",
        args: "{}",
    },
    ToolSpec {
        name: "remember",
        agent: "analyst",
        acts: false,
        description: "Remember a lasting fact about the person (it becomes part of their memory).",
        args: r#"{"fact": "…"}"#,
    },
];

pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

/// "auto" (runs now), "ask" (asks first), "always" (person allowed it for good) or "blocked".
pub fn policy(db: &Db, profile: i64, tool: &str) -> &'static str {
    let Some(s) = spec(tool) else { return "blocked" };
    if !s.acts {
        return "auto";
    }
    match db.security_level(profile) {
        1 => "blocked",
        2 => "ask",
        _ => {
            if db.setting(&format!("allow:{profile}:{tool}")).as_deref() == Some("always") {
                "always"
            } else {
                "ask"
            }
        }
    }
}

pub fn set_always(db: &Db, profile: i64, tool: &str, on: bool) -> Result<()> {
    if db.security_level(profile) < 3 {
        bail!("Only Level 3 (admin) profiles can let agents act without asking.");
    }
    db.set_setting(&format!("allow:{profile}:{tool}"), if on { "always" } else { "ask" })
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub text: String,
    pub image: Option<String>,
    pub path: Option<String>,
}

fn safe(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let s: String = s.chars().take(60).collect();
    if s.is_empty() { "Untitled".into() } else { s }
}

/// Documents/GENIQ/<profile name>
pub fn folder(profile_name: &str) -> PathBuf {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Documents").join("GENIQ").join(safe(profile_name))
}

fn stamp(db: &Db) -> String {
    learn::now_text(db).split_whitespace().skip(1).collect::<Vec<_>>().join(" ").replace(':', ".")
}

fn unique(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    (2..1000).map(|i| path.with_file_name(format!("{stem} {i}.{ext}"))).find(|p| !p.exists()).unwrap_or(path)
}

fn thumb(png: &[u8]) -> Option<String> {
    let img = image::load_from_memory(png).ok()?.thumbnail(640, 400).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.into_inner())))
}

fn web_url(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let url = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let parsed = url::Url::parse(&url).map_err(|_| anyhow!("That isn't a web address: {raw}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("Agents can only open http and https pages.");
    }
    Ok(parsed.to_string())
}

/// Run a tool. The caller has already checked `policy`.
pub async fn run(app: &AppHandle, state: &AppState, profile: i64, tool: &str, args: &Value) -> Result<Outcome> {
    let profile_name = state.db()?.profile(profile)?.name;
    match tool {
        "open_url" => {
            let url = web_url(args["url"].as_str().unwrap_or(""))?;
            let chrome = state.chrome(profile, true).await?.ok_or_else(|| anyhow!("Chrome didn't start"))?;
            let live = layout::live_browsers(&chrome).await?;
            if live.is_empty() {
                chrome.open_window(&[url.clone()]).await?;
                return Ok(Outcome { text: format!("Opened {url} in a new browser window."), ..Default::default() });
            }
            let mut where_ = String::new();
            if let Some(n) = args["browser"].as_i64() {
                if let Some((b, w)) = live.iter().find(|(b, _)| b.number as i64 == n) {
                    if let Some(t) = w.tabs.first() {
                        let _ = chrome.activate(&t.target_id).await;
                        where_ = format!(" in Browser {}", b.number);
                    }
                }
            }
            let tab = chrome.new_tab(&url, false, false).await?;
            let _ = chrome.activate(&tab).await;
            Ok(Outcome { text: format!("Opened {url} in a new tab{where_}."), ..Default::default() })
        }
        "search_web" | "read_page" => {
            let chrome = state.chrome(profile, true).await?.ok_or_else(|| anyhow!("Chrome didn't start"))?;
            let live = layout::live_browsers(&chrome).await.unwrap_or_default();
            // A browser's current page: read it where it is.
            if tool == "read_page" && args["url"].is_null() {
                let n = args["browser"].as_i64().unwrap_or(1);
                let (_, w) = live.iter().find(|(b, _)| b.number as i64 == n).ok_or_else(|| anyhow!("Browser {n} isn't open."))?;
                let tab = chrome.visible_tab(w).await.ok_or_else(|| anyhow!("Browser {n} has no tabs."))?;
                let text = chrome.page_text(&tab.target_id, 6000).await?;
                return Ok(Outcome { text, ..Default::default() });
            }
            let url = if tool == "search_web" {
                let q = args["query"].as_str().unwrap_or("").trim();
                if q.is_empty() {
                    bail!("Nothing to search for.");
                }
                let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
                format!("https://html.duckduckgo.com/html/?q={encoded}")
            } else {
                web_url(args["url"].as_str().unwrap_or(""))?
            };
            // Read in a background tab, then close it.
            let tab = chrome.new_tab(&url, true, live.is_empty()).await?;
            chrome.wait_loaded(&tab, Duration::from_secs(10)).await;
            let text = if tool == "search_web" {
                let js = r#"(() => { const r = [...document.querySelectorAll('.result')].slice(0, 8).map((el, i) =>
                    `${i + 1}. ${(el.querySelector('.result__title')||{}).innerText||''}\n${(el.querySelector('.result__url')||{}).innerText||''}\n${(el.querySelector('.result__snippet')||{}).innerText||''}`.trim());
                    return r.join('\n\n'); })()"#;
                // Results can arrive a moment after the page says it's loaded: try a few times.
                let mut found = String::new();
                for _ in 0..4 {
                    found = chrome.evaluate_value(&tab, js).await.map(|v| v.as_str().unwrap_or("").to_string()).unwrap_or_default();
                    if !found.trim().is_empty() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(800)).await;
                }
                if found.trim().is_empty() {
                    found = chrome.page_text(&tab, 5000).await.unwrap_or_default();
                }
                found
            } else {
                chrome.page_text(&tab, 6000).await.unwrap_or_default()
            };
            let _ = chrome.close_tab(&tab).await;
            if text.trim().is_empty() {
                bail!("The page came back empty.");
            }
            Ok(Outcome { text, ..Default::default() })
        }
        "open_browsers" => {
            let r = layout::open_layout(app, state, profile, false).await?;
            Ok(Outcome {
                text: if r.already_open > 0 {
                    format!("The browsers were already open ({}).", r.already_open)
                } else {
                    format!("Opened {} of {} browsers.", r.opened, r.total)
                },
                ..Default::default()
            })
        }
        "screenshot" => {
            let dir = folder(&profile_name).join("Screenshots");
            std::fs::create_dir_all(&dir)?;
            let (png, what) = if args["screen"].as_bool() == Some(true) {
                let tmp = std::env::temp_dir().join(format!("geniq-screen-{}.png", now()));
                deskmind_platform::screenshot(&tmp)?;
                let bytes = std::fs::read(&tmp)?;
                let _ = std::fs::remove_file(&tmp);
                (bytes, "Screen".to_string())
            } else {
                let chrome = state.chrome(profile, false).await?.ok_or_else(|| anyhow!("The browsers aren't open."))?;
                let live = layout::live_browsers(&chrome).await?;
                let n = args["browser"].as_i64().unwrap_or(1);
                let (_, w) = live.iter().find(|(b, _)| b.number as i64 == n).ok_or_else(|| anyhow!("Browser {n} isn't open."))?;
                let tab = chrome.visible_tab(w).await.ok_or_else(|| anyhow!("Browser {n} has no tabs."))?;
                let png = tokio::time::timeout(Duration::from_secs(10), chrome.screenshot(&tab.target_id))
                    .await
                    .map_err(|_| anyhow!("Browser {n} didn't draw in time (is it minimised or on another desktop?)."))??;
                (png, format!("Browser {n}"))
            };
            let path = unique(dir.join(format!("{} {}.png", stamp(&*state.db()?), what)));
            std::fs::write(&path, &png)?;
            Ok(Outcome { text: format!("Saved a screenshot of {what}."), image: thumb(&png), path: Some(path.display().to_string()) })
        }
        "save_note" => {
            let title = safe(args["title"].as_str().unwrap_or("Note"));
            let content = args["content"].as_str().unwrap_or("").to_string();
            if content.trim().is_empty() {
                bail!("The note is empty.");
            }
            let dir = folder(&profile_name).join("Notes");
            std::fs::create_dir_all(&dir)?;
            let path = unique(dir.join(format!("{title}.md")));
            std::fs::write(&path, content)?;
            Ok(Outcome { text: format!("Saved “{title}”."), path: Some(path.display().to_string()), ..Default::default() })
        }
        "list_files" => {
            let root = folder(&profile_name);
            let mut files: Vec<(std::time::SystemTime, String)> = vec![];
            for sub in ["Notes", "Screenshots"] {
                if let Ok(rd) = std::fs::read_dir(root.join(sub)) {
                    for e in rd.flatten() {
                        if let Ok(m) = e.metadata() {
                            files.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), format!("{sub}/{}", e.file_name().to_string_lossy())));
                        }
                    }
                }
            }
            files.sort_by(|a, b| b.0.cmp(&a.0));
            let text = if files.is_empty() {
                format!("The GENIQ folder ({}) is empty.", root.display())
            } else {
                files.iter().take(25).map(|(_, f)| format!("- {f}")).collect::<Vec<_>>().join("\n")
            };
            Ok(Outcome { text, path: Some(root.display().to_string()), ..Default::default() })
        }
        "remember" => {
            let fact = args["fact"].as_str().unwrap_or("").trim().to_string();
            if fact.is_empty() {
                bail!("Nothing to remember.");
            }
            learn::save_fact(&*state.db()?, profile, &fact)?;
            Ok(Outcome { text: format!("Remembered: {fact}"), ..Default::default() })
        }
        other => bail!("Unknown tool: {other}"),
    }
}

/// Show a GENIQ file in Finder / Explorer (only files inside a GENIQ folder).
pub fn reveal(path: &str) -> Result<()> {
    let p = PathBuf::from(path);
    if !p.components().any(|c| c.as_os_str() == "GENIQ") {
        bail!("Only files in the GENIQ folder can be shown.");
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/open").arg("-R").arg(&p).spawn()?;
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn()?;
    Ok(())
}
